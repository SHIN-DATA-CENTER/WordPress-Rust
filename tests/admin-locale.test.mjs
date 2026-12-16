import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { setImmediate as flush } from 'node:timers/promises';
import { Script } from 'node:vm';

const script = new Script(readFileSync(new URL('../assets/admin.js', import.meta.url),'utf8'));
const catalog = {
  'Default post format':'既定の投稿フォーマット','Emoticons':'顔文字',
  'Image sizes':'画像サイズ','Thumbnail':'サムネイル','Width':'幅','Height':'高さ',
  'Thumbnail crop':'サムネイルの切り抜き','Fit inside':'縦横比を維持する',
  Settings:'一般設定', 'Site language':'サイトの言語', 'Settings saved.':'設定を保存しました。',
  'Who may comment':'コメントできるユーザー','Logged-in users only':'ログイン済みのユーザーのみ',
  'Save changes':'変更を保存', 'Sidebar pattern ID':'サイドバーのパターン ID', 'No sidebar pattern':'パターンなし'
};
async function settings(lang, next, ok=true, nav=null) {
  const notice={}, writes=[];
  const form=Object.assign(new EventTarget(),{dataset:{}});
  const panel={lang,querySelector:()=>form,setAttribute(){}};
  const location={search:'',reloads:0,reload(){this.reloads++;}};
  const document={
    body:{dataset:{page:'settings',role:'administrator',root:'/test',nonce:'test',
      ...(lang==='ja' && {settingsCatalog:JSON.stringify(catalog)})}},
    querySelector:sel=>sel==='#panel' ? panel : notice
  };
  class FormData extends Map { constructor(){super([['language',next]]);if(nav!==null)this.set('primary_navigation',nav);} }
  async function fetch(url,request) {
    const route=url.slice('/test/wp-json/wp/v2/'.length);
    assert.ok(route==='settings' || route.startsWith('menus?') || route.startsWith('navigation?') || route.startsWith('media?') || route.startsWith('blocks?'));
    if(request.method==='POST') writes.push(JSON.parse(request.body));
    const success=request.method==='GET' || ok;
    return {
      ok:success,
      headers:{get:()=>null},
      json:async()=>success ? route==='settings' ? {language:lang==='ja' ? 'ja' : 'en_US',classic_primary:78,site_logo:212, site_icon:11,sidebar_pattern:212,thumbnail_size_w:172,thumbnail_size_h:0,thumbnail_crop:false,comment_page_mode:'threads',comment_order:'desc',default_comments_page:'newest',comment_registration:true,close_comments_for_old_posts:true,close_comments_days_old:30}
      : route.startsWith('menus?') ? [{id:78,name:'Docs & <Team>'},{id:82,name:'More'}]
      : route.startsWith('blocks?') ? [{id:73,title:{rendered:'Events &amp; &lt;music&gt;'}}]
      : route.startsWith('media?') ? [
        {id:10,title:{rendered:'Wide &amp; &lt;bright&gt;'},media_details:{width:900,height:350}},
        {id:11,title:{rendered:'Square'},media_details:{width:512,height:512}},
        {id:12,title:{rendered:'Small'},media_details:{width:32,height:32}}
      ] : []
        : {message:'Unsupported setting.'}
    };
  }
  script.runInNewContext({document,location,fetch,URLSearchParams,File:class {},FormData});
  await flush();
  const save=async()=>{form.dispatchEvent(new Event('submit',{cancelable:true}));await flush();};
  return {panel,save,location,notice,writes};
}

test('renders selected language aside from untranslated fallback and saved field values',async()=>{
  const {panel,notice,writes,save,location}=await settings('ja','ja');
  assert.match(panel.innerHTML,/<h1>一般設定<\/h1>/);
  assert.match(panel.innerHTML,/<label>既定の投稿フォーマット<select name="default_post_format">/);
  assert.match(panel.innerHTML,/<label>顔文字<select name="use_smilies">/);
  assert.match(panel.innerHTML,/<summary>画像サイズ<\/summary>/);
  assert.match(panel.innerHTML,/<label>サムネイル · 幅<input [^>]*name="thumbnail_size_w"[^>]*value="172"/);
  assert.match(panel.innerHTML,/<label>サムネイル · 高さ<input [^>]*name="thumbnail_size_h"[^>]*value="0"/);
  assert.match(panel.innerHTML,/<label>サムネイルの切り抜き<select name="thumbnail_crop">\s*<option value="true" >[^<]*<\/option><option value="false" selected>縦横比を維持する/);
  assert.match(panel.innerHTML,/<label>サイトの言語<select name="language">/);
  assert.match(panel.innerHTML,/<option value="ja" selected>日本語/);
  assert.match(panel.innerHTML,/<label>Site title<input/);
  assert.match(panel.innerHTML,/<button>変更を保存<\/button>/);
  await save();
  assert.deepEqual(writes,[{language:'ja'}]);
  assert.equal(notice.textContent,'設定を保存しました。');
  assert.equal(notice.lang,'ja');
  assert.equal(location.reloads,0);
});

test('discussion settings keep the effective age and sign-in selections in either locale',async()=>{
  for(const [lang,next] of [['en','en_US'],['ja','ja']]){
    const {panel}=await settings(lang,next);
    assert.match(panel.innerHTML,/<select name="comment_registration">[^<]*<option value="false" >[^<]*<\/option><option value="true" selected>/);
    assert.match(panel.innerHTML,/<select name="close_comments_for_old_posts">[^<]*<option value="false" >[^<]*<\/option><option value="true" selected>/);
    assert.match(panel.innerHTML,/<input name="close_comments_days_old" type="number" value="30" min="0" max="36500" required>/);
    for (const [name,value] of [['comment_page_mode','threads'],['comment_order','desc'],['default_comments_page','newest']]){
      const field=panel.innerHTML.split('<select name="'+name+'">')[1].split('</select>')[0];
      assert.ok(field.includes('<option value="'+value+'" selected>'));
    }
    assert.ok(panel.innerHTML.includes(lang==='ja'?'コメントできるユーザー':'Who may comment'));
    assert.ok(panel.innerHTML.includes(lang==='ja'?'ログイン済みのユーザーのみ':'Logged-in users only'));
  }
});

test('classic settings keep an unchanged choice out of writes and distinguish block IDs',async()=>{
  for(const [choice,expected] of [
    ['classic:78',{}],['classic:82',{classic_primary:82,primary_navigation:0}],
    ['0',{classic_primary:0,primary_navigation:'0'}],['78',{classic_primary:0,primary_navigation:'78'}]
  ]){
    const {panel,save,writes}=await settings('en','en_US',true,choice);
    assert.match(panel.innerHTML,/value="classic:78" selected/);
    assert.match(panel.innerHTML,/Classic menu · Docs &amp; &lt;Team&gt;/);
    await save();
    assert.deepEqual(writes,[{language:'en_US',...expected}]);
  }
});

test('reloads shell only when a language change has saved successfully',async()=>{
  for(const [lang,next] of [['en','ja'],['ja','en_US']]){
    const {panel,save,writes,location}=await settings(lang,next);
    if(lang==='en') assert.match(panel.innerHTML,/<h1>Settings<\/h1>/);
    await save();
    assert.deepEqual(writes,[{language:next}]);
    assert.equal(location.reloads,1);
  }
  const invalid=await settings('ja','wrong',false);
  await invalid.save();
  assert.equal(invalid.notice.textContent,'Unsupported setting.');
  assert.equal(invalid.notice.lang,'en');
  assert.equal(invalid.location.reloads,0);
});

test('sidebar setting keeps selections outside the suggestion list and escapes translated labels',async()=>{
  const {panel}=await settings('ja','ja');
  assert.match(panel.innerHTML,/サイドバーのパターン ID<input name="sidebar_pattern" type="number" value="212"/);
  const choices=panel.innerHTML.split('<datalist id="sidebar-patterns">')[1].split('</datalist>')[0];
  assert.match(choices,/value="0"[^>]*>パターンなし</);
  assert.match(choices,/value="73"[^>]*>Events &amp; &lt;music&gt;</);
  assert.match(panel.innerHTML,/aria-describedby="sidebar-help"/);
});

test('site identity preserves older image IDs and limits icon suggestions to eligible images',async()=>{
  const {panel}=await settings('en','en_US');
  assert.match(panel.innerHTML,/name="site_logo" type="number" value="212"/);
  assert.match(panel.innerHTML,/name="site_icon" type="number" value="11"/);
  const choices=key=>panel.innerHTML.split('<datalist id="'+key+'-choices">')[1].split('</datalist>')[0];
  assert.match(choices('site_logo'),/Wide &amp; &lt;bright&gt;/);
  assert.match(choices('site_logo'),/Small/);
  assert.match(choices('site_icon'),/Square/);
  assert.doesNotMatch(choices('site_icon'),/Wide|Small/);
  assert.match(panel.innerHTML,/href="\/test\/wp-admin\/upload\.php\?media_type=image"/);
});

async function userPanel(view, next, ok=true) {
  const notice={},writes=[];
  const profile=Object.assign(new EventTarget(),{dataset:{}});
  const other=Object.assign(new EventTarget(),{dataset:{}});
  const panel={lang:'ja',querySelector:sel=>sel==='#profile'?profile:other,setAttribute(){}};
  const location={search:'',reloads:0,reload(){this.reloads++;}};
  const dictionary={
    profile:{'My profile':'プロフィール',Language:'管理画面の言語','Site default':'サイトのデフォルト','Profile saved.':'保存済み','Application passwords':'アプリケーションパスワード'},
    dashboard:{Overview:'ダッシュボード','Recently published':'最近公開した投稿','Published posts':'公開済みの投稿'},
    users:{Users:'ユーザー',Role:'権限グループ',editor:'編集者'}
  };
  const document={
    body:{dataset:{page:view,role:'administrator',root:'/test',nonce:'fixture',
      [view+'Catalog']:JSON.stringify(dictionary[view])}},
    querySelector:sel=>sel==='#panel'?panel:notice
  };
  class FormData extends Map { constructor(){super([['locale',next],['nickname','りん'],['password','']]);} }
  async function fetch(url,request){
    const route=url.slice('/test/wp-json/wp/v2/'.length);
    if(request.method==='POST') writes.push({route,body:JSON.parse(request.body)});
    const success=request.method==='GET'||ok;
    return {ok:success,headers:{get:()=>null},json:async()=>!success ? {message:'Invalid profile.'} :
      route==='users/me?context=edit'?{locale:'ja',wpr_locale_preference:'',name:'Byline',first_name:'A & B',last_name:'Last',nickname:'りん'}:
      route.startsWith('users?')?[{id:2,name:'Ann',email:'ann@example.test',roles:['editor']}]:
      route.startsWith('posts?')?[{title:{rendered:'Not translated'},date:'2026-10-18',link:'/story/'}]:[]};
  }
  script.runInNewContext({document,location,fetch,URLSearchParams,File:class {},FormData});
  await flush();
  const save=async()=>{profile.dispatchEvent(new Event('submit',{cancelable:true}));await flush();};
  return {panel,location,writes,notice,save};
}

test('profile distinguishes a site default from an explicit matching locale and reloads only after successful changes',async()=>{
  for (const [choice,ok,reloads] of [['',true,0],['ja',true,1],['en_US',true,1],['en_US',false,0]]){
    const {panel,location,writes,notice,save}=await userPanel('profile',choice,ok);
    assert.match(panel.innerHTML,/管理画面の言語<select name="locale">[\s\S]*value="" selected>サイトのデフォルト/);
    assert.match(panel.innerHTML,/value="A &amp; B"/);
    assert.match(panel.innerHTML,/<h2>アプリケーションパスワード<\/h2>/);
    await save();
    assert.equal(location.reloads,reloads);
    assert.deepEqual(writes,[{route:'users/me',body:{locale:choice,nickname:'りん'}}]);
    if(!ok){assert.equal(notice.textContent,'Invalid profile.');assert.equal(notice.lang,'en');}
    if(ok&&!choice){assert.equal(notice.textContent,'保存済み');assert.equal(notice.lang,'ja');}
  }
});

test('dashboard and users use their own dictionaries without translating titles or role values',async()=>{
  const dashboard=await userPanel('dashboard');
  assert.match(dashboard.panel.innerHTML,/ダッシュボード/);
  assert.match(dashboard.panel.innerHTML,/最近公開した投稿/);
  assert.match(dashboard.panel.innerHTML,/Not translated/);
  const users=await userPanel('users');
  assert.match(users.panel.innerHTML,/権限グループ/);
  assert.match(users.panel.innerHTML,/value="editor" >編集者/);
  assert.doesNotMatch(users.panel.innerHTML,/value="編集者"/);
  assert.deepEqual(users.writes,[]);
});
