// Exercise only the shipped administration code with a synthetic DOM and REST
// responses. No genuine browser profile, manifest activation or network traffic.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { setImmediate as tick } from 'node:timers/promises';
import test from 'node:test';
import { Script } from 'node:vm';
const script=new Script(readFileSync(new URL('../assets/admin.js',import.meta.url),'utf8'));
const revision='3'.repeat(64);
async function screen({role='administrator',status='inactive',digest=revision,deny=false,stale=false}={}){
  const panel={setAttribute(){}},notice={},calls=[],writes=[];
  const document={body:{dataset:{role,pluginsCatalog:JSON.stringify({'Native plugins':'ネイティブプラグイン','Public':'公開','Edit context only':'編集時のみ'}),page:'plugins',root:'/sites/editorial',nonce:'demo'}},
    querySelector:sel=>sel==='#panel'?panel:notice};
  let reloads=0;
  const record={plugin:'library',name:'Library & news',version:'1.0',status,wpr_revision:digest,
    post_types:{book:'Books'},fields:{book:{isbn:{type:'string',public:true},note:{type:'string'}}},taxonomies:{},blocks:{},shortcodes:{}};
  async function fetch(url,request){
    assert.equal(request.headers['X-WP-Nonce'],'demo');
    calls.push(url);
    if(request.method==='POST')writes.push(JSON.parse(request.body));
    const fail=request.method==='POST'&&stale;
    return {ok:!fail,status:fail?409:200,headers:{get:()=>null},
      json:async()=>fail?{message:'Review the changed manifest.'}:[record]};
  }
  script.runInNewContext({document,fetch,URLSearchParams,File:class {},FormData:class {},
    confirm:()=>!deny,location:{search:'',reload(){reloads++;}}},{timeout:1200,contextCodeGeneration:{strings:false,wasm:false}});
  await tick();
  return {panel,notice,calls,writes,reloads:()=>reloads,async action(status){
    panel.onclick({target:{closest:()=>({dataset:{action:status+':library'}})}});
    await tick();
  }};
}
test('activation and deactivation bind the exact version displayed on this site',async()=>{
  for(const status of ['active','inactive']){
    const ui=await screen({status});
    assert.match(ui.panel.innerHTML,/Library &amp; news/);
    assert.match(ui.panel.innerHTML,/ネイティブプラグイン/);
    assert.match(ui.panel.innerHTML,/book.isbn · string · 公開/);
    assert.match(ui.panel.innerHTML,/book.note · string · 編集時のみ/);
    assert.ok(ui.panel.innerHTML.includes(revision.slice(0,12))&&!ui.panel.innerHTML.includes(revision));
    const next=status==='active'?'inactive':'active';
    await ui.action(next);
    assert.deepEqual(ui.calls,['/sites/editorial/wp-json/wp/v2/plugins','/sites/editorial/wp-json/wp/v2/plugins/library']);
    assert.deepEqual(ui.writes,[{status:next,wpr_revision:revision}]);
    assert.equal(ui.reloads(),1);
  }
});
test('non-admin, cancellation, missing review and stale response cannot silently apply a different manifest',async()=>{
  assert.deepEqual((await screen({role:'editor'})).calls,[]);
  for(const options of [{deny:true},{digest:'bad'}]){
    const ui=await screen(options);await ui.action('active');
    assert.equal(ui.writes.length,0);assert.equal(ui.reloads(),0);
  }
  const ui=await screen({stale:true});await ui.action('active');
  assert.equal(ui.writes.length,1);
  assert.equal(ui.reloads(),0);
  assert.match(ui.notice.textContent,/activation changed/);
});
