import { strict as assert } from 'node:assert';
import { readFileSync } from 'node:fs';
import { setImmediate as tick } from 'node:timers/promises';
import { test } from 'node:test';
import { Script } from 'node:vm';
import { parseImage } from './pinned-parser.mjs';

const read=name=>new Script(readFileSync(new URL('../assets/'+name+'.js',import.meta.url),'utf8'));
const source=read('admin'),visual=read('editor');
const origin='http://127.0.0.1:8787',root='/sites/letters';
const base=origin+root+'/wp-content/uploads/';
const item=(id,name='Image '+id)=>({
  id,status:'inherit',media_type:'image',title:{rendered:name},alt_text:'Title "<&>'+id,
  source_url:base+'写真-'+id+'.png',media_details:{sizes:{thumbnail:{source_url:base+'small-'+id+'.png'}}}
});
const one=item(6,'Sky &amp; &lt;fog&gt;');
const two=item(99,'Clouds');
const stale={...two,status:'private'};
const invalid=[stale,{...item(7),media_type:'file'},{...item(8),source_url:null},
   {...item(9),source_url:'https://example.test/picture.png'},
   {...item(10),source_url:origin+'/sites/other/wp-content/uploads/a.png'},
   {...item(11),source_url:base+'folder%2fx.png'}];

async function mount({role='author',privateNow=false,missing=false,initial=502}={}){
  const searches=[],writes=[],reads=[],visualInserts=[];
  const record={id:18,date:'2026-12-01T12:00:00',status:'draft',title:{raw:'Old'},content:{raw:''},
     excerpt:{raw:''},featured_media:initial,version:1,link:'/draft/'};
  const search=Object.assign(new EventTarget(),{value:''});
  const status={},list={setAttribute(){}},basket={};
  const iconSearch=Object.assign(new EventTarget(),{value:''});
  const iconLabel=Object.assign(new EventTarget(),{value:''});
  const iconStatus={},iconList={setAttribute(){}},iconQueries=[];
  const iconBox={querySelector:key=>({'[data-icon-search]':iconSearch,'[data-icon-label]':iconLabel,
    '[data-icon-status]':iconStatus,'[data-icon-list]':iconList}[key])};
  const box={querySelector:sel=>({'[data-picture-search]':search,'[data-picture-status]':status,
      '[data-picture-list]':list,'[data-picture-basket]':basket}[sel])};
  const fields=Object.fromEntries(Object.entries({title:'Fresh',content:'',excerpt:'',status:'draft',
     date:record.date,password:'',featured_media:String(initial)}).map(([key,value])=>[key,{value}]));
  const changes=[];
  Object.assign(fields.content,{focus(){this.focused=true;},setSelectionRange(){},dispatchEvent(e){changes.push(e.type);}});
  Object.assign(fields.featured_media,{options:[],add(entry){this.options.push(entry);},dispatchEvent(e){changes.push(e.type);}});
  const form=Object.assign(new EventTarget(),{dataset:{},elements:{namedItem:name=>fields[name]},
    querySelector:sel=>sel==='[data-image-picker]'?box:sel==='[data-icon-picker]'?iconBox:{},querySelectorAll:()=>[]});
  const panel={setAttribute(){},querySelector:sel=>sel==='#editor'?form:null},notice={};
  const document={body:{dataset:{root,page:'editor',role,nonce:'nonce',timezone:'UTC'}},
    querySelector:sel=>sel==='#panel'?panel:notice,createElement:()=>({})};
  const fakeWindow=new EventTarget();
  class FormData extends Map {
    constructor(){super(Object.entries(fields).map(([k,f])=>[k,f.value]));}
  }
  async function fetch(relative,request){
    const uri=new URL(relative,origin);
    assert.equal(uri.origin,origin);
    assert.ok(uri.pathname.startsWith(root+'/wp-json/wp/v2/'));
    const path=uri.pathname.slice((root+'/wp-json/wp/v2/').length);
    const params=uri.searchParams;
    const response=(data,pages=1)=>({ok:true,headers:{get:()=>String(pages)},json:async()=>data});
    assert.equal(request.headers['X-WP-Nonce'],'nonce');
    if(request.method==='POST'){
      writes.push({path,body:JSON.parse(request.body)});
      return response(record);
    }
    reads.push(path);
    if(path==='icons/core') {
      assert.equal(params.get('_fields'),'name,label');
      iconQueries.push(params.get('search'));
      return response(params.get('search')==='none'?[]:[
        {name:'core/at-symbol',label:'At & <symbol>',content:'untrusted content'},
        {name:'core-admin/wordpress',label:'private'},
        {name:'core/path/extra',label:'wrong path'},
        {name:'core/at-symbol',label:'duplicate'}
      ]);
    }
    if(path==='types/post')return response({rest_base:'posts',taxonomies:[]});
    if(path==='posts/18')return response(record);
    if(path==='media'){
      assert.equal(params.get('status'),'inherit');
      assert.equal(params.get('media_type'),'image');
      if(params.has('include')){
        assert.equal(params.get('include'),'6,99');
        return response(missing?[one]:[two,one]);
      }
      if(params.get('per_page')==='100')return response([one]);
      searches.push([params.get('page'),params.get('search')]);
      return response(params.get('page')==='2'?[two]:[one,...invalid],2);
    }
    if(path==='media/6')return response(one);
    if(path==='media/99')return response(privateNow?stale:two);
    return response([]);
  }
  source.runInNewContext({document,window:fakeWindow,fetch,FormData,File:class {},URLSearchParams,URL,Event,
    location:{origin,search:'?post=18'},history:{replaceState(){}},setInterval:()=>1,clearInterval(){}});
  await tick();
  assert.equal(typeof panel.onclick,'function',notice.textContent);
  const click=action=>panel.onclick({target:{closest:()=>({dataset:{action}})}});
  const act=async action=>{click(action);await tick();};
  const save=async()=>{form.dispatchEvent(new Event('submit',{cancelable:true}));await tick();};
  function enableVisual(){
    const mountButton={isConnected:true,setAttribute(){}};
    const query=panel.querySelector;
    panel.querySelector=selector=>selector.includes('visual')?mountButton:
      selector.includes('textarea')?{closest:()=>({})}:selector==='.wpr-editor'?{}:query(selector);
    document.head={append(_,script){script.onload();}};
    fakeWindow.wprMount=()=>Object.assign(()=>{},{insertImages(items){visualInserts.push(items);return true;}});
  }
  return {panel,form,fields,search,searches,reads,status,notice,basket,list,changes,visualInserts,writes,click,act,save,enableVisual,
    iconSearch,iconLabel,iconStatus,iconList,iconQueries};
}

test('The contributor icon catalog uses site-local thumbnails and appends one parser-safe source block',async()=>{
  const m=await mount({role:'contributor'});
  assert.match(m.panel.innerHTML,/Choose an icon/);
  assert.doesNotMatch(m.panel.innerHTML,/Find library images/);
  m.iconSearch.value='Email & links';
  const key=Object.assign(new Event('keydown',{cancelable:true}),{key:'Enter'});
  m.iconSearch.dispatchEvent(key); await tick();
  assert.ok(key.defaultPrevented);
  assert.deepEqual(m.iconQueries,['Email & links']);
  assert.match(m.iconList.innerHTML,/src="\/sites\/letters\/assets\/core-icons\/at-symbol\.svg"/);
  assert.match(m.iconList.innerHTML,/At &amp; &lt;symbol&gt;/);
  assert.doesNotMatch(m.iconList.innerHTML,/untrusted content|private|wrong path|duplicate/);
  assert.equal(m.iconStatus.textContent,'Icons found: 1');
  await m.act('icons-append:core-admin/wordpress');
  assert.equal(m.fields.content.value,'');
  const label='Email → "A & B" <mail> -- map \\ icon';
  m.iconLabel.value=label;
  const input=Object.assign(new Event('keydown',{cancelable:true}),{key:'Enter'});
  m.iconLabel.dispatchEvent(input); await tick();
  assert.ok(input.defaultPrevented);
  m.fields.content.value='First paragraph.';
  await m.act('icons-append:core/at-symbol');
  const raw=m.fields.content.value;
  assert.ok(raw.startsWith('First paragraph.\n\n<!-- wp:icon '));
  const serialized=raw.split('<!-- wp:icon ')[1].split(' /-->')[0];
  assert.doesNotMatch(serialized,/--|[<>&]/);
  assert.deepEqual(JSON.parse(serialized),{icon:'core/at-symbol',ariaLabel:label});
  const parsed=parseImage(raw.slice(raw.indexOf('<!-- wp:icon ')),'core/icon');
  assert.equal(parsed.attrs.icon,'core/at-symbol');
  assert.equal(parsed.attrs.ariaLabel,label);
  assert.deepEqual(m.changes,['input']);
  assert.equal(m.iconLabel.value,'');
  assert.equal(m.writes.length,0);
  await m.save();
  assert.equal(m.writes[0].body.content,raw);
  assert.doesNotMatch(JSON.stringify(m.writes),/Email & links/);
});

test('Icon picker ignores composing input and clears old choices without overwriting a newer query',async()=>{
  const m=await mount();
  m.iconSearch.dispatchEvent(Object.assign(new Event('keydown',{cancelable:true}),{key:'Enter',isComposing:true}));
  await tick();
  assert.equal(m.iconQueries.length,0);
  m.click('icons-search');
  m.iconSearch.value='changed';
  m.iconSearch.dispatchEvent(new Event('input'));
  await tick();
  assert.equal(m.iconList.innerHTML,'');
  await m.act('icons-append:core/at-symbol');
  assert.equal(m.fields.content.value,'');
  m.iconSearch.value='none';
  await m.act('icons-search');
  assert.equal(m.iconStatus.textContent,'No matching icons.');
  m.iconSearch.value='';
  await m.act('icons-search');
  await m.act('icons-append:core/at-symbol');
  assert.equal(m.fields.content.value,'<!-- wp:icon {"icon":"core/at-symbol"} /-->');
  assert.equal(m.writes.length,0);
});

test('A title edit retains an off-page featured image; explicit removal stays possible',async()=>{
  const m=await mount();
  assert.match(m.panel.innerHTML,/value="502" selected>#502 \(keep current image\)/);
  await m.save();
  assert.equal(m.writes[0].body.featured_media,undefined);
  const clear=await mount();
  clear.fields.featured_media.value='0';
  await clear.save();
  assert.equal(clear.writes[0].body.featured_media,'0');
  const limited=await mount({role:'contributor'});
  assert.doesNotMatch(limited.panel.innerHTML,/data-image-picker/);
  await limited.act('pictures-search');
  assert.ok(!limited.reads.includes('media'));
});

test('Search uses the site prefix, preserves the query across pages, and never submits the post',async()=>{
  const m=await mount();
  m.search.value='空 & snow';
  const event=Object.assign(new Event('keydown',{cancelable:true}),{key:'Enter'});
  m.search.dispatchEvent(event);await tick();
  assert.ok(event.defaultPrevented);
  assert.match(m.list.innerHTML,/Sky &amp; &lt;fog&gt;/);
  assert.match(m.list.innerHTML,/small-6\.png/);
  assert.doesNotMatch(m.list.innerHTML,/example\.test|pictures-append:99|pictures-append:(?:7|8|9|10|11)"/);
  m.search.value='not submitted';
  await m.act('pictures-next');
  assert.deepEqual(m.searches,[['1','空 & snow'],['2','空 & snow']]);
  assert.match(m.list.innerHTML,/Previous images/);
  await m.act('pictures-feature:99');
  assert.equal(m.fields.featured_media.value,'99');
  assert.equal(m.fields.featured_media.options[0].textContent,'Clouds');
  assert.deepEqual(m.changes,['change']);
  assert.equal(m.writes.length,0);
  await m.save();
  assert.equal(m.writes[0].body.featured_media,'99');
  assert.ok(!JSON.stringify(m.writes).includes('snow'));
});

test('Source appends an escaped full-size image, rechecks visibility and ignores stale selections',async()=>{
  const m=await mount({privateNow:true});
  await m.act('pictures-search');
  m.click('pictures-append:6');m.click('pictures-append:6');await tick();
  const body=m.fields.content.value;
  const block=parseImage(body);
  assert.equal(block.attrs.id,6);
  assert.equal(block.attrs.linkDestination,'none');
  assert.equal(block.attrs.sizeSlug,'full');
  assert.ok(block.innerHTML.includes(one.source_url));
  assert.match(block.innerHTML,/alt="Title &quot;&lt;&amp;&gt;6"/);
  assert.match(block.innerHTML,/class="wp-image-6"/);
  assert.deepEqual(m.changes,['input']);
  await m.act('pictures-next');
  await m.act('pictures-append:6');
  await m.act('pictures-feature:99');
  assert.match(m.status.textContent,/no longer public/);
  assert.equal(m.fields.featured_media.value,'502');
  assert.equal(m.fields.content.value,body);
  assert.equal(m.writes.length,0);
});

async function queued(options={}){
  const m=await mount(options);
  await m.act('pictures-search');
  await m.act('pictures-queue:6');
  await m.act('pictures-queue:6');
  assert.match(m.status.textContent,/Already/);
  await m.act('pictures-next');
  await m.act('pictures-queue:99');
  assert.match(m.basket.innerHTML,/Insert gallery/);
  return m;
}
test('Gallery keeps selection order across pages; stale or missing media never cause partial insertion',async()=>{
  const m=await queued();
  await m.act('pictures-gallery');
  const gallery=parseImage(m.fields.content.value,'core/gallery');
  assert.equal(gallery.attrs.linkTo,'none');
  assert.deepEqual(Array.from(gallery.innerBlocks,b=>b.attrs.id),[6,99]);
  assert.equal(m.basket.innerHTML,'');
  assert.deepEqual(m.changes,['input']);
  const blocked=await queued({missing:true});
  await blocked.act('pictures-gallery');
  assert.equal(blocked.fields.content.value,'');
  assert.match(blocked.status.textContent,/no longer public/);
  await blocked.act('pictures-remove:99');
  assert.doesNotMatch(blocked.basket.innerHTML,/Insert gallery/);
});

test('Visual selection uses the mounted editor rather than modifying its source buffer',async()=>{
  const m=await queued();
  m.enableVisual();
  await m.act('visual');
  await m.act('pictures-gallery');
  assert.equal(m.visualInserts.length,1,m.notice.textContent);
  assert.deepEqual(Array.from(m.visualInserts[0],x=>x.url),[one.source_url,two.source_url]);
  assert.equal(m.fields.content.value,'');
  assert.equal(m.writes.length,0);
});

test('Mounted provider dispatches a nested gallery and disconnects the command on unmount',()=>{
  const inserted=[];
  let detach;
  const createElement=(type,props,...children)=>({type,props,children});
  const wp={
    apiFetch:{use(){},createRootURLMiddleware(){},createNonceMiddleware(){},setFetchHandler(){}},
    blocks:{createBlock:(name,attrs,inner)=>({name,attrs,inner})},
    blockLibrary:{registerCoreBlocks(){}},components:{Popover:{Slot:{}}},
    blockEditor:{store:{}},data:{useDispatch:()=>({insertBlocks:(blocks,index)=>inserted.push({blocks,index})}),
      useSelect:()=>({getBlockCount:()=>7})},
    element:{Component:class{},createElement,useState:item=>[item,()=>{}],
      useLayoutEffect:effect=>{detach=effect();},
      createRoot:()=>({render(boundary){
        const editor=boundary.children[0];
        const provider=editor.type(editor.props).children[0];
        const commands=provider.children[0];
        commands.type(commands.props);
      },unmount(){detach();}})}
  };
  const window={wp},document={body:{dataset:{root,nonce:'example'}}};
  visual.runInNewContext({window,wp,document,location:{origin},URL});
  const close=window.wprMount({}, {value:''},()=>{});
  assert.ok(close.insertImages([one,two]));
  assert.equal(inserted[0].index,7);
  const block=inserted[0].blocks[0];
  assert.equal(block.name,'core/gallery');
  assert.deepEqual(Array.from(block.inner,b=>b.attrs.id),[6,99]);
  assert.ok(close.insertImages([one]));
  assert.equal(inserted[1].blocks[0].name,'core/image');
  close();
  assert.equal(close.insertImages,undefined);
});
