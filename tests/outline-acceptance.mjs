// One targeted edit per pinned block name, through the PHP-free executable.
// This checks saved-source transport and recovery, not browser visual parity.
import { strict as assert } from 'node:assert';
import { spawnSync } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { mkdtempDisposableSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join,resolve } from 'node:path';
import test from 'node:test';
import { outlineCases, structuralCases } from './outline-cases.mjs';
import { withLoopback } from './loopback.mjs';
import { parseDocument } from './pinned-parser.mjs';

test('115 saved shapes and eight list operations: edit → working copy → save → process restart → revision restore',async t=>{
  const binary=resolve(process.env.WPR_BIN||join(import.meta.dirname,'..','target','debug',
    process.platform==='win32'?'wordpress-rust.exe':'wordpress-rust'));
  const temp=mkdtempDisposableSync(join(tmpdir(),'wpr-outline-'));
  t.after(()=>temp.remove());
  const cwd=temp.path;
  const env=Object.fromEntries(Object.entries(process.env)
    .filter(([key])=>!key.toUpperCase().startsWith('WP_')));
  Object.assign(env,{
    WP_ORIGIN:'http://127.0.0.1:8787',WP_LISTEN:'127.0.0.1:0',
    WP_DATA_DIR:join(cwd,'data'),WP_SITE:''
  });
  const loginName='editor-drill';
  const password=randomUUID();
  const installed=spawnSync(binary,['install'],{cwd,windowsHide:true,encoding:'utf8',timeout:30000,
    env:{...env,WP_ADMIN_USER:loginName,WP_ADMIN_PASSWORD:password,
      WP_TITLE:'Isolated block edits',WP_ADMIN_EMAIL:'drill@example.test',WP_EMPTY:'1'}});
  if(installed.error)throw installed.error;
  assert.equal(installed.status,0,installed.stderr);
  const cases=outlineCases();
  assert.equal(cases.length,115);
  const items=[];
  await withLoopback(binary,cwd,env,async(guest,login)=>{
    const api=await login(loginName,password);
    const found=await api('block-types/core?_fields=name');
    assert.deepEqual(new Set(found.map(b=>b.name)),new Set(cases.map(b=>b.name)));
    const edits=structuralCases();
    assert.equal(edits.length,8);
    for(const {name,source,edited,rendered} of [...cases,...edits]){
      const draft=await api('posts',{status:'draft',title:'Probe '+name,content:source},201);
      const item='posts/'+draft.id;
      assert.equal(draft.content.raw,source,name);
      const copy=await api(item+'/autosaves',{version:draft.version,autosave_id:0,content:edited},201);
      assert.equal(copy.content.raw,edited,name);
      const listing=await api(item+'/autosaves');
      assert.equal(listing[0].content.raw,edited,name);
      const saved=await api(item,{version:draft.version,autosave_id:copy.id,content:edited});
      assert.equal(saved.content.raw,edited,name);
      assert.equal(saved.status,'draft',name);
      assert.equal(typeof saved.content.rendered,'string',name);
      await guest('/wp-json/wp/v2/'+item,404);
      if(rendered)assert.ok(saved.content.rendered.includes(rendered),name+': '+saved.content.rendered);
      items.push({name,item,source,edited,rendered,version:saved.version});
    }
  });
  await withLoopback(binary,cwd,env,async(guest,login)=>{
    const api=await login(loginName,password);
    for(const {name,item,source,edited,rendered,version} of items){
      const current=await api(item+'?context=edit');
      assert.equal(current.content.raw,edited,name);
      assert.deepEqual(parseDocument(current.content.raw),parseDocument(edited),name);
      assert.equal(current.version,version,name);
      if(rendered){
        assert.ok(current.content.rendered.includes(rendered),name);
        // Publish only a separate synthetic clone on the loopback test fixture;
        // the original working draft must remain private and restorable.
        const pub=await api('posts',{status:'publish',title:'Rendered '+name,content:edited},201);
        const body=await guest(new URL(pub.link).pathname+new URL(pub.link).search,200);
        assert.ok(body.includes(rendered),name+': public rendering');
        const publicItem=JSON.parse(await guest('/wp-json/wp/v2/posts/'+pub.id,200));
        assert.ok(publicItem.content.rendered.includes(rendered),name+': public REST');
      }
      assert.deepEqual(await api(item+'/autosaves'),[],name);
      const [revision]=await api(item+'/revisions');
      assert.equal(revision.content.raw,source,name);
      const restored=await api(item+'/revisions/'+revision.id+'/restore',{version});
      assert.equal(restored.content.raw,source,name);
      assert.equal(restored.status,'draft',name);
      await guest('/wp-json/wp/v2/'+item,404);
    }
  });
  t.diagnostic('108 metadata.name edits, 7 explicit source edits and 8 list edits. Five new shapes also tested in public HTML and REST using loopback clones. No PHP or visual browser comparison.');
});
