// Exercise the shipped admin entry point without a browser, dependencies or real network.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { setImmediate as flush } from 'node:timers/promises';
import { Script } from 'node:vm';
import { blocks } from './outline-cases.mjs';
import { parseDocument } from './pinned-parser.mjs';

const outline = new Script(readFileSync(new URL('../assets/block-focus.js', import.meta.url), 'utf8'));

const admin = new Script(readFileSync(new URL('../assets/admin.js', import.meta.url), 'utf8'));
async function editor({ existing = true, recovery = false, status = 'draft', templates = [], template = '', starters = [], savedPatterns=[], selectedPattern, extensionBlocks=[], registeredBlock, patternMode, defaultFormat, postFormat, notes, recoveredNotes, blockedNotes=false, secure=true, accept=true } = {}) {
  const notice = {}, writes = [], previews=[];
  const isPattern=patternMode!==undefined;
  const record = { id:42, status, template, version:7, title:{raw:'Title'}, content:{raw:'Body'}, excerpt:{raw:''},
    date:'2026-12-01T10:00:00', slug:'title', link:'/title/' };
  if(isPattern)record.wp_pattern_sync_status=patternMode;
  if(postFormat)record.format=postFormat;
  if(notes)record.meta={footnotes:JSON.stringify(notes)};
  if(blockedNotes)record.wpr_footnotes_unavailable=true;
  const noteFields={labels:[],replaceChildren(...labels){this.labels=labels;}};
  const noteTools={querySelector:()=>noteFields};
  const values = { title:'Title', content:'Body', excerpt:'', status, date:existing ? '2026-12-01T10:00' : '',
    password:'', remove_password:'' };
  if(isPattern)values.pattern_sync=patternMode;
  if(defaultFormat)values.format=postFormat||defaultFormat;
  if(templates.length || template) values.template=template;
  const fields = Object.fromEntries(Object.entries(values).map(([name,value])=>[name,{value}]));
  const save = { focus(){ this.focused=true; } };
  const list={
    set innerHTML(value) {this.selectedIndex=Number(/<option value="(\d+)" selected>/.exec(value)[1]);},
    focus(){this.focused=true;}
  };
  const kind={set innerHTML(html){this.value=/<option value="([^"]+)" selected>/.exec(html)?.[1]??'';}};
  const transform={},newText={value:''},before={},after={};
  const up={},down={},info={},label={},apply={},hint={},copy={},remove={},undo={};
  const chooser={hidden:true,querySelector:sel=>({
    '[data-outline-type]':kind,'[data-outline-text]':newText,'[data-action="outline-transform"]':transform,
    '[data-action="outline-before"]':before,'[data-action="outline-after"]':after,
    '[data-outline-name]':label,'[data-action="outline-rename"]':apply,'[data-outline-hint]':hint,
    '[data-action="outline-copy"]':copy,'[data-action="outline-remove"]':remove,'[data-action="outline-undo"]':undo,
    '[data-outline-index]':list,'[data-action="outline-up"]':up,
    '[data-action="outline-down"]':down,'[data-outline-status]':info
  })[sel]};
  Object.assign(fields.content,{selectionStart:4,selectionEnd:4,focus(){this.focused=true;},
    setSelectionRange(start,end){this.selectionStart=start;this.selectionEnd=end;},
    dispatchEvent(event){panel.form.dispatchEvent(event);}});
  const panel = {
    set innerHTML(html) {
      this.html=html;
      this.form=Object.assign(new EventTarget(), {
        dataset:{}, elements:{namedItem:name=>fields[name]}, submits:0,
        querySelector:sel=>sel==='[data-block-outline]'?chooser:sel==='textarea[name="content"]'?fields.content:
          sel==='[data-image-picker]'?{querySelector:()=>new EventTarget()}:
          sel==='#extension-block'?{value:extensionBlocks[0]?.name}:
          sel==='#copy-pattern'?{value:String(savedPatterns.find(p=>p.wp_pattern_sync_status==='unsynced')?.id)}:
          sel==='#insert-source'?{value:String(savedPatterns.find(p=>p.wp_pattern_sync_status!=='unsynced')?.id)}:
          sel==='#starter-pattern' ? {value:starters[0]?.name} : sel==='[data-save]' ? save : sel==='[data-note-tools]'?noteTools:{},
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
    body:{dataset:{page:'editor',role:savedPatterns.length||isPattern?'editor':'contributor',root:'/test',nonce:'test-nonce',timezone:'UTC'}},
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
    if(route.startsWith('blocks/13?')||route.startsWith('blocks/15?')){
      return {ok:true,headers:{get:()=>null},json:async()=>selectedPattern};
    }
    const reads = {
      'blocks?per_page=100&status=publish&context=edit&_fields=id,title,wp_pattern_sync_status,wpr_pattern_sync_unavailable':savedPatterns,
      'types/wp_block':{rest_base:'blocks',taxonomies:[]},'blocks/42?context=edit':record,
      'block-patterns/patterns?_fields=name,title,content,inserter':starters,
      'block-types/library/source?_fields=name,wpr_post_type':registeredBlock,
      'types/post':{rest_base:'posts',taxonomies:[],wpr_blocks:extensionBlocks,wpr_default_post_format:defaultFormat,wpr_templates:templates,wpr_footnotes:!!notes}, 'posts/42?context=edit':record,
      'posts/42/autosaves':recovery ? [{...record,id:8,...(recoveredNotes?{meta:{footnotes:JSON.stringify(recoveredNotes)}}:{})}] : []
    };
    if(request.method==='POST') writes.push({url,body:JSON.parse(request.body),nonce:request.headers['X-WP-Nonce']});
    return {ok:true,headers:{get:()=>null},json:async()=>request.method==='POST' ? record : (reads[route] || [])};
  }
  let sequence=0;
  const crypto=secure?{randomUUID:()=> '0401556f-71aa-42dd-bd8b-'+String(++sequence).padStart(12,'0')}:undefined;
  const window=Object.assign(new EventTarget(),{wp:{blocks,blockSerializationDefaultParser:{parse:parseDocument}}});
  document.head={append(css,script){
    assert.ok(css.href.endsWith('editor.css'));
    assert.ok(script.src.endsWith('editor.js'));
    outline.runInNewContext({window,Event,TextEncoder},{timeout:1500,contextCodeGeneration:{strings:false,wasm:false}});
    window.wprMount=()=>{};
    script.onload();
  }};
  admin.runInNewContext({document,window,fetch,FormData,File:class {},URLSearchParams,Event,crypto,confirm:()=>accept,
    location:{search:isPattern?'?post=42&post_type=wp_block':existing ? '?post=42' : ''},history:{replaceState(){}},setInterval:()=>1,clearInterval(){}});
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
  return {form,edit,key,fields,writes,notice,save,panel,previews,act,noteFields,chooser,list,up,down,info,label,apply,hint,copy,remove,undo,kind,transform,newText,before,after};
}

test('block labels can be applied from the keyboard without submitting until an explicit save',async()=>{
  const ui=await editor();
  const body='<!-- wp:paragraph --><p>First</p><!-- /wp:paragraph -->';
  const tail='\n<!-- wp:missing {"originalName":"previous/type"} /-->';
  ui.fields.content.value=body+tail;
  await ui.act('outline');
  assert.equal(ui.apply.disabled,false,ui.notice.textContent);
  ui.label.value='Intro 📘';
  ui.apply.click=()=>{ui.pending=ui.act('outline-rename');};
  let prevented=false;
  const enter={key:'Enter',preventDefault(){prevented=true;}};
  ui.label.onkeydown({...enter,isComposing:true});
  assert.equal(prevented,false);
  assert.equal(ui.fields.content.value,body+tail);
  ui.label.onkeydown(enter);
  await ui.pending;
  assert.equal(prevented,true);
  assert.equal(ui.fields.content.value,body.replace('paragraph -->','paragraph {"metadata":{"name":"Intro 📘"}} -->')+tail);
  assert.equal(ui.label.value,'Intro 📘');
  assert.equal(ui.list.selectedIndex,0);
  assert.match(ui.notice.textContent,/Save to keep/);
  ui.list.selectedIndex=1;
  ui.list.onchange();
  assert.equal(ui.label.disabled,true);
  assert.equal(ui.apply.disabled,true);
  assert.equal(ui.writes.length,0);
  assert.equal(ui.form.submits,0);
  ui.key();
  await flush();
  assert.equal(ui.writes[0].body.content,ui.fields.content.value);
});

test('browse blocks selects the post-move row, announces state and waits for an explicit save',async()=>{
  const ui=await editor();
  const a='<!-- wp:paragraph --><p>One</p><!-- /wp:paragraph -->';
  const b='<!-- wp:heading --><h2>Two</h2><!-- /wp:heading -->';
  const tail='\n<!-- wp:example/opaque /-->';
  ui.fields.content.value=a+'\n\n'+b+tail;
  ui.edit();
  await ui.act('outline');
  assert.match(ui.panel.html,/data-outline-status role="status"/);
  assert.equal(ui.chooser.hidden,false,ui.notice.textContent);
  assert.equal(ui.list.focused,true);
  assert.equal(ui.list.selectedIndex,0);
  assert.equal(ui.up.disabled,true);
  assert.equal(ui.down.disabled,false);
  ui.list.selectedIndex=2;
  ui.list.onchange();
  assert.equal(ui.up.disabled,true);
  assert.equal(ui.down.disabled,true);
  assert.match(ui.info.textContent,/No unlocked/);
  ui.list.selectedIndex=0;
  ui.list.onchange();
  await ui.act('outline-down');
  assert.equal(ui.list.selectedIndex,1);
  assert.equal(ui.fields.content.value,b+'\n\n'+a+tail);
  assert.equal(ui.down.disabled,true);
  assert.equal(ui.up.disabled,false);
  assert.match(ui.notice.textContent,/Moved 2\. core\/paragraph/);
  await ui.act('outline-up');
  assert.equal(ui.list.selectedIndex,0);
  assert.equal(ui.fields.content.value,a+'\n\n'+b+tail);
  await ui.act('outline-down');
  assert.equal(ui.writes.length,0);
  assert.equal(ui.key(),true);
  await flush();
  assert.equal(ui.writes.length,1);
  assert.equal(ui.writes[0].body.content,b+'\n\n'+a+tail);
  assert.equal(ui.writes[0].body.status,'draft');
});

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

const independent={id:13,status:'publish',title:{raw:'Notice <sample>'},wp_pattern_sync_status:'unsynced',
  content:{raw:'<!-- wp:paragraph --><p>Snapshot</p><!-- /wp:paragraph -->'}};
const synced={id:15,status:'publish',title:{rendered:'Brief'},wp_pattern_sync_status:'partial'};
test('Local unsynced patterns copy only the currently published raw body and keep the post unsaved',async()=>{
  const ui=await editor({savedPatterns:[independent,synced],selectedPattern:independent});
  assert.ok(ui.panel.html.includes('Notice &lt;sample&gt;'));
  await ui.act('insert-copy');
  assert.equal(ui.fields.content.value,'Body\n\n'+independent.content.raw);
  assert.equal(ui.writes.length,0);
  const ref=await editor({savedPatterns:[independent,synced],selectedPattern:synced});
  await ref.act('insert-pattern');
  assert.equal(ref.fields.content.value,'Body\n\n<!-- wp:block {"ref":15} /-->');
  assert.equal(ref.writes.length,0);
});
test('Changed pattern modes or visibility require a fresh review before inserting',async()=>{
  for(const patch of [{status:'private'},{wp_pattern_sync_status:''},{wpr_pattern_sync_unavailable:true}]){
    const ui=await editor({savedPatterns:[independent],selectedPattern:{...independent,...patch}});
    await ui.act('insert-copy');
    assert.equal(ui.fields.content.value,'Body');
    assert.equal(ui.notice.className,'error');
    assert.deepEqual(ui.writes,[]);
  }
});
test('Pattern editor writes only explicit metadata changes including the sync reset',async()=>{
  for(const [before,after] of [['','unsynced'],['partial',''],['unsynced','unsynced']]){
    const ui=await editor({patternMode:before});
    ui.fields.pattern_sync.value=after;
    ui.edit();ui.key();await flush();
    assert.equal(ui.writes.length,1,ui.notice.textContent);
    const [{body}]=ui.writes;
    assert.equal(body.pattern_sync,undefined);
    if(before!==after)assert.deepEqual(body.meta,{wp_pattern_sync_status:after||null});
    else assert.equal(body.meta,undefined);
  }
});

test('Admin chooses a format on new posts but leaves an existing selection alone',async()=>{
  const fresh=await editor({existing:false,defaultFormat:'video'});
  assert.match(fresh.panel.html,/<option value="video" selected>Video/);
  fresh.edit();fresh.key();await flush();
  assert.equal(fresh.writes[0].body.format,'video');
  const saved=await editor({defaultFormat:'video',postFormat:'aside'});
  assert.match(saved.panel.html,/<option value="aside" selected>Aside/);
  saved.edit();saved.key();await flush();
  assert.equal(saved.writes[0].body.format,undefined);
  const chosen=await editor({defaultFormat:'video',postFormat:'aside'});
  chosen.fields.format.value='standard';chosen.edit();chosen.key();await flush();
  assert.equal(chosen.writes[0].body.format,'standard');
});

test('Insert a currently registered native block in source mode without saving',async()=>{
  const name='library/source',extensionBlocks=[{name,title:'Source <detail>'}];
  const ui=await editor({extensionBlocks,registeredBlock:{name,wpr_post_type:'post'}});
  assert.match(ui.panel.html,/Source &lt;detail&gt;/);
  await ui.act('insert-extension');
  assert.equal(ui.fields.content.value,'Body\n\n<!-- wp:library/source /-->');
  assert.equal(ui.writes.length,0);
  for(const registeredBlock of [undefined,{name,wpr_post_type:'book'}]){
    const stale=await editor({extensionBlocks,registeredBlock});
    await stale.act('insert-extension');
    assert.equal(stale.fields.content.value,'Body');
    assert.equal(stale.notice.className,'error');
    assert.equal(stale.writes.length,0);
  }
});

test('duplicate, remove and one-step undo stay in the source form until deliberate save',async()=>{
  const ui=await editor();
  const p='<!-- wp:paragraph --><p>Body</p><!-- /wp:paragraph -->';
  const q='<!-- wp:heading --><h2>Title</h2><!-- /wp:heading -->';
  ui.fields.content.value=p+'\n'+q;
  await ui.act('outline');
  assert.equal(ui.copy.disabled,false);assert.equal(ui.remove.disabled,false);assert.equal(ui.undo.disabled,true);
  await ui.act('outline-copy');
  assert.equal(ui.fields.content.value,p+p+'\n'+q);assert.equal(ui.list.selectedIndex,1);
  assert.equal(ui.undo.disabled,false);
  await ui.act('outline-undo');
  assert.equal(ui.fields.content.value,p+'\n'+q);assert.equal(ui.list.selectedIndex,0);
  assert.equal(ui.undo.disabled,true);
  await ui.act('outline-remove');
  assert.equal(ui.fields.content.value,'\n'+q);assert.equal(ui.remove.disabled,true);
  assert.equal(ui.writes.length,0);
  await ui.act('outline-undo');
  await ui.act('outline-copy');
  ui.key();await flush();
  assert.equal(ui.writes.length,1);assert.equal(ui.writes[0].body.content,p+p+'\n'+q);
});
test('confirmation can cancel removal and a changed source cannot be undone from a stale list',async()=>{
  const ui=await editor({accept:false});
  const p='<!-- wp:paragraph --><p>Body</p><!-- /wp:paragraph -->';
  ui.fields.content.value=p+p;await ui.act('outline');
  await ui.act('outline-remove');assert.equal(ui.fields.content.value,p+p);
  await ui.act('outline-copy');assert.equal(ui.fields.content.value,p+p+p);
  ui.fields.content.value='Later source';
  await ui.act('outline-undo');
  assert.equal(ui.fields.content.value,'Later source');
  assert.match(ui.notice.textContent,/Undo is unavailable/);
  assert.equal(ui.writes.length,0);
});

test('outline type switching, insertion and undo avoid saving field helpers as post data',async()=>{
  const ui=await editor();
  const p='<!-- wp:paragraph --><p>Page</p><!-- /wp:paragraph -->';
  const h='<!-- wp:heading {"level":4} --><h4 class="wp-block-heading">Page</h4><!-- /wp:heading -->';
  ui.fields.content.value=p;
  await ui.act('outline');
  assert.equal(ui.kind.value,'paragraph');assert.equal(ui.transform.disabled,true);
  assert.equal(ui.before.disabled,false);assert.equal(ui.after.disabled,false);
  ui.kind.value='h4';await ui.kind.onchange();assert.equal(ui.transform.disabled,false);
  await ui.act('outline-transform');assert.equal(ui.fields.content.value,h);
  await ui.act('outline-undo');assert.equal(ui.fields.content.value,p);
  ui.kind.value='h2';ui.newText.value='New & <title>';await ui.newText.oninput();
  assert.equal(ui.transform.disabled,true);
  await ui.act('outline-before');
  const added='<!-- wp:heading -->\n<h2 class="wp-block-heading">New &amp; &lt;title&gt;</h2>\n<!-- /wp:heading -->';
  assert.equal(ui.fields.content.value,added+p);
  assert.equal(ui.list.selectedIndex,0);assert.equal(ui.newText.value,'');assert.equal(ui.writes.length,0);
  ui.kind.value='paragraph';ui.newText.value='Plain.';
  ui.after.click=()=>{ui.pending=ui.act('outline-after');};
  let cancelled=false;
  const event={key:'Enter',preventDefault(){cancelled=true;}};
  ui.newText.onkeydown({...event,isComposing:true});assert.equal(cancelled,false);
  ui.newText.onkeydown(event);await ui.pending;
  assert.equal(cancelled,true);assert.equal(ui.list.selectedIndex,1);
  const expected=added+'<!-- wp:paragraph -->\n<p>Plain.</p>\n<!-- /wp:paragraph -->'+p;
  assert.equal(ui.fields.content.value,expected);
  ui.key();await flush();
  assert.equal(ui.writes.length,1);assert.equal(ui.writes[0].body.content,expected);
  assert.equal(ui.writes[0].body.kind,undefined);assert.equal(ui.writes[0].body.newText,undefined);
});

test('a pending line can cancel save; a stale outline cannot insert into a changed draft',async()=>{
  const ui=await editor({accept:false});
  const p='<!-- wp:paragraph --><p>Page</p><!-- /wp:paragraph -->';
  ui.fields.content.value=p;
  await ui.act('outline');
  ui.newText.value='Not yet inserted';
  ui.key();await flush();
  assert.equal(ui.writes.length,0);assert.equal(ui.newText.value,'Not yet inserted');
  ui.fields.content.value=p+p;
  await ui.act('outline-after');
  assert.match(ui.notice.textContent,/source changed/);
  assert.equal(ui.fields.content.value,p+p);
  assert.equal(ui.newText.value,'Not yet inserted');
  assert.equal(ui.writes.length,0);
});
