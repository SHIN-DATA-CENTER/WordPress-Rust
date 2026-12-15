import { test } from 'node:test';
import { strict as assert } from 'node:assert';
import { dirname,resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { readFileSync } from 'node:fs';
import { build } from '../build.mjs';

const here=dirname(fileURLToPath(import.meta.url));
for(const name of ['fieldnotes.ts','afterhours.js']){
  test(name+' produces the checked-in bundle and its public browser hook runs',async()=>{
    const dist=resolve(here,'../dist',name.split('.')[0]+'.wpr.json');
    const pkg=build(resolve(here,'../examples/',name));
    assert.equal(pkg.replaceAll('\r','').trim(),readFileSync(dist,'utf8').replaceAll('\r','').trim());
    const input=JSON.parse(pkg);
    assert.deepEqual(input.patterns[0].blocks.map(b=>b.type),['heading','paragraph','separator']);
    for(const layout of Object.values(input.templates)){
      assert.equal(layout.split('{{sidebar}}').length,2);
      assert.ok(layout.indexOf('{{sidebar}}')>layout.indexOf('{{content}}'));
    }
    // Only execute the two project-authored examples above. User input is never evaluated by the builder.
    const mod=await import('data:text/javascript;base64,'+Buffer.from(input.script).toString('base64'));
    let appended, toggled=false, printed=false;
    const events={};
    const dom={createElement:tag=>({tag,setAttribute(key,value){this[key]=value},addEventListener(key,fn){events[key]=fn}})};
    const ctx={view:'single',root:{querySelector(){return {append(el){appended=el}}},classList:{toggle(){return toggled=!toggled}}}};
    globalThis.document=dom;globalThis.window={print(){printed=true}};
    try{
      await mod.mount(ctx);
      assert.equal(appended.tag,'button');
      events.click();
      if(name.endsWith('.ts')) {
        assert.ok(toggled);
        assert.equal(appended['aria-pressed'],'true');
        events.click();
        assert.equal(appended['aria-pressed'],'false');
      }else assert.equal(printed,true);
    }finally{delete globalThis.document;delete globalThis.window;}
  });
}
