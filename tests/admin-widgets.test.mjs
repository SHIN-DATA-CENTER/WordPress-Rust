// Synthetic DOM controls and deterministic REST responses, not a browser.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { setImmediate as tick } from 'node:timers/promises';
import test from 'node:test';
import { Script } from 'node:vm';
const script=new Script(readFileSync(new URL('../assets/admin.js',import.meta.url),'utf8'));
const live='sidebar-1',tray='wp_inactive_widgets';
const prefix='/sites/news/wp-json/wp/v2/';
const initial='<p>Private copy</p>';
async function mount({role='administrator',fail=false,confirm=true,mixed=false,delay=false}={}){
  let version=3,released;
  const collection=[
    {id:'block-1',sidebar:live,instance:{raw:{content:'One'}}},
    {id:'block-2',sidebar:live,instance:{raw:{content:'Two'}}},
    {id:'block-3',sidebar:tray,instance:{raw:{content:initial}}}
  ];
  const all=()=>[...collection.filter(x=>x.sidebar===live),...collection.filter(x=>x.sidebar===tray)];
  const notice={},calls=[],writes=[],questions=[];
  const panel={
    setAttribute(){},
    set innerHTML(text){
      this.markup=text;
      this.source={focus(){this.focused=true;}};this.zone={};
      this.nodes=[this.source,this.zone,{}];
      this.heading={};
      this.form=Object.assign(new EventTarget(),{
        dataset:{},elements:{namedItem:key=>key==='content'?this.source:this.zone},
        querySelector:()=>this.heading
      });
    },
    querySelector(key){return key==='#widgets'?this.form:null;},
    querySelectorAll(){return this.nodes;}
  };
  const document={
    documentElement:{lang:'ja'},
    body:{dataset:{role,root:'/sites/news',page:'widgets',nonce:'synthetic',widgetsCatalog:JSON.stringify({'Widgets':'ウィジェット','Save widget':'ウィジェットを保存'})}},
    querySelector:sel=>sel==='#panel'?panel:notice
  };
  const fetch=async(url,req)=>{
    assert.ok(url.startsWith(prefix));assert.equal(req.headers['X-WP-Nonce'],'synthetic');
    const path=url.slice(prefix.length);
    calls.push(path);
    const ok=data=>({ok:true,json:async()=>data,headers:{get:()=>null}});
    if(req.method==='GET'){
      if(path==='sidebars')return ok([live,tray].map(id=>({id,widgets:all().filter(x=>x.sidebar===id).map(x=>x.id),wpr_version:version})));
      assert.ok(path.startsWith('widgets?context=edit'));
      return ok(all().map(item=>({...item,wpr_version:mixed?version-1:version})));
    }
    const body=req.body?JSON.parse(req.body):undefined;
    writes.push({path,body,method:req.method});
    if(delay)await new Promise(r=>{released=r;});
    if(fail)return {ok:false,status:409,json:async()=>({message:'conflict'})};
    const id=path.split('/')[1]?.split('?')[0];
    const item=collection.find(x=>x.id===id);
    if(req.method==='DELETE'){
      assert.equal(body,undefined);
      assert.ok(path.includes('wpr_version='+version));
      if(path.includes('force=true'))collection.splice(collection.indexOf(item),1);
      else item.sidebar=tray;
    }else{
      assert.equal(body.wpr_version,version);
      if(path.startsWith('sidebars/')){
        collection.sort((x,y)=>(body.widgets.indexOf(x.id)+1||99)-(body.widgets.indexOf(y.id)+1||99));
      }else if(id)Object.assign(item,body);
      else collection.push({...body,id:'block-4'});
    }
    version++;
    return ok({id:id||'block-4'});
  };
  class FormData{* [Symbol.iterator](){yield ['content',panel.source.value];yield ['sidebar',panel.zone.value];}}
  script.runInNewContext({document,URLSearchParams,File,FormData,location:{search:''},fetch,confirm:msg=>{questions.push(msg);return confirm;}});
  await tick();
  return {panel,notice,calls,writes,questions,
    action:async action=>{panel.onclick({target:{closest:()=>({dataset:{action}})}});await tick();},
    save:async()=>{panel.form.dispatchEvent(new Event('submit',{cancelable:true}));await tick();},
    release:async()=>{released();await tick();}
  };
}

test('private by default, explicit public confirmation, no source HTML interpolation',async()=>{
  const {panel,action,save,writes,questions}=await mount();
  assert.match(panel.markup,/ウィジェットを保存/);assert.doesNotMatch(panel.markup,/Private copy/);
  assert.equal(panel.zone.value,tray);
  await action('edit:block-3');assert.equal(panel.source.value,initial);assert.ok(panel.source.focused);
  panel.zone.value=live;
  await save();
  assert.match(questions[0],/public sidebar/);
  assert.deepEqual(writes,[{path:'widgets/block-3',method:'POST',body:{id_base:'block',sidebar:live,instance:{raw:{content:initial}},wpr_version:3}}]);
  panel.source.value='Draft';
  await save();
  assert.equal(writes[1].path,'widgets');assert.equal(writes[1].body.sidebar,tray);
  assert.equal(writes[1].body.wpr_version,4);
  assert.equal(questions.length,1);
});
test('moving and deleting use the current version and respect unsaved edits',async()=>{
  const {panel,action,writes,notice}=await mount();
  panel.source.value='Keep my work';await action('up:block-2');
  assert.equal(writes.length,0);assert.equal(panel.source.value,'Keep my work');assert.equal(notice.className,'error');
  await action('new');
  await action('up:block-2');await action('deactivate:block-2');await action('delete:block-2');
  assert.deepEqual(writes,[
    {path:'sidebars/sidebar-1',method:'POST',body:{widgets:['block-2','block-1'],wpr_version:3}},
    {path:'widgets/block-2?wpr_version=4',method:'DELETE',body:undefined},
    {path:'widgets/block-2?force=true&wpr_version=5',method:'DELETE',body:undefined}
  ]);
});
test('stale responses keep draft text, in-flight operations cannot race and cancel never writes',async()=>{
  const {panel,notice,save,writes,action,release}=await mount({fail:true,delay:true});
  panel.source.value='Unsaved';
  await save();await save();await action('delete:block-3');
  assert.ok(panel.nodes.every(n=>n.disabled));assert.equal(writes.length,1);
  await release();assert.equal(panel.source.value,'Unsaved');assert.equal(notice.className,'error');
  assert.match(notice.textContent,/Reload/);assert.ok(panel.nodes.every(n=>!n.disabled));
  const cancel=await mount({confirm:false});
  await cancel.action('delete:block-3');await cancel.action('deactivate:block-2');
  cancel.panel.source.value='New';cancel.panel.zone.value=live;
  await cancel.save();assert.deepEqual(cancel.writes,[]);
});
test('non-admin access and mixed snapshots cannot reach mutation controls',async()=>{
  const editor=await mount({role:'editor'});
  assert.deepEqual(editor.calls,[]);assert.equal(editor.panel.form,undefined);
  const mixed=await mount({mixed:true});
  assert.equal(mixed.notice.className,'error');assert.equal(mixed.panel.form,undefined);
});
