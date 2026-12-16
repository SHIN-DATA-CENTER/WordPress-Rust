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

export function outlineCases(catalog){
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
      const review=catalog?list.review(catalog)[i]:undefined;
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
      seen.set(name,{name,group,review,source,edited:area.value,mode:direct.has(name)?'source':'name'});
    }
  }
  assert.deepEqual(new Set(seen.keys()),new Set(registry.keys()));
  return Array.from(seen.values());
}

export function structuralCases(){
  const window={wp:{blocks,blockSerializationDefaultParser:{parse:parseDocument}}};
  runInNewContext(read('../assets/block-focus.js'),{window,Event,TextEncoder},{timeout:1500,contextCodeGeneration:{strings:false,wasm:false}});
  const marker='<!-- wp:example/unsupported {"code":"do not rewrite"} /-->';
  const para='<!-- wp:paragraph --><p>Evening dispatch</p><!-- /wp:paragraph -->';
  const title='<!-- wp:heading --><h2>Headlines</h2><!-- /wp:heading -->';
  const list='<!-- wp:list-item --><li>Entry</li><!-- /wp:list-item -->';
  const tested=[];
  for(const [name,source,index,op,want,args=[],rendered] of [
    ['duplicate nested paragraph',marker+'<!-- wp:group --><div>'+para+title+'</div><!-- /wp:group -->',2,'duplicate',para+para],
    ['remove heading',marker+title+para,1,'remove',marker+para],
    ['duplicate list item','<!-- wp:list --><ul>'+list+'</ul><!-- /wp:list -->'+marker,1,'duplicate',list+list],
    ['insert heading before',marker+para,1,'insertText','<h3 class="wp-block-heading">Welcome 🌲 &amp; news</h3>',['before','h3','Welcome 🌲 & news'],'Welcome 🌲 &amp; news'],
    ['insert nested paragraph after',marker+'<!-- wp:group --><div>'+para+'</div><!-- /wp:group -->',2,'insertText','<p>Rust &lt;HTML&gt;</p>',['after','paragraph','Rust <HTML>'],'Rust &lt;HTML&gt;'],
    ['insert list item','<!-- wp:list --><ul>'+list+'</ul><!-- /wp:list -->'+marker,1,'insertText','<li>Apple</li>',['before','list-item','Apple'],'<li>Apple</li>'],
    ['switch to heading',marker+para,1,'transform','<h2 class="wp-block-heading">Evening dispatch</h2>',['h2'],'Evening dispatch</h2>'],
    ['switch to paragraph',marker+title,1,'transform','<p>Headlines</p>',['paragraph'],'<p>Headlines</p>'],
    ['rewrite paragraph',marker+para,1,'replaceLine','<p>自家製 &amp; new</p>',['自家製 & new'],'自家製 &amp; new'],
    ['rewrite heading',marker+title,1,'replaceLine','<h2>Winter news</h2>',['Winter news'],'Winter news</h2>'],
    ['rewrite list item','<!-- wp:list --><ul>'+list+'</ul><!-- /wp:list -->'+marker,1,'replaceLine','<li>紅茶</li>',['紅茶'],'<li>紅茶</li>'],
    ['rewrite code',marker+'<!-- wp:code --><pre class="wp-block-code"><code>old</code></pre><!-- /wp:code -->',1,'replaceLine','<code>a &lt; b</code>',['a < b'],'a &lt; b'],
    ['rewrite preformatted',marker+'<!-- wp:preformatted --><pre class="wp-block-preformatted">was</pre><!-- /wp:preformatted -->',1,'replaceLine','>new line</pre>',['new line'],'new line</pre>'],
    ['rewrite verse',marker+'<!-- wp:verse --><pre class="wp-block-verse">old</pre><!-- /wp:verse -->',1,'replaceLine','>雨音</pre>',['雨音'],'雨音</pre>'],
    ['rewrite button label',marker+'<!-- wp:buttons --><div class="wp-block-buttons"><!-- wp:button --><div class="wp-block-button"><a class="wp-block-button__link wp-element-button" href="/trails/">Map</a></div><!-- /wp:button --></div><!-- /wp:buttons -->',2,'replaceLine','>地図を表示</a>',['地図を表示'],'地図を表示</a>'],
    ['rewrite summary',marker+'<!-- wp:details --><details class="wp-block-details"><summary>Earlier</summary>'+para+'</details><!-- /wp:details -->',1,'replaceLine','<summary>最新の経路</summary>',['最新の経路'],'最新の経路</summary>'],
    ['rewrite citation',marker+'<!-- wp:quote --><blockquote class="wp-block-quote">'+para+'<cite>Walker</cite></blockquote><!-- /wp:quote -->',1,'replaceLine','<cite>編集部</cite>',['編集部'],'編集部</cite>'],
    ['rewrite pullquote citation',marker+'<!-- wp:pullquote --><figure class="wp-block-pullquote"><blockquote><p>Read</p><cite>Observer</cite></blockquote></figure><!-- /wp:pullquote -->',1,'replaceLine','<cite>読者</cite>',['読者'],'読者</cite>']
  ]){
    const area={value:source,dispatchEvent(event){assert.equal(event.type,'input');}};
    const outline=window.wprOutline(area);
    const at=outline[op](index,...args);
    assert.ok(area.value.includes(want),name);assert.ok(area.value.includes(marker));
    assert.ok(window.wprOutline(area).labels[at]);
    tested.push({name,source,edited:area.value,rendered});
  }
  return tested;
}
