import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import { strict as assert } from 'node:assert';
import test from 'node:test';
import { parseImage } from './pinned-parser.mjs';

const source=readFileSync(new URL('../assets/public-playlist.js',import.meta.url),'utf8');
function playlist() {
  const parts=[];
  const group={querySelectorAll:()=>parts};
  for(let index=0;index<3;index++){
    const listeners={};
    parts.push({
      paused:true,ended:false,plays:0,
      closest(name){return name==='figure'?group:null;},
      parentElement:{classList:{toggle(){},remove(){}}},
      addEventListener(name,fn){listeners[name]=fn;},
      pause(){this.paused=true;},
      async play(){this.ended=false;this.paused=false;this.plays++;listeners.play();},
      end(){this.ended=true; this.paused=true; listeners.ended();}
    });
  }
  return {group,parts};
}
test('playlists stay quiet until started and advance only within the active visible list',async()=>{
  const first=playlist(), second=playlist();
  const document={hidden:false,querySelectorAll:()=>[first.group,second.group]};
  runInNewContext(source,{document},{timeout:1500,contextCodeGeneration:{strings:false,wasm:false}});
  const [a,b,c]=first.parts;
  assert.ok([...first.parts,...second.parts].every(x=>x.paused&&x.plays===0));
  await a.play();
  a.end();
  assert.equal(b.plays,1);
  await a.play();
  assert.equal(b.paused,true);
  b.end();
  assert.equal(c.plays,0);
  await second.parts[0].play();
  assert.equal(a.paused,false);
  document.hidden=true;
  a.end();
  assert.equal(b.plays,1);
  document.hidden=false;
  await c.play();
  c.end();
  assert.equal(a.plays,2);
  assert.equal(second.parts[1].plays,0);
});
test('the upstream block parser recognizes the media fixture and its saved children',()=>{
  const raw=readFileSync(new URL('./fixtures/playlist.html',import.meta.url),'utf8').trim();
  const group=parseImage(raw,'core/playlist');
  assert.deepEqual(Array.from(group.innerBlocks,v=>v.blockName),['core/playlist-track','core/playlist-track']);
  assert.equal(group.innerBlocks[0].attrs.id,1);
  assert.equal(group.innerBlocks[1].attrs.src,'https://original.example.test/uploads/second.wav');
});
