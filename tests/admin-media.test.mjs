import { strict as assert } from 'node:assert';
import { readFileSync } from 'node:fs';
import { setImmediate as settle } from 'node:timers/promises';
import { test } from 'node:test';
import { Script } from 'node:vm';
const source=new Script(readFileSync(new URL('../assets/admin.js',import.meta.url),'utf8'));

async function library(conflict=false){
  const panel={setAttribute(){},querySelector(){return null;}};
  const notice={}, calls=[];
  const document={body:{dataset:{page:'media',role:'author',nonce:'local',root:'/sites/notes'}},
    querySelector:sel=>sel==='#panel'?panel:notice};
  const location={search:'?media_type=image&s=blue%20sky&paged=2',pathname:'/sites/notes/wp-admin/upload.php'};
  const photo={id:11,title:{raw:'Blue'},status:'inherit',media_type:'image',mime_type:'image/png',version:5,
    media_details:{width:601,height:201,filesize:128,sizes:{}},source_url:'/sites/notes/wp-content/uploads/blue.png',missing_image_sizes:['thumbnail','medium']};
  const items=[photo,{...photo,id:12,missing_image_sizes:[]},{...photo,id:13,status:'private',source_url:null}];
  async function fetch(path,req){
    calls.push({path,method:req.method,nonce:req.headers['X-WP-Nonce'],data:req.body&&JSON.parse(req.body)});
    if(req.method==='POST'){
      if(conflict) return {ok:false,status:409,json:async()=>({message:'Please refresh.'})};
      photo.missing_image_sizes=[];photo.version++;
    }
    return {ok:true,status:200,headers:{get:()=>3},json:async()=>req.method==='GET'?structuredClone(items):structuredClone(photo)};
  }
  source.runInNewContext({document,location,fetch,URLSearchParams,File:class {},FormData:class {}});
  await settle();
  return {panel,notice,calls,click:(action)=>panel.onclick({target:{closest:()=>({dataset:{action}})}})};
}
test('filtered library recovers exactly one selected image with the visible version and preserves search',async()=>{
  const {panel,notice,calls,click}=await library();
  assert.match(calls[0].path,/\/sites\/notes\/wp-json\/wp\/v2\/media\?/);
  assert.match(calls[0].path,/search=blue\+sky/);
  assert.match(panel.innerHTML,/name="s" type="search" value="blue sky"/);
  assert.match(panel.innerHTML,/data-action="repair:11"/);
  assert.doesNotMatch(panel.innerHTML,/data-action="repair:1[23]"/);
  assert.match(panel.innerHTML,/Missing image sizes: thumbnail, medium/);
  click('repair:12');click('repair:13');click('repair:11');click('repair:11');
  await settle();
  assert.equal(calls.length,3);
  assert.deepEqual(calls[1],{path:'/sites/notes/wp-json/wp/v2/media/11/post-process',method:'POST',nonce:'local',
    data:{action:'create-image-subsizes',version:5}});
  assert.equal(calls[0].path,calls[2].path);
  assert.doesNotMatch(panel.innerHTML,/data-action="repair:/);
  assert.match(notice.textContent,/Original unchanged/);
});
test('version conflict shows an error rather than claiming an image repair',async()=>{
  const {panel,notice,calls,click}=await library(true);
  click('repair:11');await settle();
  assert.equal(calls.length,2);
  assert.equal(notice.className,'error');
  assert.equal(notice.textContent,'Please refresh.');
  assert.match(panel.innerHTML,/data-action="repair:11"/);
});
