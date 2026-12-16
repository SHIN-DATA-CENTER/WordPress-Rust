// Real isolated CLI and HTTP. No third-party archiver, extraction or PHP.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { mkdtempDisposableSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join,resolve } from 'node:path';
import test from 'node:test';
import { crc32 } from 'node:zlib';
import { withLoopback } from './loopback.mjs';
import { parseDocument } from './pinned-parser.mjs';

const views=['index','front-page','home','archive','category','tag','taxonomy','author','date',
  'singular','single','page','privacy-policy','search','attachment','404'];
const expected=['style.css','theme.json','wpr-export.json','NOTICE.txt','license.txt',
  'parts/header.html','parts/footer.html',...views.map(key=>'templates/'+key+'.html')];

function readArchive(bytes){
  const files=new Map();
  const word=pos=>bytes.readUInt16LE(pos);
  const long=pos=>bytes.readUInt32LE(pos);
  const text=new TextDecoder('utf-8',{fatal:true});
  const end=bytes.length-22;
  assert.equal(long(end),0x06054b50);
  assert.equal(long(end+4),0);
  assert.equal(word(end+8),expected.length);
  assert.equal(word(end+10),expected.length);
  assert.equal(word(end+20),0);
  const start=long(end+16);
  assert.equal(start+long(end+12),end);
  let local=0,central=start;
  for(let i=0;i<expected.length;i++){
    assert.equal(long(central),0x02014b50);
    assert.equal(long(central+42),local);
    assert.equal(long(local),0x04034b50);
    assert.equal(word(local+6),0x0800);
    assert.equal(word(local+8),0);
    assert.equal(word(local+28),0);
    assert.deepEqual(bytes.subarray(local+4,local+30),bytes.subarray(central+6,central+32));
    const len=word(central+28);
    assert.equal(word(central+32),0);
    assert.equal(word(central+34),0);
    const name=text.decode(bytes.subarray(central+46,central+46+len));
    assert.equal(name,text.decode(bytes.subarray(local+30,local+30+len)));
    assert.ok(name.startsWith('wpr-paper/'));
    const key=name.slice('wpr-paper/'.length);
    assert.ok(expected.includes(key)&&!files.has(key),name);
    const n=long(central+24);
    assert.equal(long(central+20),n);
    assert.ok(n<=1024*1024);
    const from=local+30+len;
    assert.ok(from+n<=start);
    const body=bytes.subarray(from,from+n);
    assert.equal(crc32(body),long(central+16));
    const value=text.decode(body);
    assert.doesNotMatch(value,/Earlier version|Unpublished work|drill@example\.test|Secret article/);
    files.set(key,value);
    local=from+n;
    central+=46+len;
  }
  assert.equal(local,start);
  assert.equal(central,end);
  return files;
}
function blocks(source){
  const list=[];
  const visit=node=>{
    if(node.blockName)list.push(node);
    else assert.doesNotMatch(node.innerHTML,/<!--\s*\/?wp:/);
    for(const child of node.innerBlocks)visit(child);
  };
  parseDocument(source).forEach(visit);
  assert.equal(list.length,(source.match(/<!-- wp:/g)||[]).length);
  return list;
}

test('CLI export survives restart, verifies central and local records and parses with WordPress 7.2',async t=>{
  const binary=resolve(process.env.WPR_BIN||join(import.meta.dirname,'..','target','debug',
    process.platform==='win32'?'wordpress-rust.exe':'wordpress-rust'));
  const temp=mkdtempDisposableSync(join(tmpdir(),'wpr-theme-download-'));
  t.after(()=>temp.remove());
  const cwd=temp.path;
  const env=Object.fromEntries(Object.entries(process.env)
    .filter(([key])=>!key.toUpperCase().startsWith('WP_')));
  Object.assign(env,{
    WP_ORIGIN:'http://127.0.0.1:8787',WP_LISTEN:'127.0.0.1:0',
    WP_DATA_DIR:join(cwd,'data'),WP_SITE:''
  });
  const log='export-drill',pwd=randomUUID();
  const installed=spawnSync(binary,['install'],{cwd,env:{...env,WP_ADMIN_USER:log,WP_ADMIN_PASSWORD:pwd,
    WP_TITLE:'Isolated export',WP_ADMIN_EMAIL:'drill@example.test',WP_EMPTY:'1'},
    windowsHide:true,encoding:'utf8',timeout:30000});
  if(installed.error)throw installed.error;
  assert.equal(installed.status,0,installed.stderr);
  let original;
  await withLoopback(binary,cwd,env,async(guest,login)=>{
    await guest('/wp-json/wp-block-editor/v1/export',401);
    const api=await login(log,pwd);
    await api('posts',{status:'private',title:'Secret article'},201);
    const front='templates/paper//front-page';
    await api(front,{content:'<main>Earlier version {{content}}</main>',version:0});
    await api(front,{content:'{{header}}<main>今週の記事 {{queryTotal}}{{content}}{{queryButtons:arrow-icons}}</main>{{footer}}',version:1});
    await api(front+'/autosaves',{content:'<main>Unpublished work {{content}}</main>',version:2,autosave_id:0},201);
    await api('templates/paper//archive',{version:0,content:'<main>{{archiveName:3}}{{archiveDescription}}{{content}}</main>'});
    await api('template-parts/paper//header',{version:0,content:'<!-- wp:site-logo /--><!-- wp:site-title /--><!-- wp:navigation /-->'});
    const styles=await api('global-styles/themes/paper');
    await api('global-styles/'+styles.id,{version:0,styles:{color:{text:'#102030'}}});
    const {bytes,headers}=await api.themeArchive();
    original=bytes;
    assert.equal(headers['content-type'],'application/zip');
    assert.equal(headers['content-disposition'],'attachment; filename=wpr-paper.zip');
    assert.equal(Number(headers['content-length']),bytes.length);
    const files=readArchive(bytes);
    assert.match(files.get('style.css'),/Theme Name: WordPress Rust Export - paper/);
    const config=JSON.parse(files.get('theme.json'));
    assert.equal(config.version,3);
    assert.equal(config.styles.color.text,'#102030');
    assert.deepEqual(config.templateParts.map(p=>p.name),['header','footer']);
    assert.match(files.get('license.txt'),/GNU GENERAL PUBLIC LICENSE/);
    const report=JSON.parse(files.get('wpr-export.json'));
    assert.equal(report.roundTrip,false);
    assert.ok(report.layout.materializedFallbacks.includes('category'));
    assert.ok(report.layout.omittedSlots.includes('index:sidebar'));
    assert.ok(report.layout.movedIntoQuery.includes('front:queryTotal'));
    const known=new Set((await api('block-types/core?_fields=name')).map(b=>b.name));
    for(const [key,value] of files){
      if(!key.endsWith('.html'))continue;
      assert.doesNotMatch(value,/\{\{|<\?|<script/i);
      const nodes=blocks(value);
      assert.ok(nodes.length,key);
      for(const node of nodes)assert.ok(known.has(node.blockName),node.blockName);
      const has=name=>nodes.some(b=>b.blockName==='core/'+name);
      const get=name=>nodes.find(b=>b.blockName==='core/'+name);
      if(key.startsWith('parts/')){
        assert.ok(!has('template-part')&&!has('post-content'));
        if(key==='parts/header.html')assert.ok(has('site-logo')&&has('site-title')&&has('navigation'));
      }else if(key==='templates/404.html'){
        assert.ok(has('heading')&&has('search'));
      }else if(/^templates\/(singular|single|page|privacy-policy|attachment)\.html$/.test(key)){
        assert.ok(has('post-title')&&has('post-content')&&!has('query'),key);
      }else{
        assert.equal(get('query').attrs.query.inherit,true);
        assert.ok(has('post-template')&&has('post-excerpt')&&has('query-pagination'),key);
        if(key==='templates/front-page.html'){
          assert.match(value,/今週の記事/);
          assert.equal(get('query-total').attrs.displayType,'total-results');
          assert.equal(get('query-pagination').attrs.showLabel,false);
          assert.ok(!has('query-pagination-numbers'));
        }
        if(key==='templates/category.html'){
          assert.equal(get('query-title').attrs.level,3);
          assert.equal(get('query-title').attrs.showPrefix,false);
          assert.ok(has('term-description'));
        }
      }
    }
  });
  await withLoopback(binary,cwd,env,async(_guest,login)=>{
    const api=await login(log,pwd);
    const {bytes}=await api.themeArchive();
    assert.deepEqual(bytes,original);
  });
});
