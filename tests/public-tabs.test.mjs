import { strict as assert } from 'node:assert';
import { test } from 'node:test';
import { readFileSync } from 'node:fs';
import { parseImage } from './pinned-parser.mjs';

test('the 7.2 parser recognizes the same nested tab fixture as the Rust server',() => {
  const source=readFileSync(new URL('public_tabs.rs',import.meta.url),'utf8');
  const markup=source.match(/r#"(<!-- wp:tabs \{.*?<!-- \/wp:tabs -->)"#;/s)[1];
  const tabs=parseImage(markup,'core/tabs');
  assert.equal(tabs.attrs.activeTabIndex,1);
  assert.deepEqual(Array.from(tabs.innerBlocks,b=>b.blockName),['core/tab-list','core/tab-panels']);
  const panels=tabs.innerBlocks[1];
  assert.equal(panels.innerBlocks.length,2);
  assert.equal(panels.innerBlocks[1].innerBlocks[0].blockName,'core/post-title');
});

let focus;
class Element {
  constructor(tag,classes='',children=[]) {
    this.tagName=tag.toUpperCase();
    this.className=classes;
    this.classList={contains:x=>this.className.split(' ').includes(x)};
    this.children=children;
    this.events={};this.attrs={};
  }
  setAttribute(name,value) {this.attrs[name]=value;}
  addEventListener(name,listener) {this.events[name]=listener;}
  append(child) {this.children.push(child);}
  replaceChildren(...children) {this.children=children;}
  closest() {return this.direction?{dir:this.direction}:null;}
  focus() {focus=this;}
}
function group() {
  const label=new Element('span','wpr-tab-label');label.textContent='旅行';
  const items=['One <text>','二つ目','Three'].map((text,index)=>{
    const title=new Element('summary');title.textContent=text;
    const part=new Element('details','wpr-tab-panel',[title,new Element('div','wpr-tab-body')]);
    part.open=index===1;
    return part;
  });
  return new Element('div','wpr-tabs wp-block-tabs',[label,...items]);
}
test('local tabs hydrate independently, preserve bodies and support scoped keyboard navigation',async()=>{
  const one=group(),two=group(),bad=group();
  bad.children[1].children.pop();
  const original=one.children[2].children[1];
  globalThis.document={
    querySelectorAll:()=>[one,two,bad],
    getElementById:id=>id==='wpr-tab-1'?{}:null,
    createElement:tag=>new Element(tag)
  };
  try {await import('../assets/public-tabs.js');}
  finally {delete globalThis.document;}
  assert.equal(bad.children[1].tagName,'DETAILS');
  const [list,...bodies]=one.children;
  assert.equal(list.attrs.role,'tablist');
  assert.equal(list.attrs['aria-label'],'旅行');
  const keys=list.children;
  assert.equal(keys[0].textContent,'One <text>');
  assert.equal(original,bodies[1]);
  assert.notEqual(keys[0].id,'wpr-tab-1');
  assert.notEqual(keys[0].id,two.children[0].children[0].id);
  function selected(i) {
    keys.forEach((tab,index)=>{
      assert.equal(tab.attrs['aria-selected'],String(i===index));
      assert.equal(tab.tabIndex,i===index?0:-1);
      assert.equal(tab.attrs['aria-controls'],bodies[index].id);
      assert.equal(bodies[index].attrs['aria-labelledby'],tab.id);
      assert.equal(bodies[index].hidden,i!==index);
    });
  }
  selected(1);
  assert.equal(focus,undefined);
  const move=(index,key,next)=>{
    let stopped=false;
    keys[index].events.keydown({key,preventDefault(){stopped=true;}});
    assert.equal(stopped,true);
    selected(next);
    assert.equal(focus,keys[next]);
  };
  move(1,'End',2);move(2,'ArrowRight',0);move(0,'ArrowLeft',2);move(2,'Home',0);
  one.direction='rtl';move(0,'ArrowRight',2);
  keys[2].events.keydown({key:'Home',ctrlKey:true});
  selected(2);
  keys[0].events.click();
  selected(0);
  assert.equal(two.children[0].children[1].attrs['aria-selected'],'true');
});
