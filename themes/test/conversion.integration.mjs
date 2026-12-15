// Run after cargo build. The converter never executes source PHP, build
// hooks or scripts; this suite independently compiles its generated files.
import { test } from 'node:test';
import { strict as assert } from 'node:assert';
import { execFileSync } from 'node:child_process';
import { dirname, resolve, join } from 'node:path';
import { tmpdir } from 'node:os';
import { fileURLToPath } from 'node:url';
import { mkdtempDisposableSync, readFileSync } from 'node:fs';
import { build } from '../build.mjs';

const root=resolve(dirname(fileURLToPath(import.meta.url)), '../..');
const program=resolve(root,'target','debug',process.platform==='win32'?'wordpress-rust.exe':'wordpress-rust');
const fixtures=[
  'ipsum','twentyten','twentyeleven','twentytwelve','twentythirteen',
  'twentyfourteen','twentyfifteen','twentysixteen','twentyseventeen',
  'twentynineteen','twentytwenty','twentytwentyone','twentytwentytwo',
  'twentytwentythree','twentytwentyfour','twentytwentyfive'
];
for(const name of fixtures) {
  test(name+' converts to TS and JS; offline SDK rebuilds both packages',()=>{
    const temp=mkdtempDisposableSync(join(tmpdir(),'wpr-converter-'));
    try {
      const invoke=(...args)=>execFileSync(program,['theme',...args],{
        cwd:temp.path, encoding:'utf8', windowsHide:true, timeout:30000,
        env:{...process.env,WP_DATA_DIR:join(temp.path,'not-installed')}
      });
      for(const extension of ['ts','js']){
        const source=join(root,'wp-content','themes',name);
        const output=join(temp.path,extension);
        const report=JSON.parse(invoke('convert',source,output,'--allow-partial',...(extension==='js'?['--js']:[])));
        assert.ok(report.installable && report.partial);
        assert.match(report.slug,/^[a-z0-9-]+$/);
        const original=JSON.parse(readFileSync(join(output,report.slug+'.wpr.json'),'utf8'));
        const compiled=join(output,'rebuilt.wpr.json');
        const rebuilt=JSON.parse(build(join(output,report.slug+'.'+extension),compiled));
        const {script,...actual}=rebuilt;
        const {script:initial,...expected}=original;
        assert.deepEqual(actual,expected);
        assert.match(script,/export function mount\(ctx\)/);
        assert.ok(script.includes('ctx.root.dataset.convertedTheme = ctx.theme;'));
        assert.ok(!script.includes('<?php'));
        assert.ok(initial.includes('ctx.root.dataset.convertedTheme = ctx.theme;'));
        assert.ok(invoke('check',compiled).includes(report.slug));
      }
    } finally {
      temp.remove();
    }
  });
}
