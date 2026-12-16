import test from 'node:test';
import { strict as assert } from 'node:assert';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import { parseDocument } from './pinned-parser.mjs';

const read = file => readFileSync(new URL(file,import.meta.url),'utf8').replaceAll('\r\n','\n');
const source = read('./fixtures/editor-mixed.html');
const code = read('../assets/block-focus.js');
const window = { wp:{blockSerializationDefaultParser:{parse:parseDocument}} };
runInNewContext(code,{window,Event},{timeout:1500,contextCodeGeneration:{strings:false,wasm:false}});
function input(value=source) {
  return {
    value, events:[],
    focus() {this.focused=true;},
    setSelectionRange(start,end) {this.selection=this.value.slice(start,end);},
    dispatchEvent(event) {this.events.push({kind:event.type,bubbles:event.bubbles});}
  };
}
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
