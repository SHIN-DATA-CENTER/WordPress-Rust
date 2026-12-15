// Test the actual shipped admin entry, with no DOM or network dependency.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { setImmediate as flush } from 'node:timers/promises';
import { Script } from 'node:vm';

const app = new Script(readFileSync(new URL('../assets/admin.js',import.meta.url),'utf8'));
const home='<!-- wp:home-link /-->';
const page='<!-- wp:navigation-link {"kind":"post-type","type":"page","id":10} /-->';
async function editor(source=home+'\n'+page) {
  const notice={},writes=[];
  const entry={label:{value:''},url:{value:''},tab:{checked:false}};
  const content=Object.assign(new EventTarget(),{value:source,selectionStart:0,selectionEnd:0,
    focus(){this.focused=true;},setSelectionRange(start,end){this.selectionStart=start;this.selectionEnd=end;}});
  const fields={title:{value:'Main'},content,excerpt:{value:''},date:{value:''},status:{value:'draft'}};
  const form=Object.assign(new EventTarget(),{
    elements:{namedItem:key=>fields[key]},dataset:{},
    querySelector:sel=>entry[sel.match(/^\[data-menu-field="(.*)"\]$/)?.[1]]||{},
    querySelectorAll:()=>[],
  });
  const panel={
    set innerHTML(value){this.html=value;},
    querySelector:sel=>sel==='#editor'?form:null, setAttribute(){}
  };
  const document={
    body:{dataset:{page:'editor',root:'/demo',role:'editor',nonce:'fixture',timezone:'UTC'}},
    querySelector:sel=>sel==='#panel'?panel:notice
  };
  async function fetch(url,request){
    if(request.method!=='GET') writes.push([url,request.method]);
    const data=url.endsWith('/types/wp_navigation')?{rest_base:'navigation',taxonomies:[]}: [];
    return {ok:true,json:async()=>data,headers:{get:()=>null}};
  }
  app.runInNewContext({document,window:new EventTarget(),File:class {},FormData:class {},Event,URL,URLSearchParams,TextEncoder,
    fetch,location:{search:'?post_type=wp_navigation'},history:{replaceState(){}},setInterval:()=>1,clearInterval(){}});
  await flush();
  assert.match(panel.html,/Group selected links/);
  assert.doesNotMatch(panel.html,/<input [^>]*data-menu-field[^>]*name=/);
  const click=async action=>{panel.onclick({target:{closest:()=>({dataset:{action}})}});await flush();};
  return {entry,form,content,click,writes,notice};
}

test('adds encoded custom links without saving, submitting helper fields or opening an external page',async()=>{
  const {entry,content,click,writes}=await editor();
  let changes=0;
  content.addEventListener('input',()=>changes++);
  entry.label.value='Ideas --> & <further>';
  entry.url.value='https://example.test/catalog/?one=1&two=2';
  entry.tab.checked=true;
  await click('insert-custom');
  assert.equal(changes,1);
  assert.ok(content.focused);
  assert.equal(content.selectionStart,content.value.length);
  const markup=content.value.split('\n').at(-1);
  assert.equal(markup.split('-->').length,2);
  assert.deepEqual(JSON.parse(markup.match(/^<!-- wp:navigation-link (.*) \/-->$/)[1]),{
    kind:'custom',type:'custom',label:'Ideas --> & <further>',
    url:'https://example.test/catalog/?one=1&two=2',opensInNewTab:true});
  assert.equal(entry.label.value,'');
  assert.equal(entry.tab.checked,false);
  assert.deepEqual(writes,[]);
});

test('groups only whole selected links, permits groups within groups and preserves adjacent text',async()=>{
  const {entry,content,click,writes}=await editor();
  entry.label.value='Topics';
  content.setSelectionRange(home.length+1,content.value.length);
  await click('insert-submenu');
  assert.ok(content.value.startsWith(home+'\n<!-- wp:navigation-submenu '));
  assert.ok(content.value.endsWith('\n'+page+'\n<!-- /wp:navigation-submenu -->'));
  const first=content.value;
  entry.label.value='Index';entry.url.value='/all/';
  content.setSelectionRange(0,content.value.length);
  await click('insert-submenu');
  assert.ok(content.value.includes('"url":"/all/"'));
  assert.ok(content.value.includes(first));
  assert.deepEqual(writes,[]);
});

test('partial and invalid selections, unsupported destinations, limits and busy state preserve the source',async()=>{
  for(const source of [home.slice(1),'', '<p>Not a menu</p>',page+'<!-- /wp:navigation-submenu -->',
    '<!-- wp:navigation-submenu {"label":"Group"} -->'+page, home.repeat(256)]){
    const {content,entry,click,notice}=await editor(source);
    content.setSelectionRange(0,source.length);entry.label.value='Topics';
    await click('insert-submenu');
    assert.equal(content.value,source);assert.equal(notice.className,'error');
  }
  const {entry,content,form,click,notice,writes}=await editor();
  const before=content.value;entry.label.value='Read';
  for(const bad of ['','//elsewhere.example.test/','https://user@example.test/','example.test','/two words','/a\\b']){
    entry.url.value=bad;
    await click('insert-custom');
    assert.equal(notice.className,'error');
    assert.equal(content.value,before);
  }
  form.dataset.busy='true';entry.url.value='#details';
  await click('insert-custom');
  assert.equal(content.value,before);
  assert.deepEqual(writes,[]);
});
