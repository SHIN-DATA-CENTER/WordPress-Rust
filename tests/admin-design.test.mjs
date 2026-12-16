// Simulated form and REST transport, not a browser.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { setImmediate as tick } from 'node:timers/promises';
import test from 'node:test';
import { Script } from 'node:vm';

const admin=new Script(readFileSync(new URL('../assets/admin.js',import.meta.url),'utf8'));
const live='<main>Live {{content}}</main>';
const privateSource='<main>Private {{content}}</main>';
const prefix='/sites/journal/wp-json/wp/v2/';
const endpoint='templates/paper//front-page';
const revision='e'.repeat(64);

async function mount({saved=false,stale=false,role='administrator',fail=false,delay=false}={}){
  let version=4,current=live,released;
  let copy=saved?{id:24,version:stale?3:version,wpr_stale:stale,modified:'2026-01-02T12:45:12',content:{raw:privateSource}}:null;
  const notice={},writes=[],calls=[],questions=[];
  const area={value:live,focus(){this.focused=true;}};
  const flags={},label={};
  const panel={
    setAttribute(){},
    set innerHTML(raw){
      this.markup=raw;
      area.value=current;
      this.form=Object.assign(new EventTarget(),{
        dataset:{},elements:{namedItem:name=>name==='content'?area:null},
        querySelector:sel=>sel==='[data-design-copy]'?label:
          (flags[sel.split('"')[1]]??={})
      });
    },
    querySelector(selector){return selector==='#design'?this.form:null;}
  };
  const document={body:{dataset:{page:'site_editor',root:'/sites/journal',role,nonce:'synthetic'}},
    querySelector:sel=>sel==='#panel'?panel:notice};
  const fetch=async(url,req)=>{
    assert.ok(url.startsWith(prefix));
    const route=url.slice(prefix.length);
    calls.push(route);
    const ok=data=>({ok:true,json:async()=>data,headers:{get:()=>null}});
    if(req.method==='GET'){
      if(route==='templates?per_page=100')return ok([{id:'paper//front-page',theme:'paper',type:'wp_template',
        title:{raw:'Front page'},source:'custom',version,slug:'front-page',content:{raw:current,rendered:current},
        wpr_theme_revision:revision}]);
      if(route==='template-parts?per_page=100'||route===endpoint+'/revisions?per_page=12')return ok([]);
      assert.equal(route,endpoint+'/autosaves');
      return ok(copy?[copy]:[]);
    }
    assert.equal(req.headers['X-WP-Nonce'],'synthetic');
    const body=req.body?JSON.parse(req.body):undefined;
    writes.push({method:req.method,route,body});
    if(fail)return {ok:false,status:409,json:async()=>({message:'working copy changed'})};
    if(delay)await new Promise(resolve=>{released=resolve;});
    if(req.method==='DELETE'){
      assert.equal(route,endpoint+'/autosaves/'+copy.id+'?force=true');
      copy=null;
      return ok({deleted:true});
    }
    assert.equal(req.method,'POST');
    if(route===endpoint+'/autosaves'){
      copy={id:27,version,modified:'2026-02-02T14:00:00',content:{raw:body.content},wpr_stale:false};
      return ok(copy);
    }
    assert.equal(route,endpoint);
    current=body.content;copy=null;version++;
    return ok({version});
  };
  class FormData{*[Symbol.iterator](){yield ['content',area.value];}}
  let accept=true;
  const window=new EventTarget();
  admin.runInNewContext({window,document,URLSearchParams,location:{search:'?layout=front-page'},
    fetch,FormData,File:class{},confirm:message=>{questions.push(message);return accept;}},
    {timeout:1500,contextCodeGeneration:{strings:false,wasm:false}});
  await tick();
  return {area,panel,notice,calls,writes,questions,flags,label,allow:state=>{accept=state;},
    release:()=>released(),visible:()=>current,
    edit:source=>{area.value=source;panel.form.dispatchEvent(new Event('input'));},
    click:async action=>{panel.onclick({target:{closest:()=>({dataset:{action}})}});await tick();},
    save:async()=>{panel.form.dispatchEvent(new Event('submit',{cancelable:true}));await tick();}};
}

test('checkpoints do not publish; loading and explicit publication include both concurrency guards',async()=>{
  const ui=await mount();
  assert.equal(ui.flags['copy-load'].disabled,true);
  ui.edit(privateSource);
  await ui.click('copy-save');
  assert.equal(ui.visible(),live);
  assert.match(ui.notice.textContent,/No public change/);
  assert.deepEqual(ui.writes[0],{method:'POST',route:endpoint+'/autosaves',body:{
    content:privateSource,version:4,autosave_id:0,wpr_theme_revision:revision,wpr_rebase:false}});
  await ui.save();
  assert.equal(ui.visible(),privateSource);
  assert.deepEqual(ui.writes[1],{method:'POST',route:endpoint,body:{
    version:4,content:privateSource,autosave_id:27,wpr_theme_revision:revision}});
  assert.match(ui.label.textContent,/No private copy/);
  const later=await mount({saved:true});
  assert.equal(later.area.value,live);
  assert.ok(!later.panel.markup.includes('Private {{content}}'));
  assert.equal(later.flags['copy-save'].disabled,true);
  await later.save();
  assert.equal(later.writes.length,0);
  await later.click('copy-load');
  assert.equal(later.area.value,privateSource);
  assert.ok(later.area.focused);
  assert.equal(later.writes.length,0);
});

test('stale sources require review and explicit rebase; cancellation and conflict preserve local changes',async()=>{
  const ui=await mount({saved:true,stale:true});
  assert.match(ui.label.textContent,/layout changed/);
  ui.edit('new local source');
  ui.allow(false);
  await ui.click('copy-load');
  assert.equal(ui.area.value,'new local source');
  ui.allow(true);
  await ui.click('copy-load');
  await ui.save();
  assert.match(ui.notice.textContent,/Review/);
  ui.allow(false);await ui.click('copy-save');
  assert.equal(ui.writes.length,0);
  ui.allow(true);await ui.click('copy-save');
  assert.equal(ui.writes[0].body.wpr_rebase,true);
  assert.equal(ui.writes[0].body.autosave_id,24);
  assert.equal(ui.visible(),live);
  const blocked=await mount({fail:true});
  blocked.edit(privateSource);
  await blocked.click('copy-save');
  assert.equal(blocked.visible(),live);
  assert.equal(blocked.area.value,privateSource);
  assert.match(blocked.notice.textContent,/working copy changed/);
  assert.equal(blocked.panel.form.dataset.busy,undefined);
});

test('a slow private save cannot replace newly typed source or double-submit',async()=>{
  const ui=await mount({delay:true});
  ui.edit(privateSource);
  await ui.click('copy-save');
  ui.edit('new input');
  await ui.click('copy-save');await ui.save();
  assert.equal(ui.writes.length,1);
  ui.release();await tick();
  assert.equal(ui.area.value,'new input');
  assert.match(ui.notice.textContent,/Newer edits are still unsaved/);
  assert.equal(ui.visible(),live);
});

test('discard only affects the private copy; editors do not open the site editor',async()=>{
  const ui=await mount({saved:true});
  await ui.click('copy-load');
  ui.allow(false);await ui.click('copy-discard');
  assert.equal(ui.writes.length,0);
  ui.allow(true);await ui.click('copy-discard');
  assert.equal(ui.writes[0].method,'DELETE');
  assert.equal(ui.area.value,privateSource);
  assert.equal(ui.visible(),live);
  assert.equal(ui.flags['copy-discard'].disabled,true);
  const denied=await mount({role:'editor'});
  assert.deepEqual(denied.calls,[]);
  assert.equal(denied.panel.onclick,undefined);
});
