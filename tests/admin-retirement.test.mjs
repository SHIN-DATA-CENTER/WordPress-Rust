// Synthetic controls and REST responses only. No live site or browser.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { setImmediate as tick } from 'node:timers/promises';
import test from 'node:test';
import { Script } from 'node:vm';
const admin=new Script(readFileSync(new URL('../assets/admin.js',import.meta.url),'utf8'));
const prefix='/sites/news/wp-json/wp/v2/users/2';
const digest='3'.repeat(64);

async function mount({role='administrator',id=2,privateWork=true,delay=false,conflict=false,local=true}={}){
  let approved=false,late,review,remove;
  const calls=[],questions=[],notice={};
  const form=()=>Object.assign(new EventTarget(),{dataset:{}});
  const owner=Object.assign(new EventTarget(),{value:'1'});
  const summary={
    set innerHTML(raw){this.markup=raw;remove=raw.includes('id="confirm-removal"')?form():null;}
  };
  const panel={setAttribute(){},set innerHTML(raw){this.markup=raw;review=form();},
    querySelector(key){
      if(key==='#review-removal')return review;
      if(key==='#confirm-removal')return remove;
      if(key==='[data-summary]')return summary;
      if(key==='[name="reassign"]')return owner;
    }};
  const document={body:{dataset:{page:'users',root:'/sites/news',role,nonce:'synthetic',currentUser:'1'}},
    querySelector:sel=>sel==='#panel'?panel:notice};
  const fetch=async(url,req)=>{
    assert.ok(url.startsWith(prefix+'?'));
    assert.equal(req.headers['X-WP-Nonce'],'synthetic');
    const q=new URLSearchParams(url.slice(prefix.length+1));
    calls.push({method:req.method,q});
    const ok=data=>({ok:true,json:async()=>data,headers:{get:()=>null}});
    if(req.method==='DELETE'){
      if(conflict)return {ok:false,status:409,json:async()=>({message:'Changed after review.'})};
      return ok({deleted:true});
    }
    if(q.has('wpr_reassign')){
      if(delay)await new Promise(resolve=>{late=resolve;});
      return ok({wpr_reassignment:{from:2,username:'retiring',to:1,assignee:'admin',role:'administrator',
        content:2,nonpublic_or_protected:1,revisions:1,private_autosaves:privateWork?3:0,
        private_templates:0,retained_comments:0,former_paths:1,plan_sha256:digest}});
    }
    return ok({id:2,username:'retiring',wpr_account_kind:local?'local':'imported_author'});
  };
  class FormData{
    constructor(target){this.target=target;}
    *[Symbol.iterator](){yield* Object.entries(this.target.data);}
  }
  admin.runInNewContext({document,URLSearchParams,location:{search:'?remove='+id},FormData,File:class{},
    fetch,confirm:message=>{questions.push(message);return approved;}},{timeout:1500,contextCodeGeneration:{strings:false,wasm:false}});
  await tick();
  const submit=async(target,data)=>{
    target.data=data;target.dispatchEvent(new Event('submit',{cancelable:true}));await tick();
  };
  return {notice,summary,panel,owner,questions,calls,review:()=>submit(review,{reassign:owner.value}),
    confirm:(data={username:'retiring',discard:'yes'})=>submit(remove,data),
    agree:()=>{approved=true;},release:()=>late(),deletes:()=>calls.filter(v=>v.method==='DELETE')};
}
test('removal requires a review, exact target name, disposal acknowledgement and final confirmation',async()=>{
  const ui=await mount();await ui.review();
  assert.match(ui.summary.markup,/name="discard"/);
  await ui.confirm({username:'other',discard:'yes'});
  await ui.confirm({username:'retiring'});
  assert.equal(ui.questions.length,0);
  await ui.confirm();
  assert.equal(ui.questions.length,1);
  assert.equal(ui.deletes().length,0);
  ui.agree();await ui.confirm();
  assert.equal(ui.deletes().length,1);
  const q=ui.deletes()[0].q;
  assert.equal(q.get('force'),'true');
  assert.equal(q.get('wpr_review'),digest);
  assert.equal(q.get('reassign'),'1');
  assert.equal(q.get('wpr_discard_private'),'true');
  assert.match(ui.notice.textContent,/reassigned/);
});
test('changing the new owner invalidates in-flight plans and conflicts require a fresh review',async()=>{
  const pending=await mount({delay:true});await pending.review();
  pending.owner.value='7';pending.owner.dispatchEvent(new Event('input'));
  pending.release();await tick();
  assert.equal(pending.summary.markup,'');
  const stale=await mount({privateWork:false,conflict:true});await stale.review();
  assert.doesNotMatch(stale.summary.markup,/name="discard"/);
  stale.agree();await stale.confirm({username:'retiring'});
  assert.equal(stale.deletes()[0].q.has('wpr_discard_private'),false);
  assert.equal(stale.summary.markup,'');
  assert.equal(stale.owner.disabled,false);
  assert.match(stale.notice.textContent,/Changed/);
});
test('editors, self and imported bylines cannot proceed to reassignment',async()=>{
  for(const opts of [{role:'editor'},{id:1},{local:false}]){
    const ui=await mount(opts);
    assert.equal(ui.panel.markup,undefined);assert.equal(ui.deletes().length,0);
  }
});
