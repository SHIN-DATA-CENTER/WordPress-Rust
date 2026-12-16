// The shipped Patterns screen with a synthetic local file and REST transport.
import {readFileSync} from 'node:fs';
import {Script} from 'node:vm';
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {setImmediate as flush} from 'node:timers/promises';

const entry=new Script(readFileSync(new URL('../assets/admin.js',import.meta.url),'utf8'));
const pattern={__file:'wp_block',title:'News <weekly>',content:'<!-- wp:paragraph --><p>Example</p><!-- /wp:paragraph -->',syncStatus:'unsynced'};
const source=JSON.stringify(pattern);
const digest='b'.repeat(64);
async function screen({existing=false}={}){
  const notice={}, calls=[], downloads=[];
  const input=Object.assign(new EventTarget(),{files:[new File([source],'news.json')]});
  const report={focus(){this.focused=true;},set textContent(v){this.innerHTML=v;}};
  const panel={
    querySelector:sel=>sel==='[data-pattern-file]'?input:sel==='[data-pattern-report]'?report:null,
    setAttribute(){}
  };
  const document={
    body:{dataset:{role:'editor',page:'blocks',root:'',nonce:'test'},append(a){a.attached=true;}},
    createElement(tag){
      assert.equal(tag,'a');
      return {click(){assert.ok(this.attached);downloads.push([this.href,this.download]);},remove(){this.attached=false;}};
    },
    querySelector:sel=>sel==='#panel'?panel:notice
  };
  let blob,revoked=false;
  const URL={createObjectURL(file){blob=file;return 'blob:pattern';},revokeObjectURL(){revoked=true;}};
  async function fetch(url,request){
    const route=url.slice('/wp-json/wp/v2/'.length);
    assert.equal(request.headers['X-WP-Nonce'],'test');
    const response=value=>({ok:true,headers:{get:()=>1},json:async()=>value});
    if(route==='types/wp_block')return response({name:'Patterns',rest_base:'blocks'});
    if(route.startsWith('blocks?')){
      assert.ok(decodeURIComponent(route).includes('version'));
      return response([{id:7,status:'draft',version:3,title:{raw:'News'}}]);
    }
    const body=request.body?JSON.parse(request.body):null;
    calls.push({route,body,method:request.method});
    if(route==='blocks/wpr-pattern-import'){
      return response({title:pattern.title,blocks:1,bytes:source.length,syncStatus:'unsynced',plan_sha256:digest,
        dry_run:!body.apply,existing,id:existing||body.apply?7:null});
    }
    if(route==='blocks/7/wpr-pattern-export?version=3')return response({...pattern,author:3,private_metadata:'not for export'});
    throw new Error('Unexpected request '+route);
  }
  entry.runInNewContext({document,fetch,File,Blob,TextDecoder,URL,URLSearchParams,FormData,location:{search:''},setTimeout:fn=>fn()});
  await flush();
  assert.match(panel.innerHTML,/Import a WordPress pattern/);
  const act=async action=>{panel.onclick({target:{closest:()=>({dataset:{action}})}});await flush();await flush();};
  return {act,panel,input,report,notice,calls,downloads,blob:()=>blob,revoked:()=>revoked};
}

test('Pattern file preview is plain source; only explicit approval can create a draft',async()=>{
  const ui=await screen();
  await ui.act('pattern-review');
  assert.equal(ui.calls.length,1);
  assert.deepEqual(ui.calls[0].body,{json:source});
  assert.match(ui.report.innerHTML,/News &lt;weekly&gt;/);
  assert.match(ui.report.innerHTML,/&lt;p&gt;Example/);
  assert.doesNotMatch(ui.report.innerHTML,/<p>Example/);
  assert.ok(ui.report.focused);
  await ui.act('pattern-apply');
  assert.deepEqual(ui.calls[1].body,{json:source,apply:digest});
  assert.match(ui.report.innerHTML,/Draft created/);
  assert.match(ui.report.innerHTML,/Open pattern/);
  await ui.act('pattern-apply');
  assert.equal(ui.calls.length,2);
});

test('New selection discards approval and existing drafts cannot be imported twice',async()=>{
  const ui=await screen();
  await ui.act('pattern-review');
  ui.input.files=[new File([source],'different.json')];
  ui.input.dispatchEvent(new Event('change'));
  await ui.act('pattern-apply');
  assert.equal(ui.calls.length,1);
  assert.equal(ui.notice.className,'error');
  const duplicate=await screen({existing:true});
  await duplicate.act('pattern-review');
  assert.match(duplicate.report.innerHTML,/Already imported/);
  assert.doesNotMatch(duplicate.report.innerHTML,/Create draft/);
  await duplicate.act('pattern-apply');
  assert.equal(duplicate.calls.length,1);
});

test('Pattern exports pin the row version and retain only core JSON properties',async()=>{
  const ui=await screen();
  await ui.act('pattern-export:7');
  assert.equal(ui.calls[0].route,'blocks/7/wpr-pattern-export?version=3');
  assert.deepEqual(ui.downloads,[['blob:pattern','pattern-7.json']]);
  assert.equal(ui.blob().type,'application/json');
  assert.deepEqual(JSON.parse(await ui.blob().text()),pattern);
  assert.ok(ui.revoked());
});
