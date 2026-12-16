// The same 7.2 documents are used by the parser unit tests and the Rust
// process drill. No theme scripts, network sources or PHP are evaluated.
import { strict as assert } from 'node:assert';
import { readFileSync, readdirSync, existsSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import { parseDocument } from './pinned-parser.mjs';

const base=new URL('../wp-includes/blocks/',import.meta.url);
const registry=new Map();
for (const directory of readdirSync(base,{withFileTypes:true})){
  if(!directory.isDirectory())continue;
  const path=new URL(directory.name+'/block.json',base);
  if(!existsSync(path))continue;
  const block=JSON.parse(readFileSync(path,'utf8'));
  registry.set(block.name,block);
}
assert.equal(registry.size,115);
// These are the only registry calls outline editing needs. Use exact
// distribution flags rather than assume all core blocks allow renaming.
export const blocks={
  getBlockType:key=>registry.get(key),
  getBlockSupport:(key,feature,fallback)=>registry.get(key)?.supports?.[feature]??fallback
};

const direct=new Map([
  ['core/block',['"ref":9081','"ref":9082']],
  ['core/freeform',['From our archive','An earlier account']],
  ['core/missing',['example/legacy-label','example/previous-label']],
  ['core/navigation',['<!-- wp:navigation -->','<!-- wp:navigation {"overlayMenu":"never"} -->']],
  ['core/navigation-link',['"label":"About"','"label":"About us"']],
  ['core/pattern',['example/trail','example/other-trail']],
  ['core/template-part',['"slug":"header"','"slug":"alternate-header"']]
]);
const read=name=>readFileSync(new URL(name,import.meta.url),'utf8').replaceAll('\r\n','\n');

export function outlineCases(){
  const window={wp:{blocks,blockSerializationDefaultParser:{parse:parseDocument}}};
  runInNewContext(read('../assets/block-focus.js'),{window,Event},{timeout:1500,contextCodeGeneration:{strings:false,wasm:false}});
  const shapes=JSON.parse(read('./fixtures/editor-cases-72.json'));
  const seen=new Map();
  for(const [group,source] of Object.entries(shapes)){
    const walk=nodes=>Array.from(nodes).flatMap(node=>node.blockName?[node,...walk(node.innerBlocks)]:[]);
    for(const [i,node] of walk(parseDocument(source)).entries()){
      const name=node.blockName;
      if(!registry.has(name)||seen.has(name))continue;
      const area={value:source,count:0,dispatchEvent(event){assert.equal(event.type,'input');this.count++;}};
      const list=window.wprOutline(area);
      const focus=list.focus(i);
      assert.equal(focus.name,name);
      if(direct.has(name)){
        assert.equal(list.canRename(i),false,name);
        const [before,after]=direct.get(name);
        const old=focus.read();
        assert.ok(old.includes(before),name);
        focus.commit(old.replace(before,after));
        assert.equal(area.value,source.replace(old,old.replace(before,after)),name);
      }else{
        assert.equal(list.canRename(i),true,name);
        const label='試作 · '+name;
        assert.equal(list.rename(i,label),true,name);
        const expected=parseDocument(source);
        const selected=walk(expected)[i];
        // Compare semantic trees in the parser's own realm, not editor HTML.
        const normalized=tree=>JSON.parse(JSON.stringify(tree));
        selected.attrs.metadata={...selected.attrs.metadata,name:label};
        assert.deepEqual(normalized(parseDocument(area.value)),normalized(expected),name);
        const reopened=window.wprOutline(area);
        assert.equal(reopened.label(i),label);
      }
      assert.equal(area.count,1,name);
      assert.notEqual(source,area.value,name);
      const after=walk(parseDocument(area.value));
      assert.equal(after[i].blockName,name);
      assert.equal(after.length,list.labels.length);
      seen.set(name,{name,group,source,edited:area.value,mode:direct.has(name)?'source':'name'});
    }
  }
  assert.deepEqual(new Set(seen.keys()),new Set(registry.keys()));
  return Array.from(seen.values());
}
