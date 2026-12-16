import { strict as assert } from 'node:assert';
import { readFileSync } from 'node:fs';
import { setImmediate as tick } from 'node:timers/promises';
import { test } from 'node:test';
import { Script } from 'node:vm';

const source=new Script(readFileSync(new URL('../assets/admin.js',import.meta.url),'utf8'));
const first='a'.repeat(64),second='b'.repeat(64);
const info=(revision,version)=>({name:'Notes <&>',version,revision,
  browser_script:{sha256:'c'.repeat(64)},stylesheet:{sha256:'d'.repeat(64)},
  templates:5,parts:1,assets:1,patterns:3,placeholders:2});
async function mount({active=false,mismatch=false,invalid=false,role='administrator',stale=false,failedRefresh=false}={}){
  const api='/sites/journal/wp-json/wp/v2/';
  const writes=[],questions=[],reads=[];
  let ok=true,visits=0,focused=0;
  const slot={hidden:true,focus(){focused++;}};
  const panel={lang:'ja',setAttribute(key,val){this[key]=val;},querySelector(key){return key==='#revisions-fieldnotes'?slot:null;}};
  const notice={};
  const document={body:{dataset:{role,root:'/sites/journal',page:'themes',nonce:'example',themesCatalog:JSON.stringify({
    'Review versions':'バージョンを確認','Previous build restored.':'復元しました。','Appearance updated.':'更新しました。',
    'Theme changed. Reload and review again.':'再読み込みしてください。'
  })}},querySelector:key=>key==='#panel'?panel:notice};
  const fetch=async(url,request)=>{
    assert.ok(url.startsWith(api));
    const route=url.slice(api.length);
    const nonce=request.headers['X-WP-Nonce'];
    const out=data=>({ok:true,headers:{get:()=>null},json:async()=>data});
    if(request.method==='GET'){
      reads.push(route);
      if(route==='themes'){
        visits++;
        if(failedRefresh&&visits>1)throw new Error('Simulated refresh error');
        return out([
          {name:{raw:'Paper'},description:{raw:'Built in'},author:{raw:'Default'},version:'1.0',stylesheet:'paper',wpr_builtin:true,status:active?'inactive':'active'},
          {name:{raw:'Notes <&>'},description:{raw:'Updates'},author:{raw:'Team'},version:'2.0',stylesheet:'fieldnotes',wpr_builtin:false,wpr_revision:second,status:active?'active':'inactive'}
        ]);
      }
      assert.equal(route,'themes/fieldnotes/wpr-revisions');
      return out({active,stylesheet:'fieldnotes',invalid_previous:invalid,
        current:info(mismatch?first:second,'2.0'),previous:info(first,'1.0')});
    }
    writes.push({route,method:request.method,nonce,body:JSON.parse(request.body)});
    if(stale)return {ok:false,status:409,json:async()=>({message:'conflict'})};
    return out({});
  };
  source.runInNewContext({document,location:{search:''},URLSearchParams,File:class{},FormData:class{},fetch,
    confirm(message){questions.push(message);return ok;}});
  await tick();
  return {panel,slot,notice,writes,reads,questions,focuses:()=>focused,accept(value){ok=value;},
    click(action){panel.onclick({target:{closest:()=>({dataset:{action}})}});}};
}

test('Appearance pins activation to the shown package and previous selection, including built-ins',async()=>{
  const m=await mount();
  assert.match(m.panel.innerHTML,/バージョンを確認/);
  assert.ok(!m.panel.innerHTML.includes('inspect:paper'));
  assert.match(m.panel.innerHTML,/Notes &lt;&amp;&gt;/);
  m.click('activate:fieldnotes');m.click('activate:fieldnotes');await tick();
  assert.deepEqual(m.writes,[{method:'POST',route:'settings',nonce:'example',body:{
    theme:'fieldnotes',theme_expected_active:'paper',theme_revision:second}}]);
  assert.equal(m.notice.textContent,'更新しました。');
  const old=await mount({active:true});
  old.click('activate:paper');await tick();
  assert.deepEqual(old.writes[0].body,{theme:'paper',theme_expected_active:'fieldnotes'});
  const denied=await mount({role:'editor'});
  assert.equal(denied.panel.onclick,undefined);
  assert.deepEqual(denied.reads,[]);
});

test('A live package swap needs a visible review, explicit consent and both digests; repeats are suppressed',async()=>{
  const m=await mount({active:true});
  m.click('restore:fieldnotes');await tick();
  assert.equal(m.writes.length,0);
  m.click('inspect:fieldnotes');await tick();
  assert.equal(m.focuses(),1);
  assert.equal(m.slot.hidden,false);
  for(const key of [first,second,'c'.repeat(64),'d'.repeat(64),'Notes &lt;&amp;&gt;','3 / 2','Restore previous build']){
    assert.ok(m.slot.innerHTML.includes(key),key);
  }
  assert.ok(!m.slot.innerHTML.includes('Notes <&>'));
  m.accept(false);m.click('restore:fieldnotes');await tick();
  assert.match(m.questions[0],/live site now/);
  assert.equal(m.writes.length,0);
  m.accept(true);m.click('restore:fieldnotes');m.click('restore:fieldnotes');await tick();
  assert.deepEqual(m.writes,[{method:'POST',route:'themes/fieldnotes/wpr-rollback',nonce:'example',
    body:{revision:second,restore_revision:first,active:true}}]);
  assert.equal(m.notice.textContent,'復元しました。');
  assert.equal(m.panel['aria-busy'],'false');
});

test('Changed packages, damaged recovery slots and a concurrent switch all require fresh review',async()=>{
  const mismatch=await mount({mismatch:true});
  mismatch.click('inspect:fieldnotes');await tick();
  assert.equal(mismatch.slot.hidden,true);
  assert.equal(mismatch.notice.textContent,'再読み込みしてください。');
  mismatch.click('restore:fieldnotes');await tick();
  assert.equal(mismatch.writes.length,0);
  const broken=await mount({invalid:true});
  broken.click('inspect:fieldnotes');await tick();
  assert.match(broken.slot.innerHTML,/could not be verified/);
  assert.doesNotMatch(broken.slot.innerHTML,/restore:fieldnotes/);
  broken.click('restore:fieldnotes');await tick();
  assert.equal(broken.writes.length,0);
  const m=await mount({stale:true});
  m.click('inspect:fieldnotes');await tick();
  m.click('restore:fieldnotes');await tick();
  assert.match(m.questions[0],/without activating/);
  assert.equal(m.writes[0].body.active,false);
  assert.equal(m.notice.textContent,'再読み込みしてください。');
  m.click('restore:fieldnotes');await tick();
  assert.equal(m.writes.length,1);
});

test('A successful write followed by a failed refresh is not offered twice',async()=>{
  const m=await mount({failedRefresh:true});
  m.click('activate:fieldnotes');await tick();
  assert.match(m.notice.textContent,/Change saved/);
  assert.equal(m.panel.onclick,null);
  assert.equal(m.writes.length,1);
});
