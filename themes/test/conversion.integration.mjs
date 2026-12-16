// Run after cargo build. The converter never executes source PHP, build
// hooks or scripts; this suite independently compiles its generated files.
import { test } from 'node:test';
import { strict as assert } from 'node:assert';
import { execFileSync } from 'node:child_process';
import { dirname, resolve, join } from 'node:path';
import { tmpdir } from 'node:os';
import { fileURLToPath } from 'node:url';
import { mkdtempDisposableSync, readFileSync, mkdirSync, writeFileSync } from 'node:fs';
import { build } from '../build.mjs';
import { parseStarter } from '../../tests/pinned-parser.mjs';

const root=resolve(dirname(fileURLToPath(import.meta.url)), '../..');
const program=process.env.WPR_BIN || resolve(root,process.env.CARGO_TARGET_DIR || 'target','debug',
  process.platform==='win32'?'wordpress-rust.exe':'wordpress-rust');
const fixtures=[
  'ipsum','twentyten','twentyeleven','twentytwelve','twentythirteen',
  'twentyfourteen','twentyfifteen','twentysixteen','twentyseventeen',
  'twentynineteen','twentytwenty','twentytwentyone','twentytwentytwo',
  'twentytwentythree','twentytwentyfour','twentytwentyfive'
];
test('review local image starters on bundled standalone themes in TS and JS',()=>{
  const temp=mkdtempDisposableSync(join(tmpdir(),'wpr-starter-assets-'));
  const invoke=(...args)=>execFileSync(program,['theme',...args],{
    cwd:temp.path, encoding:'utf8', windowsHide:true, timeout:30000,
    env:{...process.env,WP_DATA_DIR:join(temp.path,'not-installed')}
  });
  try {
    for(const name of ['ipsum','twentytwentyfour','twentytwentyfive']){
      const source=join(root,'wp-content','themes',name);
      for(const extension of ['ts','js']){
        const out=join(temp.path,name+'-'+extension);
        const report=JSON.parse(invoke('convert',source,out,'--allow-partial',
            '--starter-patterns','--starter-images',...(extension==='js'?['--js']:[])));
        assert.ok(Object.keys(report.starter_images).length>0,name);
        const destination=join(out,'rebuilt.wpr.json');
        const compiled=JSON.parse(build(join(out,report.slug+'.'+extension),destination));
        const original=JSON.parse(readFileSync(join(out,report.slug+'.wpr.json'),'utf8'));
        assert.deepEqual(compiled.patterns,original.patterns);
        const patterns=JSON.parse(invoke('review',destination)).patterns;
        const files={};
        for(const pattern of patterns){
          if(!pattern.images.length){
            parseStarter(pattern);
            continue;
          }
          assert.equal(pattern.content,null);
          for(const image of pattern.images){
            assert.match(image.file,/^assets\/images\/[a-zA-Z0-9_.-]+$/);
            assert.match(image.sha256,/^[a-f0-9]{64}$/);
            files[image.file]=image.sha256;
          }
        }
        assert.deepEqual(files,report.starter_images);
      }
    }
  }finally{temp.remove();}
});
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
        const starter={'ipsum':'text-faqs','twentytwentyfour':'text-faq','twentytwentyfive':'text-faqs'}[name];
        const report=JSON.parse(invoke('convert',source,output,'--allow-partial',
          ...(starter?['--starter-patterns']:[]),...(extension==='js'?['--js']:[])));
        assert.ok(report.installable && report.partial);
        assert.match(report.slug,/^[a-z0-9-]+$/);
        const original=JSON.parse(readFileSync(join(output,report.slug+'.wpr.json'),'utf8'));
        if (starter) {
          assert.equal(report.starter_patterns[name+'/'+starter],report.slug+'/'+starter);
          const rows=original.patterns.find(p=>p.slug===starter).blocks;
          const search={ipsum:'cta-search',twentytwentyfive:'cta-heading-search'}[name];
          if(search)assert.equal(report.starter_patterns[name+'/'+search],report.slug+'/'+search);
          const extra={ipsum:'format-link',twentytwentyfour:'cta-subscribe-centered',twentytwentyfive:'cta-centered-heading'}[name];
          assert.equal(report.starter_placeholders[name+'/'+extra],1);
          assert.ok(original.patterns.find(p=>p.slug===extra).blocks.some(b=>b.type===(name==='ipsum'?'link':'button')));
          if(name==='twentytwentyfive'){
            assert.ok(original.patterns.find(p=>p.slug==='banner-intro').blocks[0].text.includes("We're Fleurs,"));
          }
          if(name==='twentytwentyfour'){
            assert.ok(original.patterns.find(p=>p.slug==='text-centered-statement').blocks[0].text.includes("Études"));
          }
          if(name==='ipsum'){
            const questions=rows.filter(b=>b.type==='details');
            assert.deepEqual(questions.map(row=>row.open),[true,false,false,false]);
            assert.equal(questions[0].summary,'Who writes here?');
          } else assert.ok(rows.some(b=>b.type==='paragraph'));
          assert.ok(Object.keys(report.excluded_starter_patterns).length>0);
        } else {
          assert.deepEqual(report.starter_patterns,{});
          assert.equal(original.patterns,undefined);
        }
        if (report.source_kind === 'block') {
          assert.equal(report.block_template_parts.header, 'parts/header.html');
          assert.equal(report.block_template_parts.footer, 'parts/footer.html');
          assert.ok(original.parts.footer.includes('<footer'));
          assert.ok(original.parts.header.includes('{{siteLink}}'));
          if (name === 'ipsum') {
            assert.ok(original.templates.index.includes('{{searchForm}}'));
            const canvas = original.customTemplates.find(item=>item.name==='page-no-title');
            assert.deepEqual(canvas.postTypes,['page']);
            assert.ok(canvas.hideTitle && canvas.layout.includes('{{content}}'));
          }
        }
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
        if(starter){
          const review=JSON.parse(invoke('review',compiled));
          assert.equal(review.patterns.length,original.patterns.length);
          for(const pattern of review.patterns) {
            const blocks=parseStarter(pattern);
            const label={ipsum:'cta-search',twentytwentyfive:'cta-heading-search'}[name];
            if(label && pattern.name===report.slug+'/'+label) {
              const block=blocks.find(block=>block.blockName==='core/search');
              assert.ok(block);
              assert.equal(block.innerHTML,'');
              assert.equal(block.attrs.showLabel,false);
              assert.equal(block.attrs.label,'Search');
              assert.equal(block.attrs.buttonText,'Search');
              assert.equal(block.attrs.placeholder,name==='ipsum'?'A word you remember…':'Type here...');
              if(name==='ipsum')assert.equal(block.attrs.ariaLabel,'Posts');
            }
            assert.equal(pattern.placeholders,report.starter_placeholders[name+'/'+pattern.name.split('/')[1]]||0);
          }
        }
      }
    } finally {
      temp.remove();
    }
  });
}

test('explicit Ipsum child and selected parent variations survive the TS and JS toolchains',()=>{
  const temp=mkdtempDisposableSync(join(tmpdir(),'wpr-child-'));
  try {
    const parent=join(root,'wp-content','themes','ipsum');
    const child=join(temp.path,'coast');
    mkdirSync(join(child,'templates'),{recursive:true});
    mkdirSync(join(child,'parts'));
    writeFileSync(join(child,'parts','header.html'),'<p>Harbour office</p><!-- wp:site-title /--><!-- wp:search /-->');
    writeFileSync(join(child,'style.css'),'/*\nTheme Name: Coast\nTemplate: ipsum\nText Domain: coast\nLicense: GPL-2.0-or-later\n*/\n.child-article {color:#172845}');
    writeFileSync(join(child,'templates','single.html'),'<section class="child-article"><!-- wp:post-content /--></section>');
    const invoke=(...args)=>execFileSync(program,['theme',...args],{
      cwd:temp.path,encoding:'utf8',windowsHide:true,timeout:30000,
      env:{...process.env,WP_DATA_DIR:join(temp.path,'not-installed')}
    });
    for(const extension of ['ts','js']){
      const output=join(temp.path,extension);
      const report=JSON.parse(invoke('convert',child,output,'--parent',parent,'--variation','colors/01-blue-hour','--variation','typography/archivo','--allow-partial',...(extension==='js'?['--js']:[])));
      assert.equal(report.parent_theme.directory,'ipsum');
      assert.deepEqual(report.selected_variations,['colors/01-blue-hour','typography/archivo']);
      assert.ok(report.child_overrides.includes('templates/single.html'));
      const generated=JSON.parse(readFileSync(join(output,report.slug+'.wpr.json'),'utf8'));
      const file=join(output,'rebuilt.wpr.json');
      const compiled=JSON.parse(build(join(output,report.slug+'.'+extension),file));
      assert.deepEqual(compiled.templates,generated.templates);
      assert.ok(report.child_overrides.includes('parts/header.html'));
      assert.deepEqual(compiled.parts,generated.parts);
      assert.match(compiled.parts.header,/Harbour office/);
      assert.ok(compiled.parts.header.includes('{{searchForm}}'));
      assert.equal(compiled.style,generated.style);
      assert.match(compiled.style,/#ecf7fe/);
      assert.match(compiled.templates.single,/child-article/);
      assert.match(compiled.notice,/Inherited from parent Ipsum/);
      assert.ok(invoke('check',file).includes(report.slug));
    }
  } finally {
    temp.remove();
  }
});
