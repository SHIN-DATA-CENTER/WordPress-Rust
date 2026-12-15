import { strict as assert } from 'node:assert';
import { readFileSync } from 'node:fs';
import { setImmediate as tick } from 'node:timers/promises';
import { test } from 'node:test';
import { Script } from 'node:vm';
const source=new Script(readFileSync(new URL('../assets/admin.js',import.meta.url),'utf8'));
const version='a'.repeat(64),secondVersion='b'.repeat(64);

async function mount({role='editor',failed=false,refresh=false}={}){
  const rows=[
    {id:11,post:5,author_name:'Blue <Sky>',content:{raw:'A & B'},version,status:'approved',type:'comment',can_reply:true,date:'2026-06-01T01:02:03'},
    {id:12,post:5,author_name:'Second',content:{raw:'Pending'},version:secondVersion,status:'hold',type:'comment',can_reply:false,parent:11}
  ];
  const requests=[],prompts=[],locations=[];
  let consent=true;
  const notice={},boxes=rows.map(x=>({value:String(x.id),checked:false}));
  const form=()=>({dataset:{},addEventListener(name,handler){this[name]=handler;}});
  const area={value:'',focus(){this.focused=true;}};
  const part={querySelector:()=>area,replaceChildren(){this.innerHTML='';}};
  const nodes={'#comment-bulk':form(),'#comment-all':form(),'#comment-editor':part,'#comment-form':form()};
  const panel={setAttribute(){},querySelector:key=>nodes[key],querySelectorAll:()=>boxes};
  const document={body:{dataset:{page:'comments',role,root:'/sites/press',nonce:'local',
    commentsCatalog:JSON.stringify({Comments:'コメント','Quick Edit':'クイック編集','Changes saved.':'保存済み'})}},
    querySelector:key=>key==='#panel'?panel:notice};
  const location={pathname:'/sites/press/wp-admin/edit-comments.php',search:'?comment_status=all&comment_type=comment&p=5&s=blue+sky&paged=2',assign:path=>locations.push(path)};
  class FormData{
    constructor(node){this.node=node;}
    [Symbol.iterator](){return Object.entries(this.node.fields)[Symbol.iterator]();}
  }
  async function fetch(path,request){
    const method=request.method;
    requests.push({method,path,nonce:request.headers['X-WP-Nonce'],body:request.body&&JSON.parse(request.body)});
    if(failed&&method==='POST')return {ok:false,status:409,json:async()=>({message:'Reload first.'})};
    if(refresh&&method==='GET'&&requests.length>1)return {ok:false,status:400,json:async()=>({message:'No such page.'})};
    return {ok:true,status:200,headers:{get:key=>key==='X-WP-Total'?45:3},json:async()=>method==='GET'?structuredClone(rows):{}};
  }
  source.runInNewContext({document,location,URLSearchParams,fetch,FormData,File:class{},confirm:text=>{prompts.push(text);return consent;}});
  await tick();
  function submit(id,fields){const node=nodes[id];node.fields=fields;node.submit({currentTarget:node,preventDefault(){}});}
  function click(action){panel.onclick({target:{closest:()=>({dataset:{action}})}});}
  return {requests,prompts,panel,notice,part,boxes,area,locations,nodes,submit,click,consent:value=>{consent=value;}};
}

test('a filtered, translated moderator view requests no private email and quotes author text',async()=>{
  const {panel,requests}=await mount();
  const url=new URL(requests[0].path,'https://local.invalid');
  assert.equal(url.pathname,'/sites/press/wp-json/wp/v2/comments');
  for(const [key,value] of Object.entries({post:'5',type:'comment',search:'blue sky',page:'2',context:'edit'})){
    assert.equal(url.searchParams.get(key),value);
  }
  assert.doesNotMatch(url.searchParams.get('_fields'),/email/);
  assert.match(panel.innerHTML,/コメント \(45\)/);
  assert.match(panel.innerHTML,/クイック編集/);
  assert.match(panel.innerHTML,/Blue &lt;Sky&gt;/);
  assert.match(panel.innerHTML,/A &amp; B/);
  assert.match(panel.innerHTML,/reply:11/);
  assert.doesNotMatch(panel.innerHTML,/reply:12/);
  const denied=await mount({role:'author'});
  assert.equal(denied.requests.length,0);
});

test('bulk applies only reviewed rows, honors cancellation and suppresses repeated submit',async()=>{
  const ui=await mount();
  const send=()=>ui.submit('#comment-bulk',{action:'spam'});
  send();await tick();
  assert.equal(ui.requests.length,1);
  ui.nodes['#comment-all'].change({target:{checked:true}});
  assert.ok(ui.boxes.every(box=>box.checked));
  ui.boxes[0].checked=false;
  ui.consent(false);send();await tick();
  assert.equal(ui.requests.length,1);
  ui.consent(true);send();send();await tick();
  assert.equal(ui.requests.length,3);
  assert.deepEqual(ui.requests[1],{method:'POST',path:'/sites/press/wp-json/wp/v2/comments/moderate',nonce:'local',
    body:{status:'spam',items:[{id:12,version:secondVersion}]}});
  assert.equal(ui.requests[2].path,ui.requests[0].path);
  assert.equal(ui.notice.textContent,'保存済み');
  assert.equal(ui.notice.lang,'ja');
});

test('failed edit retains the draft and does not let a conflicting action silently discard it',async()=>{
  const ui=await mount({failed:true});
  ui.click('edit:11');
  assert.equal(ui.area.focused,true);
  assert.match(ui.part.innerHTML,/A &amp; B/);
  ui.area.value='Edited locally';
  ui.submit('#comment-form',{content:ui.area.value});await tick();
  assert.deepEqual(ui.requests[1].body,{content:'Edited locally',version});
  assert.equal(ui.notice.className,'error');
  assert.equal(ui.notice.textContent,'Reload first.');
  ui.consent(false);ui.click('trash:11');await tick();
  assert.equal(ui.requests.length,2);
  assert.equal(ui.area.value,'Edited locally');
  ui.consent(true);ui.click('cancel');await tick();
  assert.equal(ui.part.innerHTML,'');
});

test('replies bind the selected parent and never repeat a successful write on an empty last page',async()=>{
  const ui=await mount({refresh:true});
  ui.click('reply:12');
  assert.equal(ui.part.innerHTML,undefined);
  ui.click('reply:11');
  ui.submit('#comment-form',{content:'Hello'});await tick();
  assert.deepEqual(ui.requests[1].body,{post:5,parent:11,parent_version:version,content:'Hello'});
  assert.equal(ui.locations.length,1);
  assert.match(ui.locations[0],/s=blue\+sky&paged=1/);
  ui.submit('#comment-form',{content:'Hello'});await tick();
  assert.equal(ui.requests.filter(r=>r.method==='POST').length,1);
});
