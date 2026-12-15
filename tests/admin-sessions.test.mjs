import { strict as assert } from 'node:assert';
import { readFileSync } from 'node:fs';
import { setImmediate as tick } from 'node:timers/promises';
import { test } from 'node:test';
import { Script } from 'node:vm';
const source=new Script(readFileSync(new URL('../assets/admin.js',import.meta.url),'utf8'));

async function mount(page,{failure=false}={}){
  const prefix='/sites/journal';
  const me={id:7,name:'Harbor',roles:[page==='users'?'administrator':'subscriber']};
  const target={id:9,name:'Editor & guest',roles:['editor']};
  const writes=[],questions=[];
  let accept=true;
  const list={},area={replaceChildren(){this.innerHTML='';}};
  const panel={lang:'ja',setAttribute(){},querySelector(key){return key==='#application-list'?list:key==='#one-time'?area:null;}},notice={};
  const document={body:{dataset:{page,role:me.roles[0],currentUser:String(me.id),root:prefix,nonce:'sample',
    [page+'Catalog']:JSON.stringify({'Sessions':'セッション','Log out everywhere else':'他からログアウト',
      'You are now logged out everywhere else.':'ログアウトしました。','Log out user':'ユーザーをログアウト'})}},
    querySelector:key=>key==='#panel'?panel:notice};
  const location={pathname:prefix+'/wp-admin/'+page+'.php',search:''};
  async function fetch(url,request){
    assert.ok(url.startsWith(prefix+'/'));
    const path=url.slice(prefix.length);
    const out=data=>({ok:true,json:async()=>data,headers:{get:()=>null}});
    if(request.method==='GET'){
      if(path.endsWith('/users/me?context=edit'))return out(me);
      if(path.endsWith('/users/me/application-passwords'))return out([{uuid:'app',name:'Local',created:'2026-12-14T11:30:00'}]);
      if(path.startsWith('/wp-json/wp/v2/users?context=edit'))return out([me,target]);
    }
    writes.push({path,method:request.method,body:request.body&&JSON.parse(request.body),nonce:request.headers['X-WP-Nonce']});
    if(failure)return {ok:false,json:async()=>({success:false})};
    if(request.method==='PATCH')return out({uuid:'app',name:JSON.parse(request.body).name,created:'2026-12-03T12:00:00',last_used:'2026-12-04T11:12:13'});
    return out({success:true,data:{kept_current:page==='profile'}});
  }
  source.runInNewContext({document,location,URLSearchParams,File:class {},FormData:class {},fetch,
    prompt(){return 'Renamed <API>';},confirm(text){questions.push(text);return accept;}});
  await tick();
  assert.equal(typeof panel.onclick,'function',notice.textContent);
  function click(action){panel.onclick({target:{closest:()=>({dataset:{action}})}});}
  return {panel,list,area,notice,writes,questions,click,allow(value){accept=value;}};
}

test('Profile ends only other browser sessions without submitting or re-rendering the user form',async()=>{
  const m=await mount('profile');
  assert.match(m.panel.innerHTML,/セッション/);
  assert.match(m.panel.innerHTML,/他からログアウト/);
  const html=m.panel.innerHTML;
  m.allow(false);
  m.click('logout');
  await tick();
  assert.equal(m.writes.length,0);
  m.allow(true);
  m.click('logout');
  m.click('logout');
  await tick();
  assert.deepEqual(m.writes,[{path:'/wp-admin/admin-ajax.php',method:'POST',body:{action:'destroy-sessions',user_id:7},nonce:'sample'}]);
  assert.equal(m.notice.textContent,'ログアウトしました。');
  assert.equal(m.notice.lang,'ja');
  assert.equal(m.panel.innerHTML,html);
  m.click('revoke:app');
  await tick();
  assert.equal(m.writes[1].path,'/wp-json/wp/v2/users/me/application-passwords/app');
  assert.equal(m.writes[1].method,'DELETE');
});

test('Administrator sees a separate confirmed action only for the other row',async()=>{
  const m=await mount('users');
  assert.match(m.panel.innerHTML,/data-action="logout:9"/);
  assert.doesNotMatch(m.panel.innerHTML,/data-action="logout:7"/);
  assert.match(m.panel.innerHTML,/ユーザーをログアウト/);
  m.click('logout:9');
  await tick();
  assert.ok(m.questions[0].includes('Editor & guest'));
  assert.deepEqual(m.writes,[{path:'/wp-admin/admin-ajax.php',method:'POST',body:{action:'destroy-sessions',user_id:9},nonce:'sample'}]);
  assert.equal(m.notice.className,'success');
});

test('Rejected session actions report an error, preserve form data and allow a retry',async()=>{
  const m=await mount('profile',{failure:true});
  const old=m.panel.innerHTML;
  m.click('logout');
  await tick();
  assert.equal(m.notice.className,'error');
  assert.match(m.notice.textContent,/Could not end sessions/);
  assert.equal(m.panel.innerHTML,old);
  m.click('logout');
  await tick();
  assert.equal(m.writes.length,2);
});

test('Application labels and revoke-all are separate from session logout and pending profile edits',async()=>{
  const m=await mount('profile');
  const html=m.panel.innerHTML;
  assert.match(m.list.innerHTML,/Never/);
  m.click('rename:app');
  await tick();
  assert.deepEqual(m.writes[0],{path:'/wp-json/wp/v2/users/me/application-passwords/app',method:'PATCH',body:{name:'Renamed <API>'},nonce:'sample'});
  assert.match(m.list.innerHTML,/Renamed &lt;API&gt;/);
  assert.match(m.list.innerHTML,/2026-12-04 11:12/);
  m.allow(false);
  m.click('revoke-all');
  await tick();
  assert.equal(m.writes.length,1);
  m.allow(true);
  m.click('revoke-all');
  m.click('revoke-all');
  await tick();
  assert.equal(m.writes.length,2);
  assert.equal(m.writes[1].method,'DELETE');
  assert.equal(m.writes[1].path,'/wp-json/wp/v2/users/me/application-passwords');
  assert.doesNotMatch(m.list.innerHTML,/Renamed|data-action="revoke-all"/);
  assert.equal(m.panel.innerHTML,html);
});
