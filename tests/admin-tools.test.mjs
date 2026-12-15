import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { setImmediate as flush } from 'node:timers/promises';
import { Script } from 'node:vm';

const script = new Script(readFileSync(new URL('../assets/admin.js', import.meta.url), 'utf8'));
const fixture = new File(['<rss>日本語</rss>'], 'not-sent.xml', { type:'application/xml' });
const success = {
  counts: {created:3, publish_status:2, future_status:0, pending_attachments:1},
  sha256:'abc123', applied:false, receipt:'opaque'
};

function tools(view, replies, role='administrator') {
  const form = () => Object.assign(new EventTarget(), {
    dataset:{}, fields:{}, elements:{current_password:{value:'temporary'}},
    reset(){ this.fields = {}; this.wasReset = true; }
  });
  const file = new EventTarget(), button = {}, review = form(), download = form();
  review.elements.file = file;
  review.querySelector = () => button;
  const notice = {}, writes = [], saved = [], revoked = [];
  const forms = {'#wxr-review':review, '#wxr-download':download};
  const summary = {
    html:'',
    set innerHTML(html) {
      this.html = html;
      if (html.includes('id="wxr-apply"')) forms['#wxr-apply'] = form();
    },
    focus(){ this.focused = true; },
    replaceChildren(){ this.html = ''; delete forms['#wxr-apply']; }
  };
  const panel = {
    lang:'ja', setAttribute(){},
    querySelector:sel=>sel === '#wxr-summary' ? summary : forms[sel]
  };
  const document = {
    body:{dataset:{page:'tools',role,root:'/sites/demo',nonce:'site-session-nonce',toolsCatalog:JSON.stringify({
      'Import WordPress content':'インポート', 'Preview ready. No records were saved.':'プレビュー完了'
    })}, append(){}},
    querySelector:sel=>sel==='#panel' ? panel : notice,
    createElement:tag=>{
      assert.equal(tag,'a');
      return {remove(){},click(){ saved.push([this.download,this.href]); }};
    }
  };
  class FormData extends Map { constructor(f){ super(Object.entries(f.fields)); } }
  const run = async (selector, fields, twice=false) => {
    const f = forms['#wxr-'+selector];
    assert.ok(f);
    f.fields = fields;
    f.dispatchEvent(new Event('submit',{cancelable:true}));
    if (twice) f.dispatchEvent(new Event('submit',{cancelable:true}));
    await flush();
    return f;
  };
  const fetch = async (url, options) => {
    writes.push({url, options, body:JSON.parse(options.body)});
    const response = replies.shift();
    if (!response) throw new Error('offline');
    return {
      ok: !response.status, status:response.status || 200,
      headers:{get:()=>response.type || 'application/json'},
      json:async()=>response, blob:async()=>new Blob(['<rss/>'])
    };
  };
  const URL = { createObjectURL:()=> 'blob:private', revokeObjectURL:url=>revoked.push(url) };
  script.runInNewContext({
    document,location:{search:'',pathname:'/sites/demo/wp-admin/'+view+'.php'},URLSearchParams,
    TextDecoder,File,FormData,fetch,URL,setTimeout:cb=>cb()
  });
  return {run,notice,writes,panel,forms,summary,file,review,download,button,saved,revoked};
}

const confirm = {current_password:'temporary',acknowledge:'on'};

test('review is separate from applying the exact file, with localized accessible feedback',async () => {
  const w = tools('tools',[success,{...success,applied:true}]);
  assert.match(w.panel.innerHTML,/インポート/);
  assert.match(w.panel.innerHTML,/\/sites\/demo\/wp-admin\/export.php/);
  await w.run('review',{file:fixture},true);
  assert.equal(w.writes.length,1);
  const first=w.writes[0];
  assert.equal(first.url,'/sites/demo/wp-admin/import.php');
  assert.deepEqual(first.body,{intent:'review',xml:await fixture.text()});
  assert.equal(first.options.method,'POST');
  assert.equal(first.options.redirect,'error');
  assert.equal(first.options.headers['X-WP-Nonce'],'site-session-nonce');
  assert.equal(w.notice.textContent,'プレビュー完了');
  assert.equal(w.notice.lang,'ja');
  assert.equal(w.summary.focused,true);
  assert.match(w.summary.html,/abc123/);
  assert.doesNotMatch(w.summary.html,/opaque|<rss>|not-sent\.xml/);
  const applied = await w.run('apply',confirm,true);
  assert.equal(w.writes.length,2);
  assert.deepEqual(w.writes[1].body,{intent:'apply',xml:await fixture.text(),receipt:'opaque',acknowledge:true,current_password:'temporary'});
  assert.equal(applied.elements.current_password.value,'');
  assert.ok(w.review.wasReset);
  assert.equal(w.file.disabled,false);
  assert.match(w.summary.html,/Import complete/);
  assert.equal(w.forms['#wxr-apply'],undefined);
});

test('oversized and broken UTF-8 files stay local; a file change cancels pending approval',async () => {
  const w = tools('import',[success]);
  for(const file of [new File([new Uint8Array([255])],'bad.xml'),{size:1024*1024+1},new File([],'empty.xml')]){
    await w.run('review',{file});
    assert.match(w.notice.textContent,/UTF-8/);
  }
  assert.equal(w.writes.length,0);
  await w.run('review',{file:fixture});
  await w.run('apply',{current_password:'temporary'});
  assert.equal(w.writes.length,1);
  w.file.dispatchEvent(new Event('change'));
  assert.equal(w.forms['#wxr-apply'],undefined);
  assert.equal(w.summary.html,'');
});

test('conflicts and disconnected requests never auto-submit a write or show an imported value',async () => {
  const w = tools('import',[success,{status:409,message:'private material'}]);
  await w.run('review',{file:fixture});
  await w.run('apply',confirm);
  assert.match(w.notice.textContent,/Preview again/);
  assert.equal(w.forms['#wxr-apply'],undefined);
  await w.run('review',{file:fixture});
  assert.equal(w.writes.length,3);
  assert.match(w.notice.textContent,/interrupted/);
  assert.equal(w.button.disabled,false);
  const denied = tools('import',[],'editor');
  assert.match(denied.panel.textContent,/not available/);
  assert.equal(denied.writes.length,0);
});

test('export requires approval, rejects HTML and revokes the private download URL',async () => {
  const w = tools('export',[{type:'text/html'},{type:'application/xml; charset=utf-8'}]);
  assert.match(w.panel.innerHTML,/private information/);
  await w.run('download',{current_password:'temporary'});
  assert.equal(w.writes.length,0);
  await w.run('download',confirm);
  assert.equal(w.saved.length,0);
  await w.run('download',confirm,true);
  assert.equal(w.writes[1].url,'/sites/demo/wp-admin/export.php');
  assert.deepEqual(w.writes[1].body,{intent:'download',acknowledge:true,current_password:'temporary'});
  assert.deepEqual(w.saved,[['wordpress-export.xml','blob:private']]);
  assert.deepEqual(w.revoked,['blob:private']);
  assert.equal(w.download.elements.current_password.value,'');
  assert.equal(w.notice.textContent,'Download started.');
});
