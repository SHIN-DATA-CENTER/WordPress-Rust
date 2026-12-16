// Tests use real Web Crypto but simulated controls. The context gets no
// storage, network, filesystem, profile or host browser access.
import assert from 'node:assert/strict';
import { webcrypto } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { Script } from 'node:vm';
import { setImmediate } from 'node:timers/promises';

const script=new Script(readFileSync(new URL('../assets/private-drafts.js',import.meta.url),'utf8'));
export function recovery({secure=true,accept=true}={}){
  const win={},blobs=new Map();
  const URL={
    createObjectURL(blob){const url='blob:test-'+blobs.size;blobs.set(url,blob);return url;},
    revokeObjectURL(url){assert(blobs.delete(url));}
  };
  script.runInNewContext({window:win,crypto:secure?webcrypto:undefined,URL,Blob,
    TextEncoder,TextDecoder,confirm:()=>accept},{timeout:1500,contextCodeGeneration:{strings:false,wasm:false}});
  const control=()=>Object.assign(new EventTarget(),{
    value:'',files:[],checked:false,focus(){this.focused=true;},
    removeAttribute(name){delete this[name];},
    setAttribute(name,value){this[name]=value;}
  });
  const controls=Object.fromEntries(['key','verify','file','link','status','report','use-body','use-title','use-excerpt'].map(key=>[key,control()]));
  Object.defineProperty(controls.report,'textContent',{set(text){
    this.innerHTML=text;
    for(const key of ['title','body','excerpt'])controls['use-'+key].checked=false;
  }});
  const slot=Object.assign(control(),{
    isConnected:true,open:true,
    querySelector(selector){
      const key=selector.match(/^\[data-local-([a-z-]+)\]$/)?.[1];
      assert.ok(controls[key],selector);
      return controls[key];
    }
  });
  const click=async op=>{
    slot.closest=()=>({dataset:{localAction:op}});
    slot.dispatchEvent(new Event('click'));
    const until=Date.now()+15000;
    do{await setImmediate();assert(Date.now()<until,'recovery operation timed out');}while(slot['aria-busy']==='true');
  };
  async function encrypt(phrase){
    controls.key.value=controls.verify.value=phrase;
    await click('encrypt');
    assert.equal(controls.key.value,'');
    assert.equal(controls.verify.value,'');
    assert.ok(controls.link.focused&&!controls.link.hidden,controls.status.textContent);
    const file=blobs.get(controls.link.href);
    assert.equal(file.type,'application/octet-stream');
    Object.defineProperty(file,'name',{value:'private-draft.wprd'});
    return file;
  }
  async function review(file,phrase){
    controls.file.files=[file];
    controls.file.dispatchEvent(new Event('change'));
    controls.key.value=phrase;
    await click('review');
    assert.equal(controls.key.value,'');
    return controls.report.innerHTML;
  }
  return {start:win.wprLocalCopy,slot,controls,click,encrypt,review,blobs};
}
