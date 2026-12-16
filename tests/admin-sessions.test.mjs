import { strict as assert } from 'node:assert';
import { readFileSync } from 'node:fs';
import { setImmediate as tick } from 'node:timers/promises';
import { test } from 'node:test';
import { Script } from 'node:vm';
const source=new Script(readFileSync(new URL('../assets/admin.js',import.meta.url),'utf8'));

async function mount(page,{failure=false,search='',kind='local',next='author',totalPages=1}={}){
  const prefix='/sites/journal';
  const me={id:7,name:'Harbor',roles:[page==='users'?'administrator':'subscriber']};
  if(page==='profile'&&kind==='network_member')me.wpr_account_kind=kind;
  const target={id:9,name:'Editor & guest',roles:['editor'],wpr_account_kind:kind};
  const writes=[],questions=[],reads=[];
  let accept=true;
  const list={},area={replaceChildren(){this.innerHTML='';}};
  const panel={lang:'ja',setAttribute(){},querySelector(key){return key==='[name="next-role-9"]'?{value:next}:key==='#application-list'?list:key==='#one-time'?area:null;}},notice={};
  const document={body:{dataset:{page,role:me.roles[0],currentUser:String(me.id),root:prefix,nonce:'sample',
    [page+'Catalog']:JSON.stringify({'Sessions':'セッション','Log out everywhere else':'他からログアウト',
      'You are now logged out everywhere else.':'ログアウトしました。','Log out user':'ユーザーをログアウト'})}},
    querySelector:key=>key==='#panel'?panel:notice};
  const location={pathname:prefix+'/wp-admin/'+page+'.php',search};
  async function fetch(url,request){
    assert.ok(url.startsWith(prefix+'/'));
    const path=url.slice(prefix.length);
    const out=data=>({ok:true,json:async()=>data,headers:{get:key=>key==='X-WP-TotalPages'?String(totalPages):null}});
    if(request.method==='GET'){
      reads.push(path);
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
  return {panel,list,area,notice,writes,questions,reads,click,allow(value){accept=value;}};
}

test('Linked site profiles can update their byline without loading or creating local credentials',async()=>{
  const profile=await mount('profile',{kind:'network_member'});
  assert.match(profile.panel.innerHTML,/name="nickname"/);
  assert.match(profile.panel.innerHTML,/primary site/);
  assert.doesNotMatch(profile.panel.innerHTML,/name="(?:email|password|current_password)"|id="new-key"/);
  assert.equal(profile.reads.some(path=>path.includes('application-passwords')),false);
  profile.click('logout');
  await tick();
  assert.equal(profile.writes[0].body.action,'destroy-sessions');
  const admin=await mount('users',{kind:'network_member'});
  assert.match(admin.panel.innerHTML,/Network member/);
  assert.doesNotMatch(admin.panel.innerHTML,/next-role-9|logout:9|remove=9/);
});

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

test('User search and role filters survive paging without widening the name search',async()=>{
  const m=await mount('users',{search:'?s=Caf%C3%A9%20%26%20%3Cnotes%3E&role=editor&orderby=registered_date&order=desc&paged=2',totalPages:4});
  const q=new URLSearchParams(m.reads[0].split('?')[1]);
  assert.equal(q.get('page'),'2');
  assert.equal(q.get('search'),'Café & <notes>');
  assert.equal(q.get('search_columns'),'id,username,name,slug');
  assert.equal(q.get('roles'),'editor');
  assert.equal(q.get('orderby'),'registered_date');
  assert.equal(q.get('order'),'desc');
  assert.ok(m.panel.innerHTML.includes('Café &amp; &lt;notes&gt;'));
  assert.ok(m.panel.innerHTML.includes('role=editor&amp;orderby=registered_date&amp;order=desc&amp;paged=3'));
  assert.ok(m.panel.innerHTML.includes('/sites/journal/wp-admin/users.php'));
  assert.doesNotMatch(m.panel.innerHTML,/data-action="role:7"/);
  assert.deepEqual(m.writes,[]);
});
test('A role change requires a known choice, confirmation and an unchanged prior role',async()=>{
  const m=await mount('users');
  m.allow(false);
  m.click('role:9');await tick();
  assert.equal(m.writes.length,0);
  assert.ok(m.questions[0].includes('Editor & guest (#9): editor → author'));
  m.allow(true);
  m.click('role:9');m.click('role:9');await tick();
  assert.deepEqual(m.writes,[{path:'/wp-json/wp/v2/users/9',method:'POST',body:{roles:['author'],wpr_expected_role:'editor'},nonce:'sample'}]);
  for(const next of ['editor','missing']){
    const unchanged=await mount('users',{next});
    unchanged.click('role:9');await tick();
    assert.deepEqual(unchanged.writes,[]);
    assert.deepEqual(unchanged.questions,[]);
  }
});
test('Imported bylines and network operators have no role or logout actions',async()=>{
  for (const kind of ['imported_author','network_operator']){
    const m=await mount('users',{kind});
    assert.doesNotMatch(m.panel.innerHTML,/data-action="(?:logout|role):9"/);
    assert.ok(m.panel.innerHTML.includes(kind==='imported_author'?'Imported byline only':'Network operator'));
    m.click('role:9');m.click('logout:9');await tick();
    assert.deepEqual(m.questions,[]);
    assert.deepEqual(m.writes,[]);
  }
});
