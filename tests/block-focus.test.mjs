import test from 'node:test';
import { strict as assert } from 'node:assert';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import { blocks, outlineCases } from './outline-cases.mjs';
import { parseDocument } from './pinned-parser.mjs';

const read = file => readFileSync(new URL(file,import.meta.url),'utf8').replaceAll('\r\n','\n');
const source = read('./fixtures/editor-mixed.html');
const code = read('../assets/block-focus.js');
const window = { wp:{blocks,blockSerializationDefaultParser:{parse:parseDocument}} };
runInNewContext(code,{window,Event,TextEncoder},{timeout:1500,contextCodeGeneration:{strings:false,wasm:false}});
function input(value=source) {
  return {
    value, events:[],
    focus() {this.focused=true;},
    setSelectionRange(start,end) {this.selection=this.value.slice(start,end);},
    dispatchEvent(event) {this.events.push({kind:event.type,bubbles:event.bubbles});}
  };
}
test('read-only review distinguishes active, unknown, parent-dependent and saved source',()=>{
  const catalog=outlineCases().map(({name})=>({name,is_dynamic:name==='core/archives'}));
  const value=[
    '<!-- wp:paragraph --><p>First</p><!-- /wp:paragraph -->',
    '<!-- wp:example/unknown {"name":"literal"} --><p>Backup</p><!-- /wp:example/unknown -->',
    '<!-- wp:example/list /-->',
    '<!-- wp:archives /-->',
    '<!-- wp:missing /-->',
    '<!-- wp:tab-panel /-->',
    '<!-- wp:tabs --><!-- wp:tab-panels --><!-- wp:tab-panel /--><!-- /wp:tab-panels --><!-- /wp:tabs -->',
    '<!-- wp:not-in-this-release /-->'
  ].join('\n');
  const area=input(value), list=window.wprOutline(area);
  const states=Array.from(list.review(catalog,[{name:'example/list'}]));
  assert.deepEqual(states,['saved','unknown','extension','native','unsupported','orphan','saved','context','context','unknown']);
  for(const partial of [null,{},[],catalog.slice(1),[...catalog.slice(1),catalog[1]]]){
    const result=list.review(partial);
    assert.equal(result[0],'unavailable');
    assert.equal(result[1],'unknown');
    assert.equal(result[2],'unknown');
  }
  assert.deepEqual(area.events,[]);
  assert.equal(area.value,value);
  area.value+=' changed';
  assert.throws(()=>list.review(catalog),/source changed/);
});

test('all 115 pinned syntax probes and an unknown namespace can be located without changing the source',()=>{
  const area=input(), list=window.wprOutline(area);
  assert.equal(list.labels.length,119);
  assert.match(list.labels[2],/› example\/inert$/);
  const probes=new Set();
  for(let i=0;i<list.labels.length;i++){
    list.select(i);
    const parsed=parseDocument(area.selection);
    assert.equal(parsed.length,1);
    assert.ok(list.labels[i].endsWith(parsed[0].blockName));
    if(i>=4)probes.add(parsed[0].blockName);
  }
  assert.equal(probes.size,115);
  assert.equal(area.value,source);
  assert.equal(area.events.length,0);
  assert.equal(area.focused,true);
});

test('a focused edit preserves neighboring data exactly and does not resubmit stale source',()=>{
  const area=input(), list=window.wprOutline(area), selection=list.focus(1);
  assert.equal(selection.nested,true);
  assert.equal(selection.name,'core/paragraph');
  const raw=selection.read();
  assert.equal(raw,'<!-- wp:paragraph -->\n<p>Before edit 📘</p>\n<!-- /wp:paragraph -->');
  selection.commit(raw);
  assert.equal(area.events.length,0);
  selection.commit(raw.replace('Before edit 📘','After edit 📚'));
  assert.equal(area.value,source.replace('Before edit 📘','After edit 📚'));
  assert.deepEqual(area.events,[{kind:'input',bubbles:true}]);
  assert.throws(()=>list.select(1),/source changed/);
  assert.throws(()=>list.focus(1),/source changed/);
  selection.commit(raw.replace('Before edit 📘','三度目'));
  assert.equal(area.value,source.replace('Before edit 📘','三度目'));
  area.value+='External change';
  assert.throws(()=>selection.commit(raw),/source changed/);
  assert.throws(()=>selection.read(),/source changed/);
  assert.ok(area.value.endsWith('External change'));
  assert.equal(area.events.length,2);
});

test('malformed, over-budget and structural replacements stay in source mode',()=>{
  const area=input(), focus=window.wprOutline(area).focus(1);
  for(const markup of ['', '<!-- wp:quote /-->','<!-- wp:paragraph /--><!-- wp:paragraph /-->',
    '<!-- wp:paragraph -->','<p>outside</p><!-- wp:paragraph /-->','<!-- wp:paragraph /-->trailing']){
    assert.throws(()=>focus.commit(markup));
  }
  assert.equal(area.events.length,0);
  assert.equal(area.value,source);
  for(const bad of ['plain text','<!-- wp:group -->','<!-- /wp:group -->',
    '<!-- wp:group --><!-- /wp:paragraph -->','<!-- wp:paragraph {broken} /-->',
    '<!-- wp:paragraph /-->'.repeat(4097),
    '<!-- wp:group -->'.repeat(65)+'<!-- /wp:group -->'.repeat(65)]){
    assert.throws(()=>window.wprOutline(input(bad)));
  }
});

test('a top-level island can split without consuming surrounding classic HTML or comments',()=>{
  const outside='<!-- kept -->\n<div>Simple text</div>\n';
  const initial='<!-- wp:paragraph --><p>first</p><!-- /wp:paragraph -->';
  const area=input(outside+initial+outside);
  const focus=window.wprOutline(area).focus(0);
  assert.equal(focus.nested,false);
  focus.commit(initial+'\n\n'+initial.replace('first','second'));
  assert.equal(area.value,outside+initial+'\n\n'+initial.replace('first','second')+outside);
});

test('the optional Gutenberg adapter commits a single valid selection, never a whole parsed fallback',()=>{
  let tree, snapshot;
  const source=read('../assets/editor.js');
  const apiFetch={
    use(){},createRootURLMiddleware(){},createNonceMiddleware(){},setFetchHandler() {}
  };
  const element={
    Component:class{},
    createRoot:()=>({unmount(){},render(node){tree=node;}}),
    createElement:(type,props,...children)=>({type,props,children}),
    useState:initial=>[snapshot??initial,()=>{}],
    useLayoutEffect:fn=>fn()
  };
  const blocks={
    parse:raw=>Array.from(parseDocument(raw),node=>({name:node.blockName,isValid:true,innerBlocks:[]})),
    serialize:list=>list.map(b=>b.raw).join('\n\n')
  };
  const host={wp:{element,blocks,blockEditor:{},blockLibrary:{registerCoreBlocks(){}},
    components:{Popover:{}},apiFetch}};
  runInNewContext(source,{window:host,document:{body:{dataset:{root:''}}},location:{origin:'http://127.0.0.1:8787'},URL,Event},
    {timeout:1500,contextCodeGeneration:{strings:false,wasm:false}});
  const area=input();
  const list=window.wprOutline(area);
  const focus=list.focus(1);
  assert.throws(()=>host.wprMount({},area,()=>{},[],list.focus(2)),/Unsupported/);
  assert.equal(area.events.length,0);
  host.wprMount({},area,()=>{},[],focus);
  const editor=tree.children[0];
  editor.type(editor.props);
  assert.equal(area.events.length,0);
  const raw=focus.read().replace('Before edit 📘','After edit 📚');
  snapshot=[{...editor.props.initial[0],raw}];
  editor.type(editor.props);
  assert.equal(area.value,read('./fixtures/editor-mixed.html').replace('Before edit 📘','After edit 📚'));
  snapshot=[{...snapshot[0],isValid:false}];
  assert.throws(()=>editor.type(editor.props),/unsupported/);
  assert.equal(area.events.length,1);
});

const article = '<!-- wp:paragraph --><p>Forest 🌳</p><!-- /wp:paragraph -->';
const title = '<!-- wp:heading --><h2>Trail</h2><!-- /wp:heading -->';
const group = (body,attrs={})=>'<!-- wp:group '+JSON.stringify(attrs)+' -->\n<div>'+body+'</div>\n<!-- /wp:group -->';
test('moving a complete subtree uses adjacent sibling offsets, not flat row numbers',()=>{
  const subtree=group(title+'\n'+article);
  const outside='<!-- keep -->\n';
  const gap='\n\t  \n';
  const source=outside+article+gap+subtree+outside;
  const area=input(source);
  const first=window.wprOutline(area);
  assert.equal(first.canMove(0,-1),false);
  assert.equal(first.canMove(0,1),true);
  assert.equal(first.canMove(1,1),false);
  assert.equal(first.canMove(2,-1),false);
  assert.equal(first.canMove(2,1),true);
  const moved=first.move(0,1);
  assert.equal(moved,3);
  assert.equal(area.value,outside+subtree+gap+article+outside);
  assert.throws(()=>first.move(0,1),/source changed/);
  assert.throws(()=>first.canMove(0,1),/source changed/);
  const second=window.wprOutline(area);
  second.select(moved);
  assert.equal(area.selection,article);
  assert.equal(second.move(moved,-1),0);
  assert.equal(area.value,source);
  assert.equal(window.wprOutline(area).move(2,1),3);
  assert.equal(area.value,source.replace(subtree,group(article+'\n'+title)));
  assert.deepEqual(area.events,Array(3).fill({kind:'input',bubbles:true}));
});

test('locked, contextual, opaque and noncontiguous boundaries refuse moves without events',()=>{
  for(const locked of [true,1,'false',null]){
    const blocked=article.replace('paragraph -->','paragraph '+JSON.stringify({lock:{move:locked}})+' -->');
    for(const doc of [blocked+title,title+blocked]){
      const area=input(doc), list=window.wprOutline(area);
      assert.equal(list.canMove(0,1),false);
      assert.equal(list.canMove(1,-1),false);
      assert.throws(()=>list.move(0,1),/cannot be moved/);
      assert.equal(area.value,doc);
      assert.equal(area.events.length,0);
    }
  }
  for(const [doc,index] of [
    [group(title+article,{templateLock:'all'}),1],
    [group(group(title+article),{templateLock:'contentOnly'}),2],
    [group(title+article,{templateLock:true}),1],
    ['<!-- wp:post-template -->'+title+article+'<!-- /wp:post-template -->',1],
    ['<!-- wp:columns -->'+title+article+'<!-- /wp:columns -->',1],
    [article+'<!-- wp:example/unknown /-->'+title,0],
    [article+'<!-- wp:nextpage /-->'+title,0],
    [article+'<!-- keep between -->'+title,0],[article+'<hr/>'+title,0],
    [article+'more'+title,0],[article+title,1]
  ]){
    const area=input(doc), list=window.wprOutline(area);
    assert.equal(list.canMove(index,1),false);
    assert.equal(list.canMove(index,0),false);
    assert.equal(list.canMove(index,-2),false);
    assert.throws(()=>list.move(index,1),/cannot be moved/);
    assert.equal(area.value,doc);
    assert.equal(area.events.length,0);
  }
  const lock=article.replace('paragraph -->','paragraph {"lock":{"move":false,"remove":true}} -->');
  const area=input(group(title+lock,{templateLock:'insert'}));
  assert.equal(window.wprOutline(area).move(1,1),2);
  assert.equal(area.value,group(lock+title,{templateLock:'insert'}));
});

test('fixed-layout siblings swap within the same parent only',()=>{
  for(const [outer,inner] of [['list','list-item'],['buttons','button'],['columns','column'],['gallery','image']]){
    const a=`<!-- wp:${inner} {"metadata":{"name":"A"}} /-->`;
    const b=`<!-- wp:${inner} {"metadata":{"name":"B"}} /-->`;
    const boxed=(x,y)=>`<!-- wp:${outer} -->\n${x}\n${y}\n<!-- /wp:${outer} -->`;
    const area=input(boxed(a,b)+boxed(a,b));
    const list=window.wprOutline(area);
    assert.equal(list.canMove(2,1),false);
    assert.equal(list.canMove(4,-1),false);
    assert.equal(list.move(5,-1),4);
    assert.equal(area.value,boxed(a,b)+boxed(b,a));
  }
});

test('each registered block has a distinct saved-source edit; seven flags require the source path',()=>{
  const cases=outlineCases();
  assert.equal(cases.length,115);
  assert.equal(cases.filter(b=>b.mode==='name').length,108);
  assert.equal(cases.filter(b=>b.mode==='source').length,7);
});

test('renaming edits one property, never rounds unknown numbers and escapes block delimiters',()=>{
  const old=String.raw`<!-- wp:group {"metadata" : {"name":"Old", "note":"quoted \\" }, "custom" : [9007199254740993123456789, {"x":"},:"}]} --><div><!-- wp:paragraph --><p>原文</p><!-- /wp:paragraph --></div><!-- /wp:group -->`;
  const next=String.raw`</script>-->\ " & 本`;
  const area=input(old);
  const menu=window.wprOutline(area);
  assert.equal(menu.canRename(0),true);
  assert.equal(menu.rename(0,'Old'),false);
  assert.equal(menu.rename(0,next),true);
  assert.equal(menu.labels[0],'1. Old · core/group');
  assert.throws(()=>menu.rename(0,'old copy'),/source changed/);
  const encoded=String.raw`"\u003c/script\u003e\u002d\u002d\u003e\u005c \u0022 \u0026 本"`;
  assert.equal(area.value,old.replace('"Old"',encoded));
  const current=window.wprOutline(area);
  assert.equal(current.label(0),next);
  assert.equal(current.rename(0,''),true);
  assert.equal(area.value,old.replace('"name":"Old",',''));
  assert.equal(area.events.length,2);
});

test('bindings, unavailable registrations, content-only contexts and ambiguous keys do not rename',()=>{
  const normal='<!-- wp:paragraph --><p>x</p><!-- /wp:paragraph -->';
  for(const [value,index] of [
    ['<!-- wp:paragraph {"metadata":{"name":"a","name":"b"}} /-->',0],
    ['<!-- wp:paragraph {"metadata":{"name":7}} /-->',0],
    ['<!-- wp:paragraph {"metadata":[],"metadata":{}} /-->',0],
    ['<!-- wp:paragraph {"metadata":{"bindings":{"__default":{"source":"core/pattern-overrides"}}}} /-->',0],
    ['<!-- wp:group {"templateLock":"contentOnly"} -->'+normal+'<!-- /wp:group -->',1],
    ['<!-- wp:other/wrap -->'+normal+'<!-- /wp:other/wrap -->',1],
    ['<!-- wp:other/thing /-->',0],['<!-- wp:unregistered /-->',0]
  ]){
    const area=input(value);
    const list=window.wprOutline(area);
    assert.equal(list.canRename(index),false,value);
    assert.throws(()=>list.rename(index,'test'),/cannot be renamed/);
    assert.equal(area.value,value);
    assert.deepEqual(area.events,[]);
  }
  const area=input(normal);
  const list=window.wprOutline(area);
  for(const value of ['two\nlines','x'.repeat(129),'\ud800',3]){
    assert.throws(()=>list.rename(0,value),/short name/);
    assert.equal(area.value,normal);
  }
  list.rename(0,' Label 📘 ');
  assert.equal(window.wprOutline(area).label(0),'Label 📘');
  window.wprOutline(area).rename(0,'  ');
  assert.equal(area.value,normal);
  for(const row of [
    '<!-- wp:separator /-->',
    '<!-- wp:separator {"align":"full"} /-->',
    '<!-- wp:paragraph {"metadata":{"note":"preserve , } : "},"key":false} /-->'
  ]){
    const tmp=input(row);
    window.wprOutline(tmp).rename(0,'X');
    window.wprOutline(tmp).rename(0,'');
    assert.equal(tmp.value,row);
  }
});

test('saved-shape cases cover the entire distribution and preserve every unedited parser subtree',()=>{
  const samples=JSON.parse(read('./fixtures/editor-cases-72.json'));
  const names=new Set();
  const walk=nodes=>nodes.flatMap(node=>{
    if(!node.blockName)return [];
    names.add(node.blockName);
    return [node.blockName,...walk(node.innerBlocks)];
  });
  for(const [key,doc] of Object.entries(samples)){
    const parsed=parseDocument(doc);
    const blocks=walk(parsed);
    const area=input(doc), list=window.wprOutline(area);
    assert.equal(list.labels.length,blocks.length,key);
    for(const [i,name] of blocks.entries()){
      list.select(i);
      const slice=parseDocument(area.selection);
      assert.equal(slice.length,1,key);
      assert.equal(slice[0].blockName,name,key);
    }
    const focus=list.focus(0);
    focus.commit(focus.read().replace('Edit this paragraph.','編集中 🏔'));
    assert.equal(area.value,doc.replace('Edit this paragraph.','編集中 🏔'),key);
    assert.deepEqual(parseDocument(area.value).slice(1),parsed.slice(1),key);
  }
  const expected=new Set([...source.matchAll(/<!-- wp:([a-z-]+) \{"metadata":\{"name":"Probe /g)].map(m=>'core/'+m[1]));
  assert.equal(expected.size,115);
  assert.equal(names.delete('example/trail-badge'),true);
  assert.deepEqual(names,expected);
});

test('copy and remove preserve complete subtrees, raw spacing and unrelated source exactly',()=>{
  const a='<!-- wp:paragraph {"custom":9007199254741003} --><p>First 📖</p><!-- /wp:paragraph -->';
  const b='<!-- wp:heading --><h2>Section</h2><!-- /wp:heading -->';
  const group='<!-- wp:group --><div>'+a+'\n\n'+b+'</div><!-- /wp:group -->';
  const prefix='Legacy <!-- wp:example/opaque {"version":3} /-->\n';
  const suffix='\n<!-- retained -->';
  const area=input(prefix+group+suffix);
  let outline=window.wprOutline(area);
  assert.equal(outline.canDuplicate(1),true);
  assert.equal(outline.duplicate(1),4);
  assert.equal(area.value,prefix+group+group+suffix);
  assert.equal(area.events.length,1);
  assert.throws(()=>outline.remove(1),/changed/);
  outline=window.wprOutline(area);
  assert.equal(outline.remove(4),1);
  assert.equal(area.value,prefix+group+suffix);
  outline=window.wprOutline(area);
  assert.equal(outline.duplicate(2),3);
  assert.equal(area.value,prefix+group.replace(a,a+a)+suffix);
  assert.equal(window.wprOutline(area).remove(3),3);
  assert.equal(area.value,prefix+group+suffix);
  assert.equal(window.wprOutline(area).remove(3),2);
  assert.equal(area.value,prefix+group.replace(b,'')+suffix);
  assert.equal(window.wprOutline(area).canRemove(2),false);
  assert.equal(area.events.length,5);
  assert.ok(area.events.every(event=>event.bubbles&&event.kind==='input'));
});
test('structural operations reject locks, bound or unique fields, document references and size limits',()=>{
  const tail='<!-- wp:paragraph --><p>Unchanged</p><!-- /wp:paragraph -->';
  for(const raw of ['{"lock":{"remove":true}}','{"lock":{"move":true}}','{"lock":{"remove":true,"remove":false}}',
    '{"metadata":{"name":"Label"}}','{"metadata":{"bindings":{}}}','{"anchor":"intro"}','{"clientId":"local"}']){
    const area=input('<!-- wp:paragraph '+raw+' --><p>Item</p><!-- /wp:paragraph -->'+tail);
    const outline=window.wprOutline(area);
    assert.equal(outline.canDuplicate(0),false,raw);assert.equal(outline.canRemove(0),false,raw);
    assert.throws(()=>outline.duplicate(0),/protected/);assert.throws(()=>outline.remove(0),/protected/);
    assert.deepEqual(area.events,[]);
  }
  for(const prefix of ['<!-- wp:group {"templateLock":"insert"} -->','<!-- wp:group {"templateLock":"all"} -->',
    '<!-- wp:group {"templateLock":"contentOnly"} -->','<!-- wp:query -->']){
    const area=input(prefix+tail+tail+(prefix.includes('query')?'<!-- /wp:query -->':'<!-- /wp:group -->'));
    assert.equal(window.wprOutline(area).canDuplicate(1),false);
    assert.equal(window.wprOutline(area).canRemove(1),false);
  }
  for(const child of ['<!-- wp:example/entry /-->','<!-- wp:block {"ref":3} /-->',
    '<!-- wp:paragraph --><p id="one">One</p><!-- /wp:paragraph -->']){
    const area=input('<!-- wp:group -->'+child+'<!-- /wp:group -->'+tail);
    assert.equal(window.wprOutline(area).canDuplicate(0),false);
    assert.equal(window.wprOutline(area).canRemove(0),false);
  }
  const large=input('<!-- wp:paragraph --><p>'+'あ'.repeat(770000)+'</p><!-- /wp:paragraph -->');
  assert.equal(window.wprOutline(large).canDuplicate(0),false);
  assert.equal(window.wprOutline(input(tail)).canRemove(0),false);
});
test('list items duplicate next to the original, never outside their owning list',()=>{
  const item='<!-- wp:list-item --><li>Only</li><!-- /wp:list-item -->';
  const source='<!-- wp:list --><ul>'+item+'</ul><!-- /wp:list -->';
  const area=input(source);
  const list=window.wprOutline(area);
  assert.equal(list.canRemove(1),false);
  assert.equal(list.duplicate(1),2);
  const tree=parseDocument(area.value);
  assert.equal(tree.length,1);assert.equal(tree[0].innerBlocks.length,2);
  assert.deepEqual(tree[0].innerBlocks[0],tree[0].innerBlocks[1]);
  assert.equal(window.wprOutline(area).remove(2),1);
  assert.equal(area.value,source);
});

test('insert a plain sibling at either boundary without serializing its neighbors or pasted markup',()=>{
  const unknown='<!-- wp:example/custom {"n":9876543210998765} /-->';
  const area=input(unknown+group(article+title)+unknown);
  const helper=window.wprOutline(area);
  assert.deepEqual([...helper.textTypes(0)],[]);
  assert.ok(helper.canInsert(2));
  const value='🍵 新着 <em>note</em> & &amp; <!-- wp:separator /-->';
  const content='🍵 新着 &lt;em&gt;note&lt;/em&gt; &amp; &amp;amp; &lt;!-- wp:separator /--&gt;';
  const added='<!-- wp:heading {"level":3} -->\n<h3 class="wp-block-heading">'+content+'</h3>\n<!-- /wp:heading -->';
  assert.equal(helper.insertText(2,'before','h3',value),2);
  assert.equal(area.value,unknown+group(added+article+title)+unknown);
  assert.equal(area.events.length,1);
  assert.throws(()=>helper.insertText(2,'before','h3','stale'),/changed/);
  const root=window.wprOutline(area);
  assert.equal(root.insertText(1,'after','paragraph','Just text'),5);
  const p='<!-- wp:paragraph -->\n<p>Just text</p>\n<!-- /wp:paragraph -->';
  assert.equal(area.value,unknown+group(added+article+title)+p+unknown);
  assert.equal(area.events.length,2);
  assert.equal(parseDocument(area.value).filter(item=>item.blockName).length,4);
});

test('list items stay in the list; locks, opaque selections, unsupported parents and bad text reject insertion',()=>{
  const item='<!-- wp:list-item --><li>Entry</li><!-- /wp:list-item -->';
  const list=body=>'<!-- wp:list --><ol>'+body+'</ol><!-- /wp:list -->';
  const area=input(list(item));
  const helper=window.wprOutline(area);
  assert.deepEqual([...helper.textTypes(1)],['list-item']);
  assert.throws(()=>helper.insertText(1,'before','paragraph','X'),/unavailable/);
  assert.equal(helper.insertText(1,'after','list-item','葉'),2);
  assert.equal(area.value,list(item+'<!-- wp:list-item -->\n<li>葉</li>\n<!-- /wp:list-item -->'));
  for(const [raw,at] of [
    [group(article,{templateLock:'insert'}),1],
    [group(article,{metadata:{bindings:{title:{source:'unknown'}}}}),1],
    ['<!-- wp:buttons --><div><!-- wp:button --><a>Click</a><!-- /wp:button --></div><!-- /wp:buttons -->',1],
    [article.replace('paragraph -->','paragraph {"lock":{"move":true}} -->'),0],
    ['<!-- wp:example/future /-->',0]
  ]){
    const area=input(raw),outline=window.wprOutline(area);
    assert.equal(outline.canInsert(at),false);
    assert.throws(()=>outline.insertText(at,'after','paragraph','X'));
    assert.equal(area.value,raw);assert.equal(area.events.length,0);
  }
  const base=input(article),plain=window.wprOutline(base);
  for(const value of ['',null,'\n','x\nb','a\tb','a'.repeat(2049),'\ud800']){
    assert.throws(()=>plain.insertText(0,'before','paragraph',value));
  }
  for(const kind of ['h0','h7','p','h2 onclick','image','list-item']){
    assert.throws(()=>plain.insertText(0,'before',kind,'OK'));
  }
  assert.throws(()=>plain.insertText(0,'transform','h2','bad'));
  assert.equal(base.value,article);assert.equal(base.events.length,0);
  const huge=input('あ'.repeat(1400000)+article);
  assert.throws(()=>window.wprOutline(huge).insertText(0,'before','paragraph','X'));
  assert.equal(huge.events.length,0);
  const max=input(article.repeat(4096));
  const outline=window.wprOutline(max);
  assert.equal(outline.canInsert(0),false);
  assert.throws(()=>outline.insertText(0,'after','paragraph','X'));
  assert.equal(max.events.length,0);
});

test('simple paragraph and heading transforms preserve entities and source boundaries in both directions',()=>{
  const p='<!-- wp:paragraph -->\n<p>Forest &amp; 山 &#127795;</p>\n<!-- /wp:paragraph -->';
  const area=input('Raw.'+group(p+title)+' trailing');
  const first=window.wprOutline(area);
  assert.equal(first.canTransform(1,'paragraph'),false);
  assert.equal(first.canTransform(1,'h2'),true);
  assert.equal(first.transform(1,'h2'),1);
  assert.equal(area.value,'Raw.'+group('<!-- wp:heading -->\n<h2 class="wp-block-heading">Forest &amp; 山 &#127795;</h2>\n<!-- /wp:heading -->'+title)+' trailing');
  assert.throws(()=>first.transform(1,'h5'),/changed/);
  for(const tag of ['h1','h3','h4','h5','h6']){
    assert.equal(window.wprOutline(area).transform(1,tag),1);
    assert.ok(area.value.includes('{"level":'+tag[1]+'} -->\n<'+tag+' class="wp-block-heading">'));
  }
  window.wprOutline(area).transform(1,'paragraph');
  assert.equal(area.value,'Raw.'+group(p+title)+' trailing');
  assert.equal(area.events.length,7);
});

test('transforms decline formatted, ambiguous or identified text rather than strip properties',()=>{
  const examples=[
    article.replace('Forest','<b>Forest</b>'),article.replace('<p>','<p id="story">'),
    article.replace('paragraph -->','paragraph {"dropCap":true} -->'),
    article.replace('paragraph -->','paragraph {"metadata":{"name":"Opener"}} -->'),
    title.replace('heading -->','heading {"level":3} -->'),
    title.replace('heading -->','heading {"level":3,"level":2} -->'),
    title.replace('Trail','<a href="/trail/">Trail</a>'),
    '<!-- wp:heading /-->',group(article)
  ];
  for(const raw of examples){
    const area=input(raw),outline=window.wprOutline(area);
    assert.equal(outline.canTransform(0,'h4'),false,raw);
    assert.throws(()=>outline.transform(0,'h4'));
    assert.equal(area.value,raw);assert.equal(area.events.length,0);
  }
});

test('line edits preserve opaque neighbors, named leaves, wrapper spellings and one layer of entities',()=>{
  const marker='<!-- wp:vendor/legacy {"id":9007199254740995} /-->';
  const chars='Rice &amp; tea &#127861; &lt;sim&gt; &quot;A&quot; &#x2713; &amp;lt; &apos;x&apos;';
  const original='Rice & tea 🍵 <sim> "A" ✓ &lt; \'x\'';
  const next='外は雨 🌱 <em>escaped</em> &amp; <!-- wp:separator /-->';
  const encoded='外は雨 🌱 &lt;em&gt;escaped&lt;/em&gt; &amp;amp; &lt;!-- wp:separator /--&gt;';
  for(const [markup,index] of [
    [group('<!-- wp:paragraph {"metadata":{"name":"保存名"}} -->\n<p>'+chars+'</p>\n<!-- /wp:paragraph -->'),2],
    ['<!-- wp:heading {"level":4} -->\n<h4 class="wp-block-heading">'+chars+'</h4>\n<!-- /wp:heading -->',1],
    ['<!-- wp:heading --><h2>'+chars+'</h2><!-- /wp:heading -->',1],
    ['<!-- wp:list --><ol><!-- wp:list-item --><li>'+chars+'</li><!-- /wp:list-item --></ol><!-- /wp:list -->',2],
    ['<!-- wp:code --><pre class="wp-block-code"><code>'+chars+'</code></pre><!-- /wp:code -->',1],
    ['<!-- wp:preformatted --><pre class="wp-block-preformatted">'+chars+'</pre><!-- /wp:preformatted -->',1],
    ['<!-- wp:verse --><pre class="wp-block-verse">'+chars+'</pre><!-- /wp:verse -->',1],
    ['<!-- wp:buttons --><div><!-- wp:button --><div class="wp-block-button"><a class="wp-block-button__link wp-element-button" href="/trail/map/">'
      +chars+'</a></div><!-- /wp:button --></div><!-- /wp:buttons -->',2],
    ['<!-- wp:details --><details class="wp-block-details"><summary>'+chars+'</summary>\n'+article+'\n</details><!-- /wp:details -->',1],
    ['<!-- wp:quote --><blockquote class="wp-block-quote">'+article+'<cite>'+chars+'</cite></blockquote><!-- /wp:quote -->',1],
    ['<!-- wp:pullquote --><figure class="wp-block-pullquote"><blockquote><p>Earlier &amp; fixed</p><cite>'+chars+'</cite></blockquote></figure><!-- /wp:pullquote -->',1],
  ]){
    const area=input(marker+markup+marker);
    const list=window.wprOutline(area);
    assert.equal(list.readLine(index),original,markup);
    assert.equal(list.replaceLine(index,original),index);
    assert.equal(area.value,marker+markup+marker);
    assert.equal(area.events.length,0);
    assert.equal(list.replaceLine(index,next),index);
    assert.equal(area.value,marker+markup.replace(chars,encoded)+marker);
    assert.equal(area.events.length,1);
    assert.equal(window.wprOutline(area).readLine(index),next);
    assert.throws(()=>list.replaceLine(index,'stale'),/changed/);
  }
});

test('line edits decline formatting, unknown references, multiline, bindings and locked parents without changing source',()=>{
  const raw=body=>'<!-- wp:paragraph --><p>'+body+'</p><!-- /wp:paragraph -->';
  for(const [markup,index=0] of [
    [raw('Hi <strong>there</strong>')],[raw('&copy;')],[raw('&amp')],[raw('a\nb')],
    [raw('&#x110000;')],[raw('&#xD800;')],[raw('&#0;')],[raw('&#10;')],[raw('x'.repeat(2049))],
    ['<!-- wp:heading {"level":4} --><h2>wrong</h2><!-- /wp:heading -->'],
    ['<!-- wp:buttons --><!-- wp:button --><div class="wp-block-button"><a class="wp-block-button__link wp-element-button" href="//example.test/trails">Map</a></div><!-- /wp:button --><!-- /wp:buttons -->',1],
    ['<!-- wp:buttons --><!-- wp:button --><div class="wp-block-button"><a class="wp-block-button__link wp-element-button"><span>Rich</span></a></div><!-- /wp:button --><!-- /wp:buttons -->',1],
    ['<!-- wp:details --><details class="wp-block-details"><summary>Title</summary><summary>Second</summary>'+article+'</details><!-- /wp:details -->'],
    ['<!-- wp:quote --><blockquote class="wp-block-quote">'+article+'<cite>A</cite><cite>B</cite></blockquote><!-- /wp:quote -->'],
    ['<!-- wp:pullquote --><figure class="wp-block-pullquote"><blockquote><p>Held</p><cite><em>Name</em></cite></blockquote></figure><!-- /wp:pullquote -->'],
    ['<!-- wp:paragraph {"metadata":{"bindings":{}}} --><p>Bound</p><!-- /wp:paragraph -->'],
    ['<!-- wp:paragraph {"metadata":{"name":"a","name":"b"}} --><p>Copy</p><!-- /wp:paragraph -->'],
    ['<!-- wp:paragraph {"lock":{"move":true}} --><p>No</p><!-- /wp:paragraph -->'],
    [group(raw('No'),{templateLock:'contentOnly'}),1],
    ['<!-- wp:quote --><blockquote>'+article+'</blockquote><!-- /wp:quote -->'],
    ['<!-- wp:list --><ul><!-- wp:list-item --><li>A'+article+'</li><!-- /wp:list-item --></ul><!-- /wp:list -->',1]
  ]){
    const area=input(markup),list=window.wprOutline(area);
    assert.equal(list.readLine(index),null,markup);
    assert.throws(()=>list.replaceLine(index,'Not accepted'),/single plain line/);
    assert.equal(area.value,markup);assert.equal(area.events.length,0);
  }
  const area=input(article),list=window.wprOutline(area);
  for(const invalid of ['', '   ', 'a\nb','\u0000Hi','a\u2028b','a\u2029b','\udfff','x'.repeat(2049),42]){
    assert.throws(()=>list.replaceLine(0,invalid),/plain text/);
    assert.equal(area.value,article);assert.equal(area.events.length,0);
  }
});
