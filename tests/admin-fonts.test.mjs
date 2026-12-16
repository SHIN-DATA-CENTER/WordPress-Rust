import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {test} from 'node:test';
import {setImmediate as tick} from 'node:timers/promises';
import {Script} from 'node:vm';
const source=new Script(readFileSync(new URL('../assets/admin.js',import.meta.url),'utf8'));
const base='/sites/news/wp-json/wp/v2/';
const font={name:'Inter',slug:'inter',fontFamily:'"Inter", sans-serif'};
const local={fontFamily:'Inter',fontWeight:'300 900',fontStyle:'normal',src:['http://example.test/sites/news/assets/native-fonts/inter-variable.woff2']};
const catalog={font_families:[{font_family_settings:{...font,fontFace:[local]}}]};
const language={'Manage local fonts':'ローカルフォントを管理','Font library':'フォントライブラリ','Body font':'本文のフォント',
  'Fonts applied.':'フォントを適用しました。','The font library changed. Reopen it before trying again.':'再読み込みしてください。'};

async function open({partial=false,stale=false,unavailable=false}={}){
  const notice={},writes=[],reads=[],questions=[];
  let accepted=false,version=partial?1:0,installed=partial,normal=false,body=0,heading=0;
  const pick={body:{value:'0'},heading:{value:'0'}};
  const slot={hidden:true,focuses:0,focus(){this.focuses++;},querySelector(key){return key.includes('body')?pick.body:pick.heading;},
    set innerHTML(value){this.html=value;pick.body.value=String(body);pick.heading.value=String(heading);}};
  const panel={lang:'ja',setAttribute(key,value){this[key]=value;},querySelector(key){return key==='#native-fonts'?slot:null;}};
  const document={body:{dataset:{root:'/sites/news',page:'themes',nonce:'in-memory',role:'administrator',themesCatalog:JSON.stringify(language)}},
    querySelector:key=>key==='#panel'?panel:notice};
  const out=data=>({ok:true,headers:{get:()=>null},json:async()=>data});
  const fetch=async(url,request)=>{
    assert.ok(url.startsWith(base));
    assert.equal(request.headers['X-WP-Nonce'],'in-memory');
    const route=url.slice(base.length);
    if(request.method==='GET'){
      reads.push(route);
      if(route==='themes')return out([]);
      if(route.startsWith('settings?'))return out(unavailable?{}:{wpr_body_font:body,wpr_heading_font:heading,wpr_fonts_version:version});
      if(route==='font-collections/bundled')return out(catalog);
      if(route==='font-families?_embed=font_faces&per_page=100'){
        const item={id:1,font_family_settings:font,wpr_fonts_version:version};
        if(normal)item._embedded={font_faces:[{font_face_settings:local}]};
        return out(installed?[item]:[]);
      }
      throw new Error('unexpected route');
    }
    const data=request.body?JSON.parse(request.body):null;
    writes.push({route,method:request.method,data});
    if(stale)return {ok:false,status:409,json:async()=>({message:'library changed'})};
    if(request.method==='DELETE'){
      assert.equal(route,'font-families/1?force=true&wpr_fonts_version='+version);
      installed=false;normal=false;version++;
    }else{
      assert.equal(data.wpr_fonts_version,version);
      if(route==='font-families'){
        installed=true;normal=true;version+=2;
      }else if(route==='font-families/1/font-faces'){
        normal=true;version++;
      }else if(route==='settings'){
        body=data.wpr_body_font;heading=data.wpr_heading_font;version++;
      }else throw new Error('unexpected request');
    }
    return out({});
  };
  source.runInNewContext({document,location:{search:''},fetch,URLSearchParams,File:class{},FormData:class{},
    confirm:message=>{questions.push(message);return accepted;}});
  await tick();
  return {panel,slot,notice,reads,writes,pick,questions,allow(){accepted=true;},
    click(action){panel.onclick({target:{closest:()=>({dataset:{action}})}});}};
}

test('font library is lazy, double clicks are suppressed and activation requires a separate selection',async()=>{
  const m=await open();
  assert.deepEqual(m.reads,['themes']);
  assert.match(m.panel.innerHTML,/ローカルフォントを管理/);
  m.click('font-open');await tick();
  assert.equal(m.slot.hidden,false);
  assert.match(m.slot.html,/フォントライブラリ/);
  assert.match(m.slot.html,/本文のフォント/);
  assert.match(m.slot.html,/\/sites\/news\/assets\/native-fonts\/inter-LICENSE\.txt/);
  assert.doesNotMatch(m.slot.html,/https?:/);
  assert.deepEqual(m.writes,[]);
  m.click('font-install:inter');m.click('font-install:inter');await tick();
  assert.deepEqual(m.writes,[{route:'font-families',method:'POST',data:{
    font_family_settings:JSON.stringify(font),wpr_install_faces:true,wpr_fonts_version:0}}]);
  assert.match(m.slot.html,/font-remove:inter/);
  m.pick.body.value='1';
  m.click('font-remove:inter');await tick();
  assert.equal(m.questions.length,0);
  assert.equal(m.writes.length,1);
  m.click('font-apply');m.click('font-apply');await tick();
  assert.equal(m.writes.length,2);
  assert.deepEqual(m.writes[1].data,{wpr_body_font:1,wpr_heading_font:0,wpr_fonts_version:2});
  assert.equal(m.notice.textContent,'フォントを適用しました。');
  assert.match(m.slot.html,/In use/);
  assert.doesNotMatch(m.slot.html,/font-remove:inter/);
  m.click('font-remove:inter');await tick();
  assert.equal(m.writes.length,2);
  m.pick.body.value='0';m.click('font-apply');await tick();
  m.click('font-remove:inter');await tick();
  assert.equal(m.questions.length,1);
  assert.equal(m.writes.length,3);
  m.allow();m.click('font-remove:inter');await tick();
  assert.deepEqual(m.writes[3],{route:'font-families/1?force=true&wpr_fonts_version=4',method:'DELETE',data:null});
  assert.match(m.slot.html,/font-install:inter/);
  assert.equal(m.panel['aria-busy'],'false');
});

test('an incomplete family can be finished but cannot be selected without the normal face',async()=>{
  const m=await open({partial:true});
  m.click('font-open');await tick();
  assert.match(m.slot.html,/font-face:inter/);
  assert.doesNotMatch(m.slot.html,/<option value="1"/);
  m.click('font-face:inter');await tick();
  assert.deepEqual(m.writes[0],{route:'font-families/1/font-faces',method:'POST',data:{
    font_face_settings:JSON.stringify(local),wpr_fonts_version:1}});
  assert.match(m.slot.html,/<option value="1"/);
});

test('disabled routes are not probed and a stale operation requires a deliberate reload',async()=>{
  const blocked=await open({unavailable:true});
  blocked.click('font-open');await tick();
  assert.equal(blocked.reads.length,2);
  assert.match(blocked.slot.textContent,/not available/);
  const m=await open({stale:true});
  m.click('font-open');await tick();
  m.click('font-install:inter');await tick();
  assert.equal(m.slot.hidden,true);
  assert.equal(m.notice.textContent,'再読み込みしてください。');
  m.click('font-install:inter');await tick();
  assert.equal(m.writes.length,1);
  m.click('font-open');await tick();
  assert.equal(m.slot.hidden,false);
  assert.equal(m.writes.length,1);
});
