import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { setImmediate as flush } from 'node:timers/promises';
import { Script } from 'node:vm';

const script = new Script(readFileSync(new URL('../assets/admin.js', import.meta.url),'utf8'));
const catalog = {
  Settings:'一般設定', 'Site language':'サイトの言語', 'Settings saved.':'設定を保存しました。',
  'Save changes':'変更を保存'
};
async function settings(lang, next, ok=true) {
  const notice={}, writes=[];
  const form=Object.assign(new EventTarget(),{dataset:{}});
  const panel={lang,querySelector:()=>form,setAttribute(){}};
  const location={search:'',reloads:0,reload(){this.reloads++;}};
  const document={
    body:{dataset:{page:'settings',role:'administrator',root:'/test',nonce:'test',
      ...(lang==='ja' && {settingsCatalog:JSON.stringify(catalog)})}},
    querySelector:sel=>sel==='#panel' ? panel : notice
  };
  class FormData extends Map { constructor(){super([['language',next]]);} }
  async function fetch(url,request) {
    const route=url.slice('/test/wp-json/wp/v2/'.length);
    assert.ok(route==='settings' || route.startsWith('navigation?') || route.startsWith('media?'));
    if(request.method==='POST') writes.push(JSON.parse(request.body));
    const success=request.method==='GET' || ok;
    return {
      ok:success,
      headers:{get:()=>null},
      json:async()=>success ? route==='settings' ? {language:lang==='ja' ? 'ja' : 'en_US',site_logo:212, site_icon:11}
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
