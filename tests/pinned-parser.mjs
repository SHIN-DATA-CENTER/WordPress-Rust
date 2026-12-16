// Execute only the pinned, dependency-free WordPress 7.2 syntax parser.
// A package, its script, and its content are never used as program source.
import { strict as assert } from 'node:assert';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';

const filename = new URL('../wp-includes/js/dist/block-serialization-default-parser.js', import.meta.url);
const source = readFileSync(filename,'utf8').replaceAll('\r\n','\n');
const signature = '2e148164ca795881e11a5a5854885496ac5cc50ecfd894b39479ad5b2fee04e2';
assert.equal(createHash('sha256').update(source).digest('hex'), signature, 'Review the pinned WordPress parser before updating it');
const window = {};
runInNewContext(source, {window}, {filename:filename.pathname,timeout:2000,
  contextCodeGeneration:{strings:false,wasm:false}});

export function parseDocument(markup) {
  return window.wp.blockSerializationDefaultParser.parse(markup);
}

export function parseImage(markup,kind='core/image') {
  const parsed=window.wp.blockSerializationDefaultParser.parse(markup);
  assert.equal(parsed.length,1);
  assert.equal(parsed[0].blockName,kind);
  return parsed[0];
}

export function parseStarter(starter) {
  const parsed = window.wp.blockSerializationDefaultParser.parse(starter.content);
  const blocks = Array.from(parsed).filter(block => {
    if (block.blockName) return true;
    assert.equal(block.innerHTML.trim(),'','unexpected freeform fallback: '+starter.name);
    return false;
  });
  assert.equal(blocks.length,starter.block_count,starter.name);
  for(const block of blocks) {
    assert.ok(['core/heading','core/paragraph','core/separator','core/details','core/buttons','core/search'].includes(block.blockName));
    if(block.blockName==='core/details'||block.blockName==='core/buttons'){
      assert.equal(block.innerBlocks.length,1);
      assert.equal(block.innerBlocks[0].blockName,block.blockName==='core/details'?'core/paragraph':'core/button');
    }
  }
  return blocks;
}
