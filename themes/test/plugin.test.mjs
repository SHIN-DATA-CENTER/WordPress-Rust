import { test } from 'node:test';
import { strict as assert } from 'node:assert';
import { execFileSync } from 'node:child_process';
import { dirname, resolve, join } from 'node:path';
import { tmpdir } from 'node:os';
import { fileURLToPath } from 'node:url';
import { mkdtempDisposableSync, readFileSync, writeFileSync, existsSync } from 'node:fs';
import { buildPlugin } from '../build-plugin.mjs';

const here=resolve(dirname(fileURLToPath(import.meta.url)),'..');
const example=name=>join(here,'examples',name);
test('TS and JS extension sources compile to data only, without a runtime hook',()=>{
  const expected=JSON.parse(readFileSync(resolve(here,'../docs/examples/library.json'),'utf8'));
  const library=JSON.parse(buildPlugin(example('library.plugin.ts')));
  assert.deepEqual(library,expected);
  const plain=JSON.parse(buildPlugin(example('notes.plugin.js')));
  assert.equal(plain.shortcodes.article_note.post_type,'post');
  assert.equal(library.blocks['library/book-number'].post_type,'book');
  assert.equal(plain.blocks['notes/article-label'].attributes.label,'Read');
  assert.equal(plain.id,'notes');
  assert.equal(Object.hasOwn(plain,'script'),false);
});
test('CLI creates one fresh manifest and never overwrites an existing destination',()=>{
  const tmp=mkdtempDisposableSync(join(tmpdir(),'wpr-plugin-sdk-'));
  try {
    const target=join(tmp.path,'notes.wpr-plugin.json');
    execFileSync(process.execPath,[join(here,'build-plugin.mjs'),example('notes.plugin.js'),target],{
      cwd:tmp.path,encoding:'utf8',windowsHide:true,timeout:30000
    });
    const saved=readFileSync(target,'utf8');
    assert.equal(JSON.parse(saved).id,'notes');
    assert.throws(()=>buildPlugin(example('library.plugin.ts'),target),/EEXIST/);
    assert.equal(readFileSync(target,'utf8'),saved);
  } finally {tmp.remove();}
});
test('plugin entry rejects executable or duplicate properties, casts, extra statements and imports',()=>{
  const tmp=mkdtempDisposableSync(join(tmpdir(),'wpr-plugin-invalid-'));
  try {
    const path=join(tmp.path,'definition.ts');
    const out=join(tmp.path,'out.wpr-plugin.json');
    for(const source of [
      'export const plugin = chooseManifest();',
      'export const plugin = { start(){return 1} };',
      'export const plugin = { a:1, a:2 };',
      'export const plugin = { ...other };',
      'export const plugin = { ["id"]: "notes" };',
      'export const plugin = { __proto__: "other" };',
      'export const plugin = {} as WprPlugin;',
      'export const plugin = {api_version:1, name:"Notes",id:"notes",version:"1",script:"not supported"} as const;',
      'export const plugin = {}; void 1;',
      'import { plugin } from "./other";',
    ]){
      writeFileSync(path,source);
      assert.throws(()=>buildPlugin(path,out));
      assert.equal(existsSync(out),false);
    }
  } finally {tmp.remove();}
});
