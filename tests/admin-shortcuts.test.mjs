// Exercise the shipped admin entry point without a browser, dependencies or real network.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { setImmediate as flush } from 'node:timers/promises';
import { Script } from 'node:vm';
import { blocks, outlineCases } from './outline-cases.mjs';
import { recovery as localControls } from './private-drafts-fixture.mjs';
import { randomUUID } from 'node:crypto';
import { parseDocument } from './pinned-parser.mjs';

const outline = new Script(readFileSync(new URL('../assets/block-focus.js', import.meta.url), 'utf8'));

const admin = new Script(readFileSync(new URL('../assets/admin.js', import.meta.url), 'utf8'));
async function editor({ existing = true, recovery = false, status = 'draft', templates = [], template = '', starters = [], savedPatterns=[], selectedPattern, extensionBlocks=[], registeredBlock, patternMode, defaultFormat, postFormat, notes, recoveredNotes, blockedNotes=false, secure=true, accept=true, local, reject=0,catalog,blockTypes=[],prompt=()=>null } = {}) {
  let timer;
  const blockReads=[];
  const notice = {}, writes = [], previews=[],queries=[],stamp={};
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
    set innerHTML(value) {this.markup=value;this.selectedIndex=Number(/<option value="(\d+)" selected>/.exec(value)[1]);},
    focus(){this.focused=true;}
  };
  const kind={set innerHTML(html){this.markup=html;this.value=/<option value="([^"]+)" selected>/.exec(html)?.[1]??'';}};
  const line={},transform={},newText={value:''},before={},after={};
  const up={},down={},info={},label={},apply={},hint={},copy={},remove={},undo={};
  const review={},output={};
  const chooser={hidden:true,querySelector:sel=>({
    '[data-outline-review]':review,'[data-outline-output]':output,
    '[data-action="outline-line"]':line,'[data-outline-type]':kind,'[data-outline-text]':newText,'[data-action="outline-transform"]':transform,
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
          sel==='#starter-pattern' ? {value:starters[0]?.name} : sel==='[data-copy-status]'?stamp:sel==='[data-save]' ? save : sel==='[data-note-tools]'?noteTools:{},
        querySelectorAll:()=>[],
        requestSubmit(button) {
          assert.equal(button,save);
          this.submits++;
          this.dispatchEvent(new Event('submit',{cancelable:true}));
        }
      });
    },
    querySelector(sel){ return sel==='#editor' ? this.form : sel==='[data-local-copy]'?local?.slot:null; },
    setAttribute(){}
  };
  const document = {
    documentElement:{lang:catalog?'ja':'en'},
    body:{dataset:{page:'editor',editorCatalog:JSON.stringify(catalog),role:savedPatterns.length||isPattern?'editor':'contributor',root:'/test',nonce:'test-nonce',timezone:'UTC',currentUser:'7'}},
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
    if(route.startsWith('block-types/core?')){
      blockReads.push(route);
      return {ok:blockTypes!==null,status:503,headers:{get:()=>null},json:async()=>blockTypes??{}};
    }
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
    if(reject&&request.method==='POST')return {ok:false,status:reject,json:async()=>({message:'Failed write'})};
    return {ok:true,headers:{get:()=>null},json:async()=>request.method==='POST' ? record : (reads[route] || [])};
  }
  let sequence=0;
  const crypto=secure?{randomUUID:()=> '0401556f-71aa-42dd-bd8b-'+String(++sequence).padStart(12,'0')}:undefined;
  const window=Object.assign(new EventTarget(),{wp:{blocks,blockSerializationDefaultParser:{parse:parseDocument}}});
  if(local)window.wprLocalCopy=local.start;
  document.head={append(css,script){
    assert.ok(css.href.endsWith('editor.css'));
    assert.ok(script.src.endsWith('editor.js'));
    outline.runInNewContext({window,Event,TextEncoder},{timeout:1500,contextCodeGeneration:{strings:false,wasm:false}});
    window.wprMount=()=>{};
    script.onload();
  }};
  admin.runInNewContext({document,window,fetch,prompt,FormData,File:class {},URLSearchParams,Event,crypto,confirm:message=>{queries.push(message);return accept;},
    location:{origin:'https://local.example.test',search:isPattern?'?post=42&post_type=wp_block':existing ? '?post=42' : ''},history:{replaceState(){}},setInterval:fn=>{timer=fn;return 1;},clearInterval(){}});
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
  return {tick:()=>timer?.(),blockReads,form,edit,key,fields,writes,notice,queries,stamp,save,panel,previews,act,noteFields,chooser,list,up,down,info,label,apply,hint,copy,remove,undo,kind,transform,newText,before,after,line};
}


// A deliberately small browser dictionary: untranslated keys must fall back
// to the original UI. tests/admin_locale.rs checks the actual HTTP catalog.
const ja={
 'Edit post':'投稿を編集','Browse blocks':'ブロック一覧','Title':'タイトル','Save':'保存',
 'Paragraph':'段落','Heading {level}':'見出し{level}','Draft':'下書き','Template':'テンプレート',
 'Updated {block}. Save to keep the change.':'「{block}」の名前を変更しました。確定するには保存してください。',
 'No delimited blocks. Classic text remains in the source editor.':'区切り付きのブロックがありません。',
 'Remove {block} and its contents from this draft?':'「{block}」とその内容を削除しますか？',
 'Visibility, publish date or password changed. Review these settings, then choose Save.':'公開状態、公開日時またはパスワードが変わりました。',
 'Recover or discard the previous working copy first.':'先に前回の作業コピーを復元するか破棄してください。',
 'Saved as {status}.':'{status}として保存しました。',
 'Save working copy':'作業コピーを保存','Recover in editor':'エディターに復元',
 'Working copy recovered into the editor. Save to apply.':'作業コピーをエディターに復元しました。',
 ' (replaces page body)':'（ページ本文を置き換えます）',
 'Search images':'画像を検索','Post format':'投稿フォーマット','Video':'動画',
 'Edit pattern':'パターンを編集','Synced with overrides':'上書きを許可して同期'
};

test('Japanese editor localizes native controls and leaves literal labels, templates and post content alone',async()=>{
  const ui=await editor({catalog:ja,accept:false,templates:[{name:'custom',title:'Save <Heading>',generated:true}],postFormat:'video',savedPatterns:[{id:5,title:{raw:'Title'}}]});
  for(const text of ['投稿を編集','ブロック一覧','下書き','テンプレート','Save &lt;Heading&gt;（ページ本文を置き換えます）',
    'タイトル<input name="title" type="text" value="Title"','動画','投稿フォーマット','画像を検索','作業コピーを保存']){
    assert.ok(ui.panel.html.includes(text),text);
  }
  assert.match(ui.panel.html,/data-block-outline hidden lang="ja"/);
  assert.match(ui.panel.html,/class="wpr-editor" hidden lang="en"/);
  assert.match(ui.panel.html,/View saved/);
  await ui.act('outline');
  assert.equal(ui.notice.lang,'ja');
  assert.match(ui.notice.textContent,/区切り付き/);
  const body='<!-- wp:paragraph --><p>Save</p><!-- /wp:paragraph -->';
  ui.fields.content.value=body+body;
  await ui.act('outline');
  assert.match(ui.kind.markup,/見出し2/);
  assert.match(ui.kind.markup,/段落/);
  ui.label.value='Save $& {block} <Title>';
  await ui.act('outline-rename');
  assert.equal(ui.notice.lang,'ja');
  assert.equal(ui.notice.textContent,'「1. Save $& {block} <Title> · core/paragraph」の名前を変更しました。確定するには保存してください。');
  assert.ok(ui.list.markup.includes('Save $&amp; {block} &lt;Title&gt;'));
  const changed=ui.fields.content.value;
  await ui.act('outline-remove');
  assert.equal(ui.queries.at(-1),'「1. Save $& {block} <Title> · core/paragraph」とその内容を削除しますか？');
  assert.equal(ui.fields.content.value,changed);
  assert.equal(ui.writes.length,0);
  ui.edit();ui.key();await flush();
  assert.equal(ui.writes.length,1);
  assert.equal(ui.writes[0].body.content,changed);
  assert.equal(ui.writes[0].body.status,'draft');
  assert.equal(ui.writes[0].body.title,'Title');
  assert.equal(ui.notice.textContent,'下書きとして保存しました。');
});

test('localized recovery and visibility prompts keep the existing save boundaries',async()=>{
  const ui=await editor({catalog:ja,recovery:true});
  assert.match(ui.panel.html,/エディターに復元/);
  ui.edit();ui.key();await flush();
  assert.equal(ui.notice.lang,'ja');
  assert.match(ui.notice.textContent,/先に前回の作業コピー/);
  assert.equal(ui.writes.length,0);
  await ui.act('recover');
  assert.match(ui.stamp.textContent,/作業コピーをエディターに復元/);
  ui.fields.status.value='pending';
  ui.key();await flush();
  assert.equal(ui.notice.lang,'ja');
  assert.match(ui.notice.textContent,/公開状態、公開日時/);
  assert.equal(ui.writes.length,0);
  const pattern=await editor({catalog:ja,patternMode:'partial'});
  assert.match(pattern.panel.html,/パターンを編集/);
  assert.match(pattern.panel.html,/value="partial" selected>上書きを許可して同期/);
});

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

test('block review labels problem rows and never uploads the draft or drops an unknown sibling',async()=>{
  const info=outlineCases().map(({name})=>({name,is_dynamic:name==='core/site-title'}));
  const ui=await editor({blockTypes:info,extensionBlocks:[{name:'library/source',title:'Source'}]});
  const known='<!-- wp:paragraph --><p>Trailhead</p><!-- /wp:paragraph -->';
  const tail='\n<!-- wp:custom/route {"map":"保留"} --><p>Keep exactly.</p><!-- /wp:custom/route -->\n'+
             '<!-- wp:library/source /-->\n<!-- wp:rss /-->\n<!-- wp:site-title /-->';
  ui.fields.content.value=known+tail;
  await ui.act('outline');
  assert.equal(ui.chooser.hidden,false,ui.notice.textContent);
  const status=ui.chooser.querySelector('[data-outline-review]');
  assert.match(status.textContent,/Blocks to review: 2\./);
  assert.equal((ui.list.markup.match(/\[Review\]/g)||[]).length,2);
  for(const [number,expected] of [/Uses saved/,/Unsupported block/,/local extension/,/Only article feeds/,/Native block/].entries()){
    ui.list.selectedIndex=number;ui.list.onchange();
    assert.match(ui.chooser.querySelector('[data-outline-output]').textContent,expected);
  }
  assert.deepEqual(ui.blockReads,['block-types/core?_fields=name,is_dynamic']);
  assert.equal(ui.writes.length,0);
  assert.equal(ui.fields.content.value,known+tail);
  ui.list.selectedIndex=0;ui.list.onchange();
  ui.label.value='Field label';
  await ui.act('outline-rename');
  assert.ok(ui.fields.content.value.endsWith(tail));
  assert.equal(ui.writes.length,0);
  await ui.act('outline-undo');
  assert.equal(ui.fields.content.value,known+tail);
  assert.equal(ui.writes.length,0);
});

test('unavailable block catalog does not hide the source or mislabel it as supported',async()=>{
  const ui=await editor({blockTypes:null});
  const input='<!-- wp:paragraph --><p>Not sent</p><!-- /wp:paragraph -->';
  ui.fields.content.value=input;
  await ui.act('outline');
  assert.equal(ui.chooser.hidden,false,ui.notice.textContent);
  assert.match(ui.chooser.querySelector('[data-outline-output]').textContent,/Block information unavailable/);
  assert.equal(ui.fields.content.value,input);
  assert.equal(ui.writes.length,0);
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

test('Edit text replaces only a plain line, allows cancellation and one-step undo, and never submits the helper',async()=>{
  const calls=[];
  const responses=[null,'Fish & tea','緑 <tea> & coffee'];
  const ui=await editor({prompt:(message,initial)=>{calls.push([message,initial]);return responses.shift();}});
  const src='<!-- wp:paragraph --><p>Fish &amp; tea</p><!-- /wp:paragraph -->';
  ui.fields.content.value=src;
  await ui.act('outline');
  assert.equal(ui.line.disabled,false);
  await ui.act('outline-line');await ui.act('outline-line');
  assert.equal(ui.fields.content.value,src);assert.equal(ui.undo.disabled,true);
  await ui.act('outline-line');
  assert.equal(calls.length,3);assert.ok(calls.every(([,initial])=>initial==='Fish & tea'));
  assert.equal(ui.fields.content.value,src.replace('Fish &amp; tea','緑 &lt;tea&gt; &amp; coffee'));
  assert.equal(ui.writes.length,0);assert.equal(ui.undo.disabled,false);
  await ui.act('outline-undo');assert.equal(ui.fields.content.value,src);
  ui.fields.content.value=src.replace('Fish','<em>Fish</em>');
  await ui.act('outline');
  assert.equal(ui.line.disabled,true);
  await ui.act('outline-line');assert.equal(calls.length,3);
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

test('recover encrypted fields without changing publication choices; resume autosaves only after explicit save',async()=>{
  const phrase=randomUUID();
  const local=localControls(),a=await editor({notes:[],local});
  assert.match(a.panel.html,/<\/form>\s*<details class="card" data-local-copy hidden>/);
  a.fields.title.value='Old title';
  a.fields.password.value='Not a recovery field';
  a.fields.status.value='publish';
  a.fields.excerpt.value='Locally edited excerpt';
  await a.act('note-add');
  a.noteFields.labels[0].child.value='Very private footnote';
  a.edit();
  const source=a.fields.content.value;
  const file=await local.encrypt(phrase);
  assert.equal(a.writes.length,0);
  const restore=localControls(),b=await editor({notes:[],local:restore});
  const review=await restore.review(file,phrase);
  assert.match(review,/Very private footnote/);
  assert.doesNotMatch(review,/Not a recovery field|publish|test-nonce/);
  restore.controls['use-body'].checked=true;
  restore.controls['use-excerpt'].checked=true;
  await restore.click('use');
  assert.equal(b.fields.title.value,'Title');
  assert.equal(b.fields.password.value,'');
  assert.equal(b.fields.status.value,'draft');
  assert.equal(b.fields.content.value,source);
  assert.equal(b.fields.excerpt.value,'Locally edited excerpt');
  assert.equal(b.noteFields.labels[0].child.value,'Very private footnote');
  b.key();await flush();
  assert.match(b.notice.textContent,/Automatic saves paused/);
  await b.tick();
  assert.equal(b.writes.length,0);
  await b.act('autosave');
  assert.equal(b.writes.length,1);
  assert.equal(b.writes[0].body.content,source);
  assert.equal(b.writes[0].body.version,7);
  assert.equal(b.writes[0].body.autosave_id,0);
  assert.deepEqual(Object.keys(b.writes[0].body).sort(),['autosave_id','content','excerpt','meta','title','version']);
  assert(!JSON.stringify(b.writes).includes(phrase));
  b.fields.excerpt.value='Next edit';b.edit();await b.tick();
  assert.equal(b.writes.length,2);
});
test('stale writes and withdrawn access preserve the open source and stop retries; download remains possible',async()=>{
  for(const reject of [409,401,403]){
    const local=localControls(),ui=await editor({reject,local});
    ui.fields.content.value='Offline content';
    ui.edit();
    ui.key();await flush();
    assert.equal(ui.writes.length,1);
    assert.equal(ui.notice.textContent,'Failed write');
    ui.fields.title.value='More typing';ui.edit();
    await ui.tick();
    assert.equal(ui.writes.length,1);
    assert.equal(ui.fields.content.value,'Offline content');
    const phrase=randomUUID();
    const file=await local.encrypt(phrase);
    const next=localControls();
    await editor({local:next});
    assert.match(await next.review(file,phrase),/Offline content/);
    if(reject===409){
      assert.equal(await local.review(file,phrase),'');
      assert.match(local.controls.status.textContent,/conflict/);
    }
    const blocked=localControls();
    await editor({local:blocked,recovery:true});
    assert.equal(await blocked.review(file,phrase),'');
    assert.match(blocked.controls.status.textContent,/working copy/);
  }
});
