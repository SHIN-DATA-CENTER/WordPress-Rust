// Actual shipped admin entry point, simulated controls and bounded REST fixture.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { readFileSync } from 'node:fs';
import { Script } from 'node:vm';
import { setImmediate as flush } from 'node:timers/promises';

const script=new Script(readFileSync(new URL('../assets/admin.js',import.meta.url),'utf8'));
function group(){
  const list={};
  const items={boxes:[],get innerHTML(){return this.html;},set innerHTML(html){
    this.html=html;
    this.boxes=[...html.matchAll(/data-term-id="(\d+)" (checked)?/g)].map(([,id,checked])=>
      Object.assign(new EventTarget(),{dataset:{termId:id},checked:!!checked}));
  },querySelectorAll:()=>items.boxes};
  const controls={items,...Object.fromEntries(['filter','status','find','reset','assigned','prev','next']
    .map(k=>[k,{value:''}]))};
  return Object.assign(list,controls,{
    setAttribute(k,v){this[k]=v;},
    querySelector:s=>controls[s.match(/data-term-([a-z]+)/)[1]],
    get:id=>items.boxes.find(x=>Number(x.dataset.termId)===id),
    toggle(id){
      const box=this.get(id);assert(box,'expected visible term '+id);
      box.checked=!box.checked;box.dispatchEvent(new Event('change'));
    }
  });
}
async function run({existing=[107,2,66],custom=false,lang='en'}={}){
  const resource=custom?'genre':'categories',endpoint=custom?'book':'posts';
  const original={id:8,status:'draft',version:3,title:{raw:'Title'},content:{raw:'Body'},excerpt:{raw:''},[resource]:existing};
  const rows=Array.from({length:110},(_,i)=>({id:i+1,slug:'t-'+(i+1),name:'Group '+(i+1),parent:0}));
  Object.assign(rows[106],{name:'日記 & <reviews>',slug:'notes',parent:2});
  const calls=[],writes=[],report={};
  let finish;
  const reply=(data,pages=1)=>({ok:true,json:async()=>data,headers:{get:k=>k==='X-WP-TotalPages'?String(pages):null}});
  const fetch=async(input,request)=>{
    const u=new URL(input,'http://local.test');
    assert.equal(u.origin,'http://local.test');
    assert.equal(request.headers['X-WP-Nonce'],'fixture');
    const addr=u.pathname.slice('/wp-json/wp/v2/'.length);
    if(request.method==='POST'){
      writes.push(JSON.parse(request.body));
      return {ok:false,status:400,json:async()=>({message:'Stopped after recording'})};
    }
    if(addr.startsWith('types/'))return reply({rest_base:endpoint,taxonomies:custom?['genre']:['category','post_tag']});
    if(addr==='taxonomies/genre')return reply({rest_base:'genre',name:'<Reader genres>'});
    if(addr===endpoint+'/8')return reply(original);
    if(addr!==resource)return reply([]);
    const q=u.searchParams;
    calls.push(q);
    const ids=q.get('include')?.split(',').map(Number);
    const term=q.get('search');
    if(term==='wait')await new Promise(resolve=>{finish=resolve;});
    if(term==='error')return {ok:false,status:400,json:async()=>({message:'Search busy'})};
    const filtered=ids?rows.filter(r=>ids.includes(r.id)):
      term?rows.filter(r=>r.slug.includes(term)||r.name.includes(term)):rows;
    const start=100*((Number(q.get('page'))||1)-1);
    return reply(filtered.slice(start,start+100),Math.ceil(filtered.length/100));
  };
  const fields={title:{value:'Title'},content:{value:'Body'},excerpt:{value:''},date:{value:''},status:{value:'draft'}};
  const control=group();
  const form=Object.assign(new EventTarget(),{
    elements:{namedItem:n=>fields[n]},dataset:{},
    querySelector:s=>s==='[data-term-group="0"]'?control:null,querySelectorAll:()=>[]
  });
  const panel={setAttribute(){},querySelector:s=>s==='#editor'?form:null};
  const document={documentElement:{lang},body:{dataset:{page:'editor',role:'contributor',root:'',nonce:'fixture',timezone:'UTC'}},
    querySelector:s=>s==='#panel'?panel:report};
  class FormData extends Map {
    constructor(){super([['title','Title'],['content','Body'],['excerpt',''],['date',''],['status','draft']]);}
  }
  script.runInNewContext({window:new EventTarget(),document,fetch,FormData,File:class{},URLSearchParams,
    location:{search:custom?'?post=8&post_type=book':'?post=8'},setInterval:()=>1,clearInterval(){}});
  await flush();
  assert.equal(report.textContent,undefined);
  const submit=async()=>{form.dispatchEvent(new Event('submit',{cancelable:true}));await flush();};
  return {control,calls,writes,panel,report,submit,release:()=>finish()};
}
test('assignment order survives pages, search, selected-only review, toggle back and a late result',async()=>{
  const {control:g,calls,writes,submit,release}=await run();
  assert.equal(g.items.boxes.length,100);
  assert.ok(g.get(2).checked&&g.prev.disabled&&!g.next.disabled);
  g.toggle(2);g.toggle(9);
  await g.next.onclick();
  assert.equal(g.items.boxes.length,10);
  assert.ok(g.get(107).checked&&g.next.disabled);
  assert.match(g.items.html,/日記 &amp; &lt;reviews&gt;/);
  assert.match(g.items.html,/parent #2/);
  g.toggle(108);
  g.filter.value='wait';const first=g.find.onclick();await flush();
  g.filter.value='日記 &';await g.find.onclick();
  assert.equal(calls.at(-1).get('search'),'日記 &');
  release();await first;
  assert.equal(g.items.boxes.length,1);assert.ok(g.get(107).checked);
  await g.assigned.onclick();
  assert.deepEqual(g.items.boxes.map(r=>Number(r.dataset.termId)),[107,66,9,108]);
  assert.equal(calls.at(-1).get('orderby'),'include');
  g.toggle(66);g.toggle(66);
  await g.reset.onclick();
  assert.equal(g.get(2).checked,false);
  assert.equal(g.get(9).checked,true);
  assert.equal(writes.length,0);
  await submit();
  assert.deepEqual(writes[0].categories,[107,66,9,108]);
  assert.equal(writes[0].version,3);
  assert.equal(writes[0].search,undefined);
});
test('unmodified imported assignments are omitted, changed ones obey the 100-term request bound',async()=>{
  const ids=Array.from({length:102},(_,i)=>102-i);
  const {control:g,writes,submit,report}=await run({existing:ids});
  g.toggle(13);g.toggle(13);
  await submit();
  assert.equal(writes.length,1);
  assert.ok(!Object.hasOwn(writes[0],'categories'));
  await g.assigned.onclick();assert.equal(g.items.boxes.length,100);
  await g.next.onclick();assert.deepEqual(g.items.boxes.map(r=>Number(r.dataset.termId)),[2,1]);
  g.toggle(2);await submit();
  assert.match(report.textContent,/at most 100/);
  assert.equal(writes.length,1);
  g.toggle(1);await submit();
  assert.deepEqual(writes[1].categories,ids.slice(0,100));
});
test('custom taxonomies localize controls, escape labels, retain choice during failure and handle IME',async()=>{
  const {control:g,calls,writes,panel,submit,report}=await run({existing:[107],custom:true,lang:'ja'});
  assert.match(panel.innerHTML,/&lt;Reader genres&gt;/);
  assert.match(panel.innerHTML,/スラッグ/);
  g.filter.value='notes';
  let stopped=0;
  const key={key:'Enter',preventDefault(){stopped++;}};
  g.filter.onkeydown({...key,isComposing:true});
  assert.equal(stopped,0);assert.equal(calls.length,1);
  g.filter.onkeydown(key);await flush();
  assert.equal(stopped,1);assert.ok(g.get(107).checked);
  g.toggle(107);
  g.filter.value='error';await g.find.onclick();
  assert.equal(report.textContent,'Search busy');
  assert.equal(g.get(107).checked,false);
  assert.equal(g['aria-busy'],'false');
  await submit();
  assert.deepEqual(writes[0].genre,[]);
  assert.equal(writes[0].categories,undefined);
});
test('missing rows in a selected-only view cannot silently drop an existing relationship',async()=>{
  const {control:g,writes,submit}=await run({existing:[800,2]});
  await g.assigned.onclick();
  assert.ok(g.get(800).checked);
  assert.match(g.items.html,/Unavailable/);
  g.toggle(2);await submit();
  assert.deepEqual(writes[0].categories,[800]);
});
