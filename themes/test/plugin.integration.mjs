// Fresh, isolated local database, no server or browser. Run after cargo build.
import { test } from 'node:test';
import { strict as assert } from 'node:assert';
import { randomUUID } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { mkdtempDisposableSync, readFileSync } from 'node:fs';
import { parseImage } from '../../tests/pinned-parser.mjs';
import { dirname, resolve, join } from 'node:path';
import { tmpdir } from 'node:os';
import { fileURLToPath } from 'node:url';
import { buildPlugin } from '../build-plugin.mjs';

const root=resolve(dirname(fileURLToPath(import.meta.url)),'../..');
const exe=process.env.WPR_BIN || resolve(root,process.env.CARGO_TARGET_DIR || 'target','debug',
  process.platform==='win32'?'wordpress-rust.exe':'wordpress-rust');
test('both generated manifests install inactive, activate and deactivate in the native CLI',()=>{
  const tmp=mkdtempDisposableSync(join(tmpdir(),'wpr-plugin-cli-'));
  try {
    const env={...process.env,WP_DATA_DIR:join(tmp.path,'native'),WP_SITE:'',WP_ORIGIN:'http://localhost:8838',
      WP_TITLE:'Test',WP_ADMIN_USER:'editor',WP_ADMIN_EMAIL:'editor@example.test'};
    delete env.WP_SETUP_KEY;
    delete env.WP_ADMIN_PASSWORD;
    const run=(...args)=>execFileSync(exe,args,{
      env:args[0]==='install'?{...env,WP_ADMIN_PASSWORD:randomUUID()}:env,
      cwd:tmp.path,encoding:'utf8',windowsHide:true,timeout:30000
    });
    run('install');
    const status=name=>JSON.parse(run('plugin','list')).find(p=>p.plugin===name).status;
    for(const [name,ext] of [['library','ts'],['notes','js']]){
      const output=join(tmp.path,name+'.wpr-plugin.json');
      buildPlugin(join(root,'themes','examples',name+'.plugin.'+ext),output);
      const manifest=JSON.parse(readFileSync(output,'utf8'));
      for(const [kind,def] of Object.entries(manifest.blocks)){
        const attrs=def.attributes||{};
        const parsed=parseImage(`<!-- wp:${kind} ${JSON.stringify(attrs)} /-->`,kind);
        assert.deepEqual(JSON.parse(JSON.stringify(parsed.attrs)),attrs);
        const backup=parseImage(`<!-- wp:${kind} --><p>Archive</p><!-- /wp:${kind} -->`,kind);
        assert.equal(backup.innerHTML,'<p>Archive</p>');
      }
      run('plugin','install',output);
      assert.equal(status(name),'inactive');
      run('plugin','activate',name);
      assert.equal(status(name),'active');
      run('plugin','deactivate',name);
      assert.equal(status(name),'inactive');
    }
  } finally {tmp.remove();}
});
