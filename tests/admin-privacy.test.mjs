import { strict as assert } from 'node:assert';
import { readFileSync } from 'node:fs';
import { setImmediate as tick } from 'node:timers/promises';
import { test } from 'node:test';
import { Script } from 'node:vm';

const source = new Script(readFileSync(new URL('../assets/admin.js',import.meta.url),'utf8'));
const id='a'.repeat(64), root='/sites/library', path=root+'/wp-admin/privacy-requests.php';
async function mount({ linked=false }={}) {
  const region={innerHTML:'',setAttribute(k,v){this[k]=v;},focus(){this.focused=true;}};
  const key={innerHTML:'unrelated-key'},list={},notice={};
  const panel={lang:'ja',setAttribute(){},querySelector(k){return ({
    '#privacy-requests':region,'#application-list':list,'#one-time':key
  })[k]??null;}};
  const requests=[],prompts=[];
  const state={accept:true,fail:false,lost:false};
  const me={id:9,name:'Reader',roles:['subscriber'],wpr_account_kind:linked?'network_member':'local'};
  const document={body:{dataset:{page:'profile',role:'subscriber',currentUser:'9',root,nonce:'current',
    profileCatalog:JSON.stringify({'Privacy requests':'個人データに関する依頼','Confirm request':'依頼を確定'})}},
    querySelector:k=>k==='#panel'?panel:notice};
  const items=[],reply=data=>({ok:true,json:async()=>data,headers:{get:()=>null}});
  async function fetch(url,options){
    if(url.endsWith('/users/me?context=edit'))return reply(me);
    if(url.endsWith('/users/me/application-passwords'))return reply([]);
    assert.equal(url,path);
    assert.equal(options.headers['X-WP-Nonce'],'current');
    if(options.method==='GET'){
      if(state.fail)return {ok:false};
      return reply({requests:structuredClone(items)});
    }
    assert.equal(options.method,'POST');
    const change=JSON.parse(options.body);
    requests.push(change);
    if(change.operation==='request'){
      items.push({request_id:id,action:change.action,state:'pending',created_at:1700000000,expires_at:1700086400});
    }else{
      items[0].state=change.operation==='confirm'?'confirmed':'withdrawn';
    }
    if(state.lost)throw new Error('simulated loss after write');
    return reply(items[0]);
  }
  source.runInNewContext({document,location:{pathname:root+'/wp-admin/profile.php',search:''},
    URLSearchParams,File:class {},FormData:class {},fetch,confirm(text){prompts.push(text);return state.accept;}});
  await tick();
  assert.equal(typeof panel.onclick,'function',notice.textContent);
  function click(action){ panel.onclick({target:{closest:()=>({dataset:{action}})}}); }
  return {panel,key,region,items,state,requests,click,prompts};
}

test('profile creates, separately confirms and withdraws only the reviewed request',async()=>{
  const m=await mount();
  assert.match(m.panel.innerHTML,/個人データに関する依頼/);
  const original=m.panel.innerHTML;
  m.click('privacy-refresh');await tick();
  assert.match(m.region.innerHTML,/privacy-request:anonymize-comments/);
  m.click('privacy-request:anonymize-comments');m.click('privacy-request:anonymize-comments');await tick();
  assert.equal(m.requests.length,1);
  assert.match(m.region.innerHTML,/依頼を確定/);
  assert.equal(m.region.focused,true);
  assert.doesNotMatch(m.region.innerHTML,/privacy-request:anonymize-comments/);
  m.state.accept=false;m.click('privacy-confirm:'+id);await tick();
  assert.equal(m.requests.length,1);
  assert.match(m.prompts[0],/Comment text, dates, replies and metadata/);
  m.state.accept=true;m.click('privacy-confirm:'+id);await tick();
  assert.deepEqual(m.requests[1],{operation:'confirm',request_id:id,action:'anonymize-comments',retain_comment_text:true});
  assert.match(m.region.innerHTML,/Awaiting administrator review/);
  m.click('privacy-confirm:'+id);await tick();
  assert.equal(m.requests.length,2);
  m.click('privacy-withdraw:'+id);await tick();
  assert.deepEqual(m.requests[2],{operation:'withdraw',request_id:id,action:'anonymize-comments'});
  assert.match(m.region.innerHTML,/Withdrawn/);
  assert.equal(m.region['aria-busy'],'false');
  assert.equal(m.panel.innerHTML,original);
  assert.equal(m.key.innerHTML,'unrelated-key');
});

test('lost confirmation response does not send another request or clear form edits',async()=>{
  const m=await mount();
  m.click('privacy-refresh');await tick();
  m.click('privacy-request:export');await tick();
  m.state.lost=true;
  m.click('privacy-confirm:'+id);await tick();
  assert.deepEqual(m.requests[1],{operation:'confirm',request_id:id,action:'export'});
  assert.match(m.region.textContent,/Refresh/);
  m.click('privacy-confirm:'+id);await tick();
  assert.equal(m.requests.length,2);
  m.click('privacy-refresh');await tick();
  assert.match(m.region.innerHTML,/Awaiting administrator review/);
  m.items[0].state='expired';
  m.click('privacy-refresh');await tick();
  assert.doesNotMatch(m.region.innerHTML,/privacy-(withdraw|confirm)/);
  assert.equal(m.key.innerHTML,'unrelated-key');
});

test('linked identities have no local request control',async()=>{
  const m=await mount({linked:true});
  assert.doesNotMatch(m.panel.innerHTML,/privacy-requests|privacy-refresh/);
  m.click('privacy-request:export');await tick();
  assert.equal(m.requests.length,0);
});
