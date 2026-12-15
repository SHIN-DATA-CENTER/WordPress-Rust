// Exercise the shipped admin entry point without a browser, dependencies or real network.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { setImmediate as flush } from 'node:timers/promises';
import { Script } from 'node:vm';

const admin = new Script(readFileSync(new URL('../assets/admin.js', import.meta.url), 'utf8'));
async function editor({ existing = true, recovery = false, status = 'draft', templates = [], template = '', starters = [], notes, recoveredNotes, blockedNotes=false, secure=true } = {}) {
  const notice = {}, writes = [], previews=[];
  const record = { id:42, status, template, version:7, title:{raw:'Title'}, content:{raw:'Body'}, excerpt:{raw:''},
    date:'2026-12-01T10:00:00', slug:'title', link:'/title/' };
  if(notes)record.meta={footnotes:JSON.stringify(notes)};
  if(blockedNotes)record.wpr_footnotes_unavailable=true;
  const noteFields={labels:[],replaceChildren(...labels){this.labels=labels;}};
  const noteTools={querySelector:()=>noteFields};
  const values = { title:'Title', content:'Body', excerpt:'', status, date:existing ? '2026-12-01T10:00' : '',
    password:'', remove_password:'' };
  if(templates.length || template) values.template=template;
  const fields = Object.fromEntries(Object.entries(values).map(([name,value])=>[name,{value}]));
  const save = { focus(){ this.focused=true; } };
  Object.assign(fields.content,{selectionStart:4,selectionEnd:4,focus(){this.focused=true;},
    setSelectionRange(start,end){this.selectionStart=start;this.selectionEnd=end;},
    dispatchEvent(event){panel.form.dispatchEvent(event);}});
  const panel = {
    set innerHTML(html) {
      this.html=html;
      this.form=Object.assign(new EventTarget(), {
        dataset:{}, elements:{namedItem:name=>fields[name]}, submits:0,
        querySelector:sel=>sel==='#starter-pattern' ? {value:starters[0]?.name} : sel==='[data-save]' ? save : sel==='[data-note-tools]'?noteTools:{},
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
  document.createElement=tag=>tag==='textarea'?{focus(){this.focused=true;}}:tag==='label'?{append(child){this.child=child;}}:tag==='input'?{}:{
    fields:{},append(node){this.fields[node.name]=node.value;},
    submit(){assert.ok(this.attached);previews.push(this);},
    remove(){this.attached=false;}
  };
  document.body.append=node=>{node.attached=true;};
  class FormData extends Map {
    constructor() {
      super(Object.entries(fields).filter(([key])=>key!=='remove_password').map(([key,item])=>[key,item.value]));
    }
  }
  async function fetch(url,request) {
    const route=url.slice('/test/wp-json/wp/v2/'.length);
    const reads = {
      'block-patterns/patterns?_fields=name,title,content,inserter':starters,
      'types/post':{rest_base:'posts',taxonomies:[],wpr_templates:templates,wpr_footnotes:!!notes}, 'posts/42?context=edit':record,
      'posts/42/autosaves':recovery ? [{...record,id:8,...(recoveredNotes?{meta:{footnotes:JSON.stringify(recoveredNotes)}}:{})}] : []
    };
    if(request.method==='POST') writes.push({url,body:JSON.parse(request.body),nonce:request.headers['X-WP-Nonce']});
    return {ok:true,headers:{get:()=>null},json:async()=>request.method==='POST' ? record : (reads[route] || [])};
  }
  let sequence=0;
  const crypto=secure?{randomUUID:()=> '0401556f-71aa-42dd-bd8b-'+String(++sequence).padStart(12,'0')}:undefined;
  admin.runInNewContext({document,window:new EventTarget(),fetch,FormData,File:class {},URLSearchParams,Event,crypto,confirm:()=>true,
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
  const act=async action=>{panel.onclick({target:{closest:()=>({dataset:{action}})}});await flush();};
  return {form,edit,key,fields,writes,notice,save,panel,previews,act,noteFields};
}

test('starter patterns insert an editable copy without an implicit save',async()=>{
  const content='<!-- wp:query --><!-- wp:post-template /--><!-- /wp:query -->';
  const ui=await editor({starters:[{name:'core/query-standard-posts',title:'Posts & lists',content,inserter:true}]});
  assert.match(ui.panel.html,/Starter pattern<select id="starter-pattern">/);
  assert.match(ui.panel.html,/Posts &amp; lists/);
  await ui.act('insert-starter');
  assert.equal(ui.fields.content.value,'Body\n\n'+content);
  assert.equal(ui.fields.content.selectionStart,ui.fields.content.value.length);
  assert.equal(ui.writes.length,0);
  assert.equal(ui.notice.textContent,'Inserted an editable copy in source mode. Save to keep it.');
  const empty=await editor({starters:[{name:'hidden',title:'Hidden',content,inserter:false}]});
  assert.doesNotMatch(empty.panel.html,/starter-pattern/);
  await empty.act('insert-starter');
  assert.equal(empty.fields.content.value,'Body');
  assert.equal(empty.writes.length,0);
});

test('preview submits only current text and template in a separate private form, never the whole editor',async()=>{
  for(const existing of [true,false]){
    const ui=await editor({existing,recovery:existing,status:'publish',templates:[{name:'canvas',title:'Canvas'}]});
    ui.fields.content.value='Unsaved & <b>quoted</b>';
    ui.fields.password.value='not-for-preview';
    ui.fields.template.value='canvas';
    ui.edit();
    ui.panel.onclick({target:{closest:()=>({dataset:{action:'preview-text'}})}});
    await flush();
    assert.equal(ui.writes.length,0);
    assert.equal(ui.form.submits,0);
    assert.equal(ui.previews.length,1);
    const item=ui.previews[0];
    assert.equal(item.attached,false);assert.equal(item.rel,'noopener');
    assert.equal(item.method,'post');assert.equal(item.target,'_blank');
    assert.equal(item.action,'/test/wp-admin/post-preview.php');
    assert.deepEqual(item.fields,{title:'Title',content:'Unsaved & <b>quoted</b>',excerpt:'',template:'canvas',
      id:existing?'42':'0',version:existing?'7':'0',post_type:'post',_wpnonce:'test-nonce'});
  }
});

test('the template picker lists active choices and only sends a changed assignment',async()=>{
  const options=[{name:'canvas',title:'Canvas & titleless'}];
  const pick=await editor({templates:options, template:'unavailable.php'});
  assert.match(pick.panel.html,/name="template"/);
  assert.match(pick.panel.html,/Canvas &amp; titleless/);
  assert.match(pick.panel.html,/value="unavailable.php" selected>Not available in this theme/);
  pick.fields.template.value='canvas';
  pick.edit();
  assert.ok(pick.key());
  await flush();
  assert.equal(pick.writes[0].body.template,'canvas');
  const preserve=await editor({templates:options,template:'unavailable.php'});
  preserve.fields.title.value='New title';
  preserve.edit();
  preserve.key();
  await flush();
  assert.ok(!Object.hasOwn(preserve.writes[0].body,'template'));
  const clear=await editor({templates:options,template:'canvas'});
  clear.fields.template.value='';
  clear.edit();
  clear.key();
  await flush();
  assert.equal(clear.writes[0].body.template,'');
});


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

test('footnote caret insertion, preview, working copy and normal save carry the same UUID pair',async()=>{
  const ui=await editor({notes:[]});
  assert.match(ui.panel.html,/data-note-tools/);
  await ui.act('note-add');
  assert.equal(ui.noteFields.labels.length,1);
  const input=ui.noteFields.labels[0].child;
  assert.ok(input.focused);
  input.value='<em>First</em> & local';
  ui.edit();
  const ref='0401556f-71aa-42dd-bd8b-000000000001';
  const notes=[{id:ref,content:input.value}];
  const source=ui.fields.content.value;
  assert.ok(source.includes('href="#'+ref+'"')&&source.includes('id="'+ref+'-link"'));
  assert.equal(source.match(/<!-- wp:footnotes \/-->/g).length,1);
  await ui.act('preview-text');
  assert.equal(ui.writes.length,0);
  assert.equal(ui.previews[0].fields.content,source);
  assert.deepEqual(JSON.parse(ui.previews[0].fields.footnotes),notes);
  await ui.act('autosave');
  assert.match(ui.writes[0].url,/posts\/42\/autosaves$/);
  assert.deepEqual(JSON.parse(ui.writes[0].body.meta.footnotes),notes);
  ui.key();await flush();
  assert.equal(ui.writes[1].body.content,source);
  assert.equal(ui.writes[1].body.version,7);
  assert.deepEqual(JSON.parse(ui.writes[1].body.meta.footnotes),notes);
});

test('recovery restores footnote text as data, and ambiguous imports disable the controls',async()=>{
  const item={id:'afac0d43-d760-4e3b-8a5a-63817b25bd5a',content:'<strong>Saved</strong>'};
  const ui=await editor({notes:[item],recovery:true,recoveredNotes:[{...item,content:'Recovered <b>text</b>'}]});
  assert.equal(ui.noteFields.labels[0].child.value,item.content);
  await ui.act('recover');
  assert.equal(ui.noteFields.labels[0].child.value,'Recovered <b>text</b>');
  assert.equal(ui.writes.length,0);
  ui.key();await flush();
  assert.equal(JSON.parse(ui.writes[0].body.meta.footnotes)[0].content,'Recovered <b>text</b>');
  const locked=await editor({notes:[],blockedNotes:true});
  assert.match(locked.panel.html,/footnote data needs review/);
  assert.doesNotMatch(locked.panel.html,/data-note-tools/);
  await locked.act('note-add');
  locked.fields.content.value='Changed only';locked.edit();locked.key();await flush();
  assert.equal(locked.writes[0].body.meta,undefined);
});

test('custom or repeated footnote references and unsuitable caret positions are never rewritten',async()=>{
  const ui=await editor({notes:[]});
  const area=ui.fields.content;
  area.value='<strong>Story</strong>';area.setSelectionRange(3,3);
  await ui.act('note-add');
  assert.equal(area.value,'<strong>Story</strong>');
  assert.match(ui.notice.textContent,/caret/);
  area.setSelectionRange(13,13);
  await ui.act('note-add');await ui.act('note-add');
  assert.equal(ui.noteFields.labels.length,2);
  assert.equal(area.value.match(/<!-- wp:footnotes \/-->/g).length,1);
  await ui.act('note-remove');
  assert.equal(ui.noteFields.labels.length,1);
  area.value=area.value.replace('class="fn"','class="fn legacy"');
  const before=area.value;
  await ui.act('note-remove');
  assert.equal(area.value,before);
  assert.equal(ui.noteFields.labels.length,1);
  assert.match(ui.notice.textContent,/custom, missing or repeated/);
  const insecure=await editor({notes:[],secure:false});
  await insecure.act('note-add');
  assert.match(insecure.notice.textContent,/HTTPS/);
  assert.equal(insecure.fields.content.value,'Body');
});
