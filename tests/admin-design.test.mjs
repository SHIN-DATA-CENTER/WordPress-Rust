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

async function transferUI({role='administrator',wait=false,fail=false,count=1,changes=1,zip}={}){
  const input={files:[]},summary={},report={},publish={};
  const queries={'[data-zip-info]':{},'[data-design-source]':input,'[data-file-info]':summary,'[data-review]':report,'[data-action="apply"]':publish};
  const panel={setAttribute(){},querySelector:sel=>queries[sel]},notice={};
  const calls=[],downloads=[];
  const document={documentElement:{lang:'ja'},body:{dataset:{page:'site_editor',root:'/sites/journal',role,nonce:'fixture',
    site_editorCatalog:JSON.stringify({'Transfer design':'デザインの移行'})}},
    querySelector:sel=>sel==='#panel'?panel:notice,
    createElement:()=>({click(){downloads.push(this.download);}})};
  let release,approved=false;
  const content='  {"test":"ニュース"}\n';
  const fetch=async(url,req)=>{
    if(zip)return zip(url,req);
    assert.equal(url,prefix+'site-design-imports/transfer');
    assert.equal(req.headers['X-WP-Nonce'],'fixture');
    const data=req.body&&JSON.parse(req.body);
    calls.push({method:req.method,data});
    if(wait&&req.method==='POST')await new Promise(resolve=>{release=resolve;});
    const reply=obj=>({ok:true,json:async()=>obj,headers:{get:()=>null}});
    if(req.method==='GET')return reply({theme:'paper',revision:'builtin-v1',file:content,file_sha256:'1'.repeat(64),count});
    if(data.apply&&fail)return {ok:false,status:409,json:async()=>({message:'Review again.'})};
    return reply({theme:'paper',revision:'builtin-v1',plan_sha256:'2'.repeat(64),changes,
      entries:[{key:'header',action:'replace',version:3,previous:'<header>Older</header>',source:'<header>Incoming</header>',normalized:'<p>Normalized</p>'}]});
  };
  let saved;
  const URL={createObjectURL(blob){saved=blob;return 'blob:fixture';},revokeObjectURL(){}};
  const choose=(blob=new Blob([content]))=>{input.files=[blob];input.onchange();};
  const click=async action=>{panel.onclick({target:{closest:()=>({dataset:{action}})}});await tick();};
  admin.runInNewContext({document,URL,URLSearchParams,File:class{},FormData:class{},location:{search:'?layout=transfer'},
    TextDecoder,Blob,fetch,confirm:()=>approved,setTimeout:fn=>fn()}, {timeout:1500,contextCodeGeneration:{strings:false,wasm:false}});
  await tick();
  return {panel,notice,input,report,publish,calls,downloads,summary,click,choose,content,saved:()=>saved,
    approve:()=>{approved=true;},release:()=>release()};
}
test('export preserves bytes; review is escaped; approval reuses the exact source and digest once',async()=>{
  const t=await transferUI();
  assert.match(t.panel.innerHTML,/デザインの移行/);
  await t.click('download');
  assert.deepEqual(t.downloads,['paper.wpr-design.json']);
  assert.equal(await t.saved().text(),t.content);
  t.choose();
  await t.click('review');
  assert.equal(t.publish.disabled,false);
  assert.equal(t.notice.lang,'ja');
  assert.match(t.report.innerHTML,/&lt;header&gt;Incoming/);
  assert.doesNotMatch(t.report.innerHTML,/<header>|<p>Normalized/);
  await t.click('apply');
  assert.equal(t.calls.length,2);
  t.approve();
  await t.click('apply');await t.click('apply');
  assert.equal(t.calls.length,3);
  assert.deepEqual(t.calls[2].data,{source:t.content,apply:'2'.repeat(64)});
  assert.equal(t.publish.disabled,true);
});
test('pending and stale reviews cannot be reused after changing files or a failed save',async()=>{
  const wait=await transferUI({wait:true});
  wait.choose();await wait.click('review');
  wait.choose();wait.release();await tick();
  assert.equal(wait.publish.disabled,true);
  assert.equal(wait.report.innerHTML,'');
  const ui=await transferUI({fail:true});
  ui.choose();await ui.click('review');ui.approve();await ui.click('apply');
  assert.match(ui.notice.textContent,/Review again/);
  assert.equal(ui.publish.disabled,true);
  await ui.click('apply');assert.equal(ui.calls.length,2);
});
test('block theme download uses the current site, nonce, bounded ZIP and a safe filename',async()=>{
  const zip=new Blob(['PK\x03\x04',new Uint8Array(24)],{type:'application/zip'});
  for(const fault of ['none','bad-name','403','html','short','oversize','wrong-signature','connection']){
    let request;
    const ui=await transferUI({zip:async(url,init)=>{
      request={url,init};
      if(fault==='connection')throw new Error('transport');
      const headers={
        'content-type':fault==='html'?'text/html':'application/zip',
        'content-disposition':'attachment; filename='+(fault==='bad-name'?'../other.zip':'wpr-paper.zip'),
        'content-length':String(fault==='short'?3:fault==='oversize'?5000000:zip.size)
      };
      return {ok:fault!=='403',headers:{get:key=>headers[key]},blob:async()=>fault==='wrong-signature'?new Blob([new Uint8Array(zip.size)]):zip};
    }});
    assert.match(ui.panel.innerHTML,/Download block theme ZIP/);
    await ui.click('block-zip');
    assert.equal(request.url,'/sites/journal/wp-json/wp-block-editor/v1/export');
    assert.equal(request.init.headers['X-WP-Nonce'],'fixture');
    assert.equal(request.init.credentials,'same-origin');
    assert.equal(request.init.redirect,'error');
    if(fault==='none'||fault==='bad-name'){
      assert.equal(ui.saved(),zip);
      assert.deepEqual(ui.downloads,[fault==='none'?'wpr-paper.zip':'wpr-block-theme.zip']);
    }else{
      assert.equal(ui.saved(),undefined);
      assert.equal(ui.notice.className,'error');
      assert.equal(ui.notice.lang,'ja');
    }
  }
});
test('no-op and empty exports, oversized input, invalid UTF-8 and non-admin accounts',async()=>{
  const t=await transferUI({count:0,changes:0});
  await t.click('download');assert.equal(t.saved(),undefined);
  t.choose({size:3*1024*1024+1});await t.click('review');
  t.choose(new Blob([Uint8Array.of(255)]));await t.click('review');
  assert.equal(t.calls.length,1);
  t.choose();await t.click('review');assert.equal(t.publish.disabled,true);
  assert.match(t.notice.textContent,/up to date/);
  const denied=await transferUI({role:'editor'});assert.equal(denied.panel.onclick,undefined);
});
