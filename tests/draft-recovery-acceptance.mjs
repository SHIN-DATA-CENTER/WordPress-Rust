// Real Rust CLI and separate cookie sessions; local editor controls are simulated.
import { strict as assert } from 'node:assert';
import { spawnSync } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { mkdtempDisposableSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join,resolve } from 'node:path';
import test from 'node:test';
import { withLoopback } from './loopback.mjs';
import { recovery } from './private-drafts-fixture.mjs';

test('two editors, 409, encrypted recovery across restart, explicit save and role withdrawal',async t=>{
  const binary=resolve(process.env.WPR_BIN||join(import.meta.dirname,'..','target','debug',
    process.platform==='win32'?'wordpress-rust.exe':'wordpress-rust'));
  const temp=mkdtempDisposableSync(join(tmpdir(),'wpr-recovery-'));
  t.after(()=>temp.remove());
  const cwd=temp.path;
  const env=Object.fromEntries(Object.entries(process.env)
    .filter(([key])=>!key.toUpperCase().startsWith('WP_')));
  Object.assign(env,{
    WP_ORIGIN:'http://127.0.0.1:8787',WP_LISTEN:'127.0.0.1:0',
    WP_DATA_DIR:join(cwd,'data'),WP_SITE:''
  });
  const loginName='recovery-drill';
  const password=randomUUID();
  const installed=spawnSync(binary,['install'],{cwd,windowsHide:true,encoding:'utf8',timeout:30000,
    env:{...env,WP_ADMIN_USER:loginName,WP_ADMIN_PASSWORD:password,
      WP_TITLE:'Isolated offline copies',WP_ADMIN_EMAIL:'drill@example.test',WP_EMPTY:'1'}});
  if(installed.error)throw installed.error;
  assert.equal(installed.status,0,installed.stderr);
  const phrase=randomUUID(), writerPassword=randomUUID();
  const text='<!-- wp:paragraph --><p>Recovered local 日本語</p><!-- /wp:paragraph -->';
  let attachment, id, actor, route, latest;
  const local=(version,state)=>{
    const controls=recovery();
    controls.start({slot:controls.slot,lang:'en',site:env.WP_ORIGIN,actor,endpoint:'posts',id,
      version,notes:true,snapshot:()=>state,canRestore:()=>true,restore:changes=>Object.assign(state,changes)});
    return controls;
  };
  await withLoopback(binary,cwd,env,async(guest,login)=>{
    const admin=await login(loginName,password);
    actor=(await admin('users',{username:'writer',roles:['editor'],password:writerPassword,email:'writer@example.test'},201)).id;
    const writer=await login('writer',writerPassword);
    const original=await admin('posts',{status:'draft',title:'First',content:'Unchanged first version'},201);
    id=original.id;route='posts/'+id;
    const {version}=await writer(route+'?context=edit');
    const state={title:'First',content:text,excerpt:'',meta:{footnotes:'[]'}};
    latest=await admin(route,{version,title:'Keep the server title'});
    await writer(route,{...state,version,autosave_id:0},409);
    await writer(route+'/autosaves',{...state,version,autosave_id:0},409);
    assert.deepEqual(await writer(route+'/autosaves'),[]);
    attachment=await local(version,state).encrypt(phrase);
    await guest('/wp-json/wp/v2/'+route,404);
  });
  await withLoopback(binary,cwd,env,async(guest,login)=>{
    const admin=await login(loginName,password),writer=await login('writer',writerPassword);
    const now=await writer(route+'?context=edit');
    assert.equal(now.version,latest.version);
    const state={title:now.title.raw,content:now.content.raw,excerpt:now.excerpt.raw,meta:{footnotes:'[]'}};
    const ui=local(now.version,state);
    const preview=await ui.review(attachment,phrase);
    assert.match(preview,/Different versions/);
    assert.match(preview,/Keep the server title/);
    ui.controls['use-body'].checked=true;
    await ui.click('use');
    assert.equal(state.content,text);
    assert.equal(state.title,'Keep the server title');
    assert.equal((await admin(route+'?context=edit')).content.raw,'Unchanged first version');
    assert.deepEqual(await writer(route+'/autosaves'),[]);
    const saved=await writer(route,{version:now.version,title:state.title,content:state.content,autosave_id:0});
    assert.equal(saved.content.raw,text);
    assert.equal(saved.title.raw,latest.title.raw);
    assert.equal(saved.status,'draft');
    await admin('users/'+actor,{roles:['subscriber'],wpr_expected_role:'editor'});
    await writer('users/me?context=edit',undefined,401);
    await writer(route,{version:saved.version,content:'Denied'},401);
    const reader=await login('writer',writerPassword);
    await reader(route,{version:saved.version,content:'Denied'},403);
    assert.equal((await admin(route+'?context=edit')).content.raw,text);
    await guest('/wp-json/wp/v2/'+route,404);
  });
});
