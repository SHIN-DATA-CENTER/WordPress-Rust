import assert from 'node:assert/strict';
import { test } from 'node:test';
import { randomUUID } from 'node:crypto';
import { recovery } from './private-drafts-fixture.mjs';

const validNotes=JSON.stringify([{id:randomUUID(),content:'<strong>未公開 & internal</strong>'}]);
const source={title:'Private text',content:'<!-- wp:test -->\n<special> & "raw"</special>\n<!-- /wp:test -->',
  excerpt:'Draft only',meta:{footnotes:validNotes}};
const phrase=randomUUID();
function start(options={},behavior={}){
  const api=recovery(behavior);
  const state=structuredClone(source),restored=[];
  const clear=api.start({slot:api.slot,lang:'en',site:'https://local.example.test/sites/alpha',
    actor:1,endpoint:'posts',id:42,version:7,notes:true,
    snapshot:()=>state,canRestore:()=>true,restore:values=>restored.push(structuredClone(values)),...options});
  return {...api,restored,clear,state};
}
test('Web Crypto snapshots are randomized and unselected fields and notes never cross the review boundary',async()=>{
  const a=start();
  assert.doesNotMatch(a.slot.innerHTML,/\sname=/i);
  const first=await a.encrypt(phrase);
  const second=await a.encrypt(phrase);
  const data=new Uint8Array(await first.arrayBuffer());
  assert.equal(new TextDecoder().decode(data.slice(0,5)),'WPRD1');
  assert.notDeepEqual(data,new Uint8Array(await second.arrayBuffer()));
  for(const raw of [source.title,'未公開','/sites/alpha',phrase])assert(!Buffer.from(data).includes(raw));
  assert.equal(a.blobs.size,1);
  a.slot.open=false;
  a.slot.dispatchEvent(new Event('toggle'));
  assert.equal(a.blobs.size,0);
  const b=start({version:8});
  b.state.title='Server edit';
  b.state.content='Current body';
  b.state.meta.footnotes='[]';
  const preview=await b.review(first,phrase);
  assert.match(preview,/Different versions/);
  assert.match(preview,/&lt;special&gt; &amp; "raw"/);
  assert.doesNotMatch(preview,/<special>|<strong>未公開|data-local-use-excerpt|<input\b[^>]*\schecked\b/);
  await b.click('use');
  assert.match(b.controls.status.textContent,/at least one field/);
  b.controls['use-body'].checked=true;
  await b.click('use');
  assert.deepEqual(b.restored,[{content:source.content,footnotes:validNotes}]);
  assert.equal(b.controls.report.innerHTML,'');
});
test('wrong account, item, type, site, footnote support, password or modified file cannot populate review',async()=>{
  const original=await start().encrypt(phrase);
  for(const change of [{actor:2},{id:0,version:0},{endpoint:'pages'},{site:'https://local.example.test'},{notes:false}]){
    const ui=start(change);
    assert.equal(await ui.review(original,phrase),'');
    assert.match(ui.controls.status.textContent,/Cannot open/);
    assert.deepEqual(ui.restored,[]);
  }
  const ui=start();
  assert.equal(await ui.review(original,randomUUID()),'');
  assert.match(ui.controls.status.textContent,/Cannot open/);
  for(const n of [1,10,24,original.size-1]){
    const data=new Uint8Array(await original.arrayBuffer());
    data[n]^=1;
    assert.equal(await ui.review(new File([data],'private.wprd'),phrase),'');
    assert.match(ui.controls.status.textContent,/Cannot open/);
  }
  assert.equal(await ui.review({size:8*1024*1024+1,name:'big.wprd'},phrase),'');
  assert.match(ui.controls.status.textContent,/Cannot open/);
  assert.deepEqual(ui.restored,[]);
});
test('stale review, canceled confirmation and a file replaced during reading cannot change editor fields',async()=>{
  const a=start(),file=await a.encrypt(phrase);
  const canceled=start({},{accept:false});
  canceled.state.excerpt='Unsaved';
  assert.match(await canceled.review(file,phrase),/data-local-use-excerpt/);
  canceled.controls['use-excerpt'].checked=true;
  await canceled.click('use');
  assert.deepEqual(canceled.restored,[]);
  const b=start();
  b.state.title='Edited here';
  await b.review(file,phrase);
  b.controls['use-title'].checked=true;
  b.state.content='Another change';
  await b.click('use');
  assert.match(b.controls.status.textContent,/changed/);
  assert.equal(b.controls.report.innerHTML,'');
  let finish;
  const pending=b.review({size:file.size,name:file.name,arrayBuffer:()=>new Promise(done=>{finish=done;})},phrase);
  assert.ok(finish);
  b.controls.file.files=[file];
  b.controls.file.dispatchEvent(new Event('change'));
  finish(await file.arrayBuffer());
  assert.equal(await pending,'');
  assert.deepEqual(b.restored,[]);
});
test('unsupported, oversize or ambiguous text never falls back to plaintext; new items work without notes',async()=>{
  const disabled=start({lang:'ja'},{secure:false});
  assert.match(disabled.slot.textContent,/Web Crypto/);
  assert.equal(disabled.blobs.size,0);
  const f=start();
  f.controls.key.value='short';
  await f.click('encrypt');
  assert.match(f.controls.status.textContent,/12 characters/);
  assert.equal(f.blobs.size,0);
  for(const data of [
    {title:'あ'.repeat(1500)},{content:'\ud800'},{excerpt:'a'.repeat(100001)},
    {meta:{footnotes:'[{}]'}},{meta:{footnotes:JSON.stringify([...JSON.parse(validNotes),...JSON.parse(validNotes)])}}
  ]){
    Object.assign(f.state,structuredClone(source),data);
    f.controls.key.value=f.controls.verify.value=phrase;
    await f.click('encrypt');
    assert(f.controls.link.hidden);
    assert.equal(f.blobs.size,0);
  }
  const fresh=start({id:0,version:0,notes:false,lang:'ja'});
  assert.match(fresh.slot.innerHTML,/暗号化/);
  const file=await fresh.encrypt(phrase);
  fresh.state.title='新規の仮タイトル';
  const report=await fresh.review(file,phrase);
  assert.match(report,/タイトル/);
  assert.doesNotMatch(report,/未公開/);
  fresh.controls['use-title'].checked=true;
  await fresh.click('use');
  assert.deepEqual(fresh.restored,[{title:source.title}]);
});
