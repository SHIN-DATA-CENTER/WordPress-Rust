// Exercise the shipped admin entry point without a browser, dependencies or real network.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { setImmediate as flush } from 'node:timers/promises';
import { Script } from 'node:vm';

const admin = new Script(readFileSync(new URL('../assets/admin.js', import.meta.url), 'utf8'));
async function editor({ existing = true, recovery = false, status = 'draft' } = {}) {
  const notice = {}, writes = [];
  const record = { id:42, status, version:7, title:{raw:'Title'}, content:{raw:'Body'}, excerpt:{raw:''},
    date:'2026-12-01T10:00:00', slug:'title', link:'/title/' };
  const values = { title:'Title', content:'Body', excerpt:'', status, date:existing ? '2026-12-01T10:00' : '',
    password:'', remove_password:'' };
  const fields = Object.fromEntries(Object.entries(values).map(([name,value])=>[name,{value}]));
  const save = { focus(){ this.focused=true; } };
  const panel = {
    set innerHTML(html) {
      this.html=html;
      this.form=Object.assign(new EventTarget(), {
        dataset:{}, elements:{namedItem:name=>fields[name]}, submits:0,
        querySelector:sel=>sel==='[data-save]' ? save : {},
        querySelectorAll:()=>[],
        requestSubmit(button) {
          assert.equal(button,save);
          this.submits++;
          this.dispatchEvent(new Event('submit',{cancelable:true}));
        }
      });
    },
    querySelector(sel){ return sel==='#editor' ? this.form : null; },
    setAttribute(){}
  };
  const document = {
    body:{dataset:{page:'editor',role:'contributor',root:'/test',nonce:'test-nonce',timezone:'UTC'}},
    querySelector:sel=>sel==='#panel' ? panel : notice
  };
  class FormData extends Map {
    constructor() {
      super(Object.entries(fields).filter(([key])=>key!=='remove_password').map(([key,item])=>[key,item.value]));
    }
  }
  async function fetch(url,request) {
    const route=url.slice('/test/wp-json/wp/v2/'.length);
    const reads = {
      'types/post':{rest_base:'posts',taxonomies:[]}, 'posts/42?context=edit':record,
      'posts/42/autosaves':recovery ? [{...record,id:8}] : []
    };
    if(request.method==='POST') writes.push({url,body:JSON.parse(request.body),nonce:request.headers['X-WP-Nonce']});
    return {ok:true,headers:{get:()=>null},json:async()=>request.method==='POST' ? record : (reads[route] || [])};
  }
  admin.runInNewContext({document,window:new EventTarget(),fetch,FormData,File:class {},URLSearchParams,
    location:{search:existing ? '?post=42' : ''},history:{replaceState(){}},setInterval:()=>1,clearInterval(){}});
  await flush();
  assert.match(panel.html,/data-save aria-keyshortcuts="Control\+S Meta\+S"/);
  const form=panel.form;
  const edit=()=>form.dispatchEvent(new Event('input'));
  const key=(override={},handled=false)=>{
    const event=Object.assign(new Event('keydown',{cancelable:true}),{key:'s',ctrlKey:true,metaKey:false},override);
    if(handled) event.preventDefault();
    form.dispatchEvent(event);
    return event.defaultPrevented;
  };
  return {form,edit,key,fields,writes,notice,save};
}

test('Ctrl+S sends one normal version-checked save, even with repeated keys',async()=>{
  const {form,edit,key,fields,writes,notice}=await editor();
  assert.ok(key()); // Clean editor suppresses the browser Save Page dialog without writing.
  assert.equal(form.submits,0);
  fields.content.value='Changed';
  edit();
  assert.ok(key({repeat:true}));
  assert.equal(form.submits,0);
  assert.ok(key());
  assert.ok(key());
  assert.equal(form.submits,1);
  await flush();
  assert.deepEqual(writes,[{url:'/test/wp-json/wp/v2/posts/42',nonce:'test-nonce',
    body:{title:'Title',content:'Changed',excerpt:'',status:'draft',version:7,autosave_id:0}}]);
  assert.match(notice.textContent,/Saved as draft/);
});

test('Command+S on a new post uses the regular draft creation route',async()=>{
  const {edit,key,writes}=await editor({existing:false});
  edit();
  assert.ok(key({ctrlKey:false,metaKey:true,key:'S'}));
  await flush();
  assert.equal(writes.length,1);
  assert.equal(writes[0].url,'/test/wp-json/wp/v2/posts');
  assert.equal(writes[0].body.status,'draft');
  assert.equal(writes[0].body.version,undefined);
});

test('other combinations, IME and previously handled events do not submit',async()=>{
  const {form,edit,key}=await editor();
  edit();
  for(const other of [{ctrlKey:false},{metaKey:true},{shiftKey:true},{altKey:true},
    {key:'p'},{isComposing:true},{keyCode:229}]) assert.equal(key(other),false);
  key({},true);
  assert.equal(form.submits,0);
});

test('changed publication settings require explicit confirmation through Save',async()=>{
  for(const [name,change] of [['status',{value:'publish'}],['date',{value:'2027-01-01T12:00'}],
    ['password',{value:'example'}],['remove_password',{checked:true}]]){
    const {fields,edit,key,save,form,notice}=await editor();
    Object.assign(fields[name],change);
    edit();
    assert.ok(key());
    assert.equal(form.submits,0);
    assert.equal(save.focused,true);
    assert.match(notice.textContent,/Review/);
  }
});

test('unresolved autosaves still block keyboard saves',async()=>{
  const {edit,key,writes,notice}=await editor({recovery:true});
  edit();
  assert.ok(key());
  await flush();
  assert.equal(writes.length,0);
  assert.match(notice.textContent,/Recover or discard/);
});
