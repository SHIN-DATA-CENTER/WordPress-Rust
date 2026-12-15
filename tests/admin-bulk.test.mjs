// Run the actual admin entry point with a small DOM and a synthetic REST service.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { setImmediate as flush } from 'node:timers/promises';
import { Script } from 'node:vm';

const admin = new Script(readFileSync(new URL('../assets/admin.js', import.meta.url), 'utf8'));
const record = (id, status='draft', parent=0) => ({
  id, status, parent, title:{raw:'Story '+id}, modified:'2026-12-01T03:04:00', link:'/item/'+id, version:7
});

class Control extends EventTarget {
  checked = false;
  value = '';
  focus() { this.focused = true; }
  change(value) {
    if (typeof value === 'boolean') this.checked=value;
    else this.value=value;
    this.dispatchEvent(new Event('change'));
  }
  click() { this.dispatchEvent(new Event('click')); }
}
class Panel {
  setAttribute(key,value) { this[key]=value; }
  set innerHTML(html) {
    this.html=html;
    this.controls={'[name="s"]':new Control()};
    this.boxes=[...html.matchAll(/<input type="checkbox" data-bulk-row="(\d+)"([^>]*)>/g)]
      .map(([,id,attrs])=>Object.assign(new Control(),{id:Number(id),checked:attrs.includes(' checked')}));
    if (!html.includes('data-bulk-all')) return;
    for (const key of ['all','clear','apply','count']) {
      assert.ok(html.includes('data-bulk-'+key));
      this.controls['[data-bulk-'+key+']']=new Control();
    }
    assert.ok(html.includes('name="bulk_action"'));
    this.controls['[name="bulk_action"]']=new Control();
  }
  querySelector(selector) {
    if (selector==='[data-bulk-row]:checked') return this.boxes.find(box=>box.checked);
    return this.controls[selector];
  }
  querySelectorAll(selector) {
    if (selector==='[data-bulk-row]') return this.boxes;
    assert.equal(selector,'button, input, select');
    return [...this.boxes,...Object.values(this.controls)];
  }
  get all() { return this.querySelector('[data-bulk-all]'); }
  get choice() { return this.querySelector('[name="bulk_action"]'); }
  get apply() { return this.querySelector('[data-bulk-apply]'); }
  get clear() { return this.querySelector('[data-bulk-clear]'); }
  get count() { return this.querySelector('[data-bulk-count]').textContent; }
  get selected() { return this.boxes.filter(b=>b.checked).map(b=>b.id); }
}

async function list({page='posts', role='editor', items=[record(1),record(2)], total=items.length,
  search='', confirm=true, respond=()=>null}={}) {
  const panel=new Panel(), notice={}, requests=[], writes=[], prompts=[];
  const root='/sites/sample', prefix=root+'/wp-json/wp/v2/';
  const document={
    body:{dataset:{page,role,root,nonce:'fixture-nonce'}},
    querySelector:selector=>selector==='#panel' ? panel : notice
  };
  let active=0, peak=0;
  async function fetch(url,request) {
    requests.push(url);
    const route=url.slice(prefix.length);
    const reply=(data,status=200)=>({ok:status===200,status,json:async()=>data,
      headers:{get:field=>String(field==='X-WP-Total'? total:Math.ceil(total/20))}});
    if (request.method==='GET') return reply(route.startsWith('types/')
      ? {name:'List',rest_base:page} : structuredClone(items));
    const id=Number(route.split('/')[1].split('?')[0]);
    const body=request.body===undefined ? null:JSON.parse(request.body);
    const write={url,method:request.method,body,nonce:request.headers['X-WP-Nonce']};
    writes.push(write);
    peak=Math.max(peak,++active);
    try {
      const result=await respond(id,write);
      if (result) return reply(result.data,result.status);
      const item=items.find(row=>row.id===id);
      item.version++;
      item.status=body?.status || 'trash';
      return reply(structuredClone(item));
    } finally { active--; }
  }
  admin.runInNewContext({document,fetch,URLSearchParams,File:class {},FormData:class {},
    location:{search,pathname:root+'/wp-admin/edit.php'},confirm:message=>{prompts.push(message);return confirm;}});
  await flush();
  return {panel,notice,requests,writes,prompts,peak:()=>peak};
}

test('select all is page-local and mixed selection, clear, cancellation and row labels are accessible',async()=>{
  const {panel,requests,prompts,writes}=await list({total:142,confirm:false,search:'?s=night&paged=2',
    items:[{...record(1),title:{raw:'<One> & "two"'}},record(2)]});
  const query=new URL(requests[1],'https://example.test').searchParams;
  assert.equal(query.get('page'),'2');
  assert.equal(query.get('per_page'),'20');
  assert.equal(query.get('context'),'edit');
  assert.equal(query.get('search'),'night');
  assert.ok(query.get('_fields').split(',').includes('version'));
  assert.match(panel.html,/aria-label="Select &lt;One&gt; &amp; &quot;two&quot; \(#1\)"/);
  assert.match(panel.html,/role="status" data-bulk-count/);
  assert.equal(panel.count,'0 of 2 selected');
  panel.boxes[0].change(true);
  assert.equal(panel.all.indeterminate,true);
  assert.equal(panel.apply.disabled,true);
  panel.all.change(true);
  assert.deepEqual(panel.selected,[1,2]);
  assert.equal(panel.all.indeterminate,false);
  panel.choice.change('trash');
  assert.equal(panel.apply.disabled,false);
  panel.apply.click();
  await flush();
  assert.match(prompts[0],/Move to trash: 2 selected posts/);
  assert.deepEqual(writes,[]);
  panel.clear.click();
  assert.equal(panel.all.focused,true);
  assert.equal(panel.clear.disabled,true);
  assert.deepEqual(panel.selected,[]);
});

test('trash is serial, guarded against double apply, and keeps only failed rows checked with escaped errors',async()=>{
  let release;
  const gate=new Promise(resolve=>{release=resolve;});
  const {panel,writes,prompts,notice,peak}=await list({items:[record(1),record(2),record(3)],respond:async id=>{
    await gate;
    if (id===2) return {status:409,data:{message:'Changed <reload> & review'}};
    if (id===3) return {status:403,data:{message:'Not allowed'}};
  }});
  panel.all.change(true);
  panel.choice.change('trash');
  panel.apply.click();
  panel.apply.click();
  assert.equal(panel['aria-busy'],'true');
  assert.equal(panel.boxes[0].disabled,true);
  assert.equal(writes.length,1);
  assert.equal(prompts.length,1);
  release();
  await flush();
  assert.deepEqual(writes,[1,2,3].map(id=>({url:'/sites/sample/wp-json/wp/v2/posts/'+id+'?version=7',
    method:'DELETE',body:null,nonce:'fixture-nonce'})));
  assert.equal(peak(),1);
  assert.deepEqual(panel.selected,[2,3]);
  assert.match(panel.html,/aria-describedby="bulk-error-2"/);
  assert.match(panel.html,/id="bulk-error-2".*Changed &lt;reload&gt; &amp; review/);
  assert.match(panel.html,/id="bulk-error-3".*Not allowed/);
  assert.equal(panel.boxes[0].focused,true);
  assert.equal(panel['aria-busy'],'false');
  assert.equal(notice.className,'error');
  assert.match(notice.textContent,/1 updated .* 2 failed/);
  assert.equal(panel.apply.disabled,true);
  panel.choice.change('pending');
  panel.apply.click();
  await flush();
  assert.deepEqual(writes.slice(3).map(w=>w.body),[{status:'pending',version:7},{status:'pending',version:7}]);
});

test('restore chooses parents first, writes draft only, and preserves filtered navigation',async()=>{
  const {panel,writes,notice}=await list({page:'pages',search:'?post_type=page&post_status=trash&s=ABC&paged=2',
    total:23,items:[record(4,'trash',3),record(3,'trash',2),record(2,'trash')]});
  panel.all.change(true);
  panel.choice.change('purge');
  assert.equal(panel.apply.disabled,true);
  panel.apply.click();
  assert.equal(writes.length,0);
  panel.choice.change('restore');
  panel.apply.click();
  await flush();
  assert.deepEqual(writes,[2,3,4].map(id=>({url:'/sites/sample/wp-json/wp/v2/pages/'+id,method:'POST',
    body:{status:'draft',version:7},nonce:'fixture-nonce'})));
  assert.match(panel.html,/post_type=page&amp;post_status=trash&amp;s=ABC&amp;paged=1/);
  assert.match(panel.html,/No items found/);
  assert.match(notice.textContent,/3 updated/);
});

test('contributor actions are restricted; pages, subscribers, patterns and empty lists have no bulk editor',async()=>{
  const {panel,writes}=await list({role:'contributor'});
  panel.all.change(true);
  for (const restricted of ['publish','private','restore','purge']) {
    panel.choice.change(restricted);
    assert.equal(panel.apply.disabled,true);
    panel.apply.click();
  }
  assert.equal(writes.length,0);
  panel.choice.change('pending');
  panel.apply.click();
  await flush();
  assert.deepEqual(writes.map(w=>w.body),[{status:'pending',version:7},{status:'pending',version:7}]);
  for (const options of [{role:'subscriber'},{role:'author',page:'pages'},{page:'blocks'},{page:'navigation'},{items:[]}]) {
    const other=await list(options);
    assert.ok(!other.panel.html?.includes('data-bulk-all'));
    assert.equal(other.writes.length,0);
  }
});

test('no-op status updates and missing version fail closed without sending working copies or dates',async()=>{
  const {panel,notice,writes}=await list({items:[record(1,'publish'),record(2,'future'),
    {...record(3),version:null},record(4)],respond:id=>{
      if(id===2) return {data:{...record(id,'future'),version:8}};
      if(id===4) return {data:{}};
    }});
  panel.all.change(true);
  panel.choice.change('publish');
  panel.apply.click();
  await flush();
  assert.deepEqual(writes.map(w=>w.body),[{status:'publish',version:7},{status:'publish',version:7}]);
  assert.deepEqual(panel.selected,[3,4]);
  assert.match(panel.html,/Missing or invalid item version/);
  assert.match(panel.html,/Result not confirmed/);
  assert.match(notice.textContent,/1 updated .* 1 already matched .* 2 failed.*1 scheduled/);
});

test('single trash and restore still work and carry the same item version guard',async()=>{
  for (const trash of [false,true]) {
    const {panel,writes}=await list({items:[record(9,trash?'trash':'draft')],search:trash?'?post_status=trash':''});
    const action=trash?'restore:9':'trash:9';
    panel.onclick({target:{closest:()=>({dataset:{action}})}});
    await flush();
    assert.deepEqual(writes,[{url:'/sites/sample/wp-json/wp/v2/posts/9'+(trash?'':'?version=7'),
      method:trash?'POST':'DELETE',body:trash?{status:'draft',version:7}:null,nonce:'fixture-nonce'}]);
  }
});
