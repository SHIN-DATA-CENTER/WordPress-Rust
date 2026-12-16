// Optional black-box acceptance test. Only a prebuilt Rust CLI and Node >= 24.4.
// All SQL is synthetic. No source site, user credentials or PHP interpreter.
import { strict as assert } from 'node:assert';
import { spawnSync } from 'node:child_process';
import { createHash, randomUUID } from 'node:crypto';
import { withLoopback } from './loopback.mjs';
import { parseStarter } from './pinned-parser.mjs';
import { existsSync, copyFileSync, mkdirSync, mkdtempDisposableSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { test } from 'node:test';

const root = resolve(import.meta.dirname, '..');
const binary = resolve(process.env.WPR_BIN || join(root, 'target', 'debug',
  process.platform === 'win32' ? 'wordpress-rust.exe' : 'wordpress-rust'));
const origin = 'http://127.0.0.1:8787'; // canonical Host only; OS chooses the listener port
const sub = 'journal';
const prefix = '/sites/' + sub;
const file = site => site ? 'site-' + site + '.sqlite' : 'main.sqlite';
const fixture = name => join(root, 'tests', 'fixtures', name);

function sandbox(t) {
  const temp = mkdtempDisposableSync(join(tmpdir(), 'wpr-migration-'));
  t.after(() => temp.remove());
  const cwd = temp.path;
  const base = Object.fromEntries(Object.entries(process.env)
    .filter(([key]) => !key.toUpperCase().startsWith('WP_')));
  const config = (site, dir) => ({
    ...base, WP_ORIGIN: origin, WP_LISTEN: '127.0.0.1:0',
    WP_DATA_DIR: join(cwd, dir), WP_SITE: site,
  });
  function run(site, args, { dir = 'data', reject = false } = {}) {
    const env = config(site, dir);
    if (args[0] === 'install') Object.assign(env, {
      WP_TITLE: 'QA ' + (site || 'primary'), WP_EMPTY: '1', WP_ADMIN_USER: 'qa-admin',
      WP_ADMIN_EMAIL: 'qa@example.test', WP_ADMIN_PASSWORD: randomUUID(),
    });
    const p = spawnSync(binary, args, { cwd, env, windowsHide: true, encoding: 'utf8', timeout: 30_000 });
    if (p.error) throw p.error;
    assert.equal(p.status, reject ? 1 : 0, args.join(' ') + ': ' + p.stderr);
    return (reject ? p.stderr : p.stdout).trim();
  }
  const report = (site, ...args) => JSON.parse(run(site, args));
  function read(site, dir, fn) {
    const db = new DatabaseSync(join(cwd, dir, file(site)), { readOnly: true });
    try { return fn(db); } finally { db.close(); }
  }
  // Only compare logical contents. A transaction can legitimately change WAL files.
  function fingerprint(site, dir = 'data') {
    return read(site, dir, db => {
      const sum = createHash('sha256');
      for (const { name } of db.prepare("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name").all()) {
        assert.match(name, /^[a-zA-Z_0-9]+$/);
        const rows = db.prepare('SELECT * FROM "' + name + '"').all().map(r => JSON.stringify(r)).sort();
        sum.update(JSON.stringify([name, rows]));
      }
      return sum.digest('hex');
    });
  }
  const rows = site => read(site, 'data', db => db.prepare(
    'SELECT ID, post_name, post_parent, post_status, post_date, post_content FROM wp_posts ORDER BY ID'
  ).all());

  const serve = (dir, inspect) => withLoopback(binary, cwd, config('', dir), inspect);
  return { cwd, run, report, fingerprint, rows, serve, read };
}

test('SQL → WXR → second site → converted theme → isolated network restore', async t => {
  const { cwd, run, report, fingerprint, rows, serve } = sandbox(t);
  for (const site of ['', sub]) run(site, ['install']);
  const source = fixture('migration-network.sql');
  const first = fingerprint(''), untouched = fingerprint(sub);
  const cmd = ['import-mysql', source, '--settings'];
  writeFileSync(join(cwd, 'fold.sql'), readFileSync(source, 'utf8')
    .replace('Asia/Tokyo', 'America/New_York')
    .replace('2025-01-01 00:00:00', '2024-11-03 01:30:00'));
  assert.match(run('', ['import-mysql', 'fold.sql', '--settings'], { reject: true }), /Ambiguous local time/);
  assert.equal(fingerprint(''), first);
  const dry = report('', ...cmd, '--dry-run').content;
  assert.equal(dry.created, 6);
  assert.equal(dry.local_dates_converted, 2);
  assert.equal(dry.scheduled_dates_quarantined, 1);
  assert.equal(dry.protected_made_private, 1);
  assert.equal(fingerprint(''), first);
  assert.deepEqual(report('', ...cmd).content, { ...dry, dry_run: false });
  assert.equal(fingerprint(sub), untouched);
  const baseline = fingerprint('');
  assert.match(run('', cmd, { reject: true }), /empty site/);
  assert.equal(fingerprint(''), baseline);
  assert.equal(report('', 'import-mysql', source).content.skipped_existing, 6);
  assert.equal(fingerprint(''), baseline);
  run('', ['export', 'transfer.xml']);
  const xml = readFileSync(join(cwd, 'transfer.xml'), 'utf8');
  assert.ok(xml.includes('<wp:post_date>2025-01-01 00:00:00</wp:post_date>'));
  assert.ok(xml.includes('<wp:post_date_gmt>2024-12-31 15:00:00</wp:post_date_gmt>'));
  assert.ok(!xml.includes('fixture-only'));

  // Seed all six source IDs on the target, including both ends of a parent link.
  assert.equal(report(sub, 'import', fixture('wordpress-7.2.xml')).created, 6);
  const seeded = fingerprint(sub);
  const preview = report(sub, 'import', 'transfer.xml', '--dry-run');
  assert.equal(preview.created, 6);
  assert.equal(preview.missing_parents, 0);
  assert.equal(fingerprint(sub), seeded);
  assert.deepEqual(report(sub, 'import', 'transfer.xml'), { ...preview, dry_run: false });
  const migrated = fingerprint(sub);
  assert.equal(report(sub, 'import', 'transfer.xml').skipped_existing, 6);
  assert.equal(fingerprint(sub), migrated);
  const records = rows(sub);
  assert.equal(records.length, 12);
  const find = name => records.find(r => r.post_name === name);
  const midnight = find('midnight'), child = find('north'), parent = find('map');
  assert.notEqual(midnight.ID, 1);
  assert.notEqual(child.ID, 5);
  assert.notEqual(parent.ID, 6);
  assert.equal(child.post_parent, parent.ID);
  const link = prefix + '/?page_id=' + child.ID;
  assert.ok(midnight.post_content.includes(origin + link));
  assert.equal(midnight.post_date, '2024-12-31 15:00:00');
  assert.equal(find('scheduled').post_date, '2098-12-31 15:00:00');
  assert.equal(find('scheduled').post_status, 'future');
  for (const name of ['hidden', 'undated']) assert.equal(find(name).post_status, 'private');

  const src = join(root, 'wp-content', 'themes', 'ipsum');
  const review = report('', 'theme', 'convert', src, '--dry-run');
  assert.ok(review.installable && review.partial);
  run('', ['theme', 'convert', src, 'out', '--allow-partial']);
  const pkg = join('out', 'wp-ipsum.wpr.json');
  run(sub, ['theme', 'check', pkg]);
  run(sub, ['theme', 'install', pkg]);
  run(sub, ['theme', 'activate', 'wp-ipsum']);
  assert.equal(fingerprint(''), baseline);
  const mainPath = '/2025/01/01/midnight/';
  const api = prefix + '/wp-json/wp/v2/posts/';
  const feed = prefix + '/feed/';
  const pages = prefix + '/wp-sitemap-posts-page-1.xml';
  async function visible(get) {
    const page = await get(link);
    assert.match(page, /CHILD-CHECK/);
    assert.match(page, /wp-ipsum/);
    assert.ok((await get(prefix + '/midnight/')).includes(link));
    assert.equal(JSON.parse(await get(api + midnight.ID)).date_gmt, '2024-12-31T15:00:00');
  }
  await serve('data', async get => {
    assert.match(await get(mainPath), /Midnight/);
    assert.match(await get('/map/north/'), /CHILD-CHECK/);
    assert.ok((await get('/feed/')).includes('/?page_id=5'));
    assert.equal(JSON.parse(await get('/wp-json/wp/v2/posts/1')).date, '2025-01-01T00:00:00');
    await visible(get);
    assert.match(await get(prefix + '/map/north/'), /CHILD-CHECK/);
    const rss = await get(feed);
    assert.ok(rss.includes(link));
    assert.doesNotMatch(rss, /(?:PRIVATE|FUTURE|UNDATED)-CHECK/);
    assert.ok((await get(pages)).includes(prefix + '/map/north/'));
    for (const name of ['hidden', 'undated', 'scheduled']) await get(api + find(name).ID, 404);
  });

  run('', ['network', 'archive', sub]);
  const listing = report('', 'network', 'list');
  assert.ok(listing.some(s => s.slug === sub && s.archived && s.theme === 'wp-ipsum'));
  const sites = ['', sub];
  const saved = sites.map(s => fingerprint(s));
  run('', ['network', 'backup', 'snapshot']);
  run('', ['network', 'verify', 'snapshot']);
  // Make source and restored state observably different. Never open the snapshot as a live site.
  run('', ['network', 'unarchive', sub]);
  run(sub, ['theme', 'activate', 'paper']);
  mkdirSync(join(cwd, 'restored'));
  for (const site of sites) copyFileSync(join(cwd, 'snapshot', file(site)), join(cwd, 'restored', file(site)));
  const restored = { dir: 'restored' };
  run('', ['network', 'check'], restored);
  assert.deepEqual(sites.map(s => fingerprint(s, 'restored')), saved);
  assert.deepEqual(JSON.parse(run('', ['network', 'list'], restored)), listing);
  await serve('restored', async get => {
    await get(mainPath);
    for (const path of [link, feed, api + midnight.ID]) await get(path, 410);
  });
  run('', ['network', 'unarchive', sub], restored);
  await serve('restored', visible);
  run('', ['network', 'verify', 'snapshot']);
});

test('reviewed Ipsum package: pinned parser, real CLI, source namespace and local cards', async t => {
  const {cwd,run,report,fingerprint,rows,serve}=sandbox(t);
  const src=join(root,'wp-content','themes','ipsum');
  const packagePath=join('compiled','ipsum.wpr.json');
  const conversion=report('', 'theme','convert',src,'compiled','--starter-patterns','--slug','ipsum','--allow-partial');
  assert.equal(conversion.starter_patterns['ipsum/text-faqs'],'ipsum/text-faqs');
  const review=report('','theme','review',packagePath);
  assert.match(review.revision,/^[a-f0-9]{64}$/);
  assert.equal(existsSync(join(cwd,'data')),false);
  const input=JSON.parse(readFileSync(join(cwd,packagePath),'utf8'));
  const digest=text=>createHash('sha256').update(text).digest('hex');
  assert.equal(review.browser_script.sha256,digest(input.script));
  assert.equal(review.stylesheet.sha256,digest(input.style));
  assert.equal(review.notice.sha256,digest(input.notice));
  assert.equal(review.script,undefined);
  assert.equal(review.assets.length,Object.keys(input.assets).length);
  const faq=review.patterns.find(p=>p.name==='ipsum/text-faqs');
  assert.equal(review.patterns.find(p=>p.name==='ipsum/format-link').placeholders,1);
  const parsed=parseStarter(faq);
  assert.equal(parsed[0].blockName,'core/heading');
  assert.equal(parsed.length,5);
  assert.equal(parsed[1].attrs.showContent,true);
  assert.ok(parsed.slice(1).every(b=>b.blockName==='core/details'));
  const old='https://archive.example.test/library';
  const article=`<!-- wp:pattern {"slug":"ipsum/text-faqs"} /-->
<!-- wp:embed {"url":"${old}/guide/"} -->
<figure class="wp-block-embed"><div class="wp-block-embed__wrapper">
${old}/guide/
</div></figure>
<!-- /wp:embed -->`;
  const sql=`INSERT INTO wp_options VALUES (1,'home','${old}','yes'),(2,'permalink_structure','/%postname%/','yes');
INSERT INTO wp_users(ID,user_login,user_nicename,display_name) VALUES (11,'author','author','Author');
INSERT INTO wp_posts(ID,post_author,post_type,post_status,post_password,post_parent,post_name,post_date,post_date_gmt,post_title,post_content,post_excerpt,guid) VALUES
(1,11,'post','publish','',0,'reference','2024-02-03 05:06:07','2024-02-03 05:06:07','Reference','${article}','','${old}/?p=1'),
(2,11,'page','publish','',0,'guide','2024-02-03 05:06:07','2024-02-03 05:06:07','Guide page','Guide body','','${old}/?page_id=2');`;
  writeFileSync(join(cwd,'cards.sql'),sql);
  run('', ['install']);
  const imported=report('','import-mysql','cards.sql','--source-permalinks');
  assert.equal(imported.content.content_urls_rewritten,2);
  const before=rows('');
  const initial=fingerprint('');
  const wrong='f'.repeat(64);
  assert.match(run('', ['theme','install',packagePath,'--expect-revision',wrong],{reject:true}),/reviewed revision/);
  assert.equal(fingerprint(''),initial);
  const guard=['--expect-revision',review.revision];
  run('', ['theme','install',packagePath,...guard]);
  const installed=fingerprint('');
  assert.match(run('', ['theme','activate','ipsum','--expect-revision',wrong],{reject:true}),/reviewed revision/);
  assert.equal(fingerprint(''),installed);
  run('', ['theme','activate','ipsum',...guard]);
  await serve('data',async get=>{
    const page=await get('/reference/');
    assert.match(page,/<summary>Who writes here\?<\/summary>/);
    assert.match(page,/wp-embedded-content/);
    assert.match(page,/application\/json\+oembed/);
    assert.ok(page.includes('/assets/themes/ipsum/'+review.revision+'/theme.js'));
    const root='/wp-json/oembed/1.0/embed?url='+encodeURIComponent(origin+'/guide/');
    const card=JSON.parse(await get(root));
    assert.equal(card.title,'Guide page');
    assert.ok(card.html.includes(origin+'/guide/'));
    assert.match(await get(root+'&format=xml'),/<title>Guide page<\/title>/);
    await get('/wp-json/wp/v2/block-patterns/patterns',401);
  });
  const update='ipsum-review-test.wpr.json';
  writeFileSync(join(cwd,update),JSON.stringify({...input,version:'v2-test',style:input.style+'\n/* review fixture */'}),{flag:'wx'});
  const newer=report('','theme','review',update);
  assert.notEqual(newer.revision,review.revision);
  const replace=['theme','install',update,'--expect-revision',newer.revision,'--replace'];
  run('',replace);
  run('',replace); // reinstall must preserve the first version
  const history=report('','theme','history','ipsum');
  assert.equal(history.active,true);
  assert.equal(history.current.revision,newer.revision);
  assert.equal(history.previous.revision,review.revision);
  assert.equal(history.previous.placeholders,1);
  const swap=['theme','rollback','ipsum','--expect-revision',newer.revision,'--restore-revision',review.revision];
  const both=fingerprint('');
  run('',[...swap.slice(0,-1),wrong],{reject:true});
  assert.equal(fingerprint(''),both);
  run('',swap);
  const restored=fingerprint('');
  run('',swap,{reject:true});
  assert.equal(fingerprint(''),restored);
  await serve('data',async get=>{
    assert.ok((await get('/reference/')).includes('/assets/themes/ipsum/'+review.revision+'/theme.js'));
    await get('/assets/themes/ipsum/'+newer.revision+'/theme.js',404);
  });
  run('', ['theme','activate','paper']);
  await serve('data',async get=>{
    const page=await get('/reference/');
    assert.doesNotMatch(page,/Who writes here\?/);
    assert.match(page,/wp-embedded-content/);
  });
  assert.deepEqual(rows(''),before);
});

// Each input independently puts a child BEFORE its parent. Waiting for an
// already-normalized Rust WXR export would hide the original slug collision.
test('pattern file: 7.2 parser → preview → isolated draft → four-field JSON export', t => {
  const {cwd,run,report,fingerprint,rows}=sandbox(t);
  const pattern={
    __file:'wp_block',title:'よくある質問',content:
      '<!-- wp:heading --><h2 class="wp-block-heading">FAQ</h2><!-- /wp:heading -->\n\n'+
      '<!-- wp:details --><details class="wp-block-details"><summary>営業時間</summary>'+
      '<!-- wp:paragraph --><p>9:00–17:00</p><!-- /wp:paragraph --></details><!-- /wp:details -->',
    syncStatus:'unsynced',
  };
  const parse=record=>parseStarter({content:record.content,name:record.title,block_count:2});
  const original=parse(pattern);
  writeFileSync(join(cwd,'faq.json'),JSON.stringify(pattern,null,2));
  run('',['install']);
  const before=fingerprint('');
  const args=['pattern','import','faq.json','--author','1'];
  const plan=report('',...args,'--dry-run');
  assert.equal(plan.blocks,3); // includes nested paragraph
  assert.equal(plan.syncStatus,'unsynced');
  assert.equal(fingerprint(''),before);
  const approved=[...args,'--apply',plan.plan_sha256];
  const imported=report('',...approved);
  const after=fingerprint('');
  assert.notEqual(after,before);
  assert.equal(report('',...approved).existing,true);
  assert.equal(fingerprint(''),after);
  const row=rows('').find(record=>record.ID===imported.id);
  assert.equal(row.post_status,'draft');
  assert.equal(row.post_content,pattern.content);
  const output=report('','pattern','export',String(imported.id),'result.json');
  const bytes=readFileSync(join(cwd,'result.json'));
  assert.equal(output.sha256,createHash('sha256').update(bytes).digest('hex'));
  const exchange=JSON.parse(bytes.toString('utf8'));
  assert.deepEqual(exchange,pattern);
  assert.deepEqual(parse(exchange),original);
  assert.equal(fingerprint(''),after);
});

const cases = [
  [5, 6, 'north', 'Map north'], [6, 0, 'map', 'Map root'],
  [30, 31, 'north', 'Atlas north'], [31, 0, 'atlas', 'Atlas root'],
  [32, 6, 'north', 'Second map north'],
];
const nestedSQL = "INSERT INTO wp_options(option_name,option_value) VALUES ('home','https://tree.example.test');\n" +
  'INSERT INTO wp_posts(ID,post_parent,post_type,post_status,post_password,post_name,post_title,post_content) VALUES\n' +
  cases.map(([id, parent, slug, title]) =>
    "(" + id + "," + parent + ",'page','publish','','" + slug + "','" + title + "','Item " + id + "')"
  ).join(',\n') + ';';
const nestedWXR = '<rss version="2.0" xmlns:wp="http://wordpress.org/export/1.2/" ' +
  'xmlns:content="http://purl.org/rss/1.0/modules/content/"><channel>' +
  '<wp:wxr_version>1.2</wp:wxr_version><wp:base_blog_url>https://tree.example.test</wp:base_blog_url>' +
  cases.map(([id, parent, slug, title]) =>
    '<item><title>' + title + '</title><wp:post_id>' + id + '</wp:post_id>' +
    '<wp:post_parent>' + parent + '</wp:post_parent><wp:post_name>' + slug + '</wp:post_name>' +
    '<content:encoded>Item ' + id + '</content:encoded><wp:post_type>page</wp:post_type>' +
    '<wp:status>publish</wp:status></item>'
  ).join('\n') + '</channel></rss>';

for (const [command, input] of [['import-mysql', nestedSQL], ['import', nestedWXR]]) {
  test(command + ': same slug under different parents, sibling collision and rerun', async t => {
    const { cwd, run, report, fingerprint, rows, serve } = sandbox(t);
    run('', ['install']);
    writeFileSync(join(cwd, 'tree.txt'), input);
    const load = () => {
      const data = report('', command, 'tree.txt');
      return data.content || data;
    };
    const result = load();
    assert.equal(result.created, cases.length);
    assert.equal(result.missing_parents, 0);
    const before = fingerprint('');
    assert.equal(load().skipped_existing, cases.length);
    assert.equal(fingerprint(''), before);
    const items = rows('');
    assert.deepEqual(items.map(p => [p.ID, p.post_parent]), cases.map(([id, parent]) => [id, parent]));
    const names = items.map(p => p.post_name);
    assert.notEqual(names[0], names[4]); // siblings must remain distinct
    await serve('data', async get => {
      const paths = ['/map/' + names[0] + '/', '/atlas/' + names[2] + '/', '/map/' + names[4] + '/'];
      const sitemap = await get('/wp-sitemap-posts-page-1.xml');
      for (const [i, id] of [5, 30, 32].entries()) {
        assert.ok((await get(paths[i])).includes('Item ' + id));
        assert.ok(sitemap.includes(origin + paths[i]));
      }
    });
    assert.deepEqual(names, ['north', 'map', 'north', 'atlas', 'north-2']);
    assert.equal(result.slug_changes, 1);
  });
}

// Reverse source order deliberately: every child appears before its parent.
// Eight records per group, including a draft and a password quarantine. The same
// child slug repeats under each parent without introducing a sibling clash.
const sourceOrigin='https://scale.example.test';
function scaleRecords(size){
  const records=[];
  for(let id=1;id<=size;id++){
    const slot=(id-1)%8;
    const kind=slot<2?'page':'post';
    const slug=slot===1?'chapter':'journal-'+id;
    const parent=slot===1?id-1:0;
    const path=parent?`/journal-${parent}/chapter/`:`/${slug}/`;
    const state=slot===6?'draft':'publish';
    const locked=slot===7;
    const title='試験📘 '+id;
    const text=`第${id}章 ${sourceOrigin}${path}`;
    const opaque=`a:1:{s:4:"note";s:${Buffer.byteLength(text)}:"${text}";}`;
    const target=slot===0?id+1:(id-slot);
    const reply=slot===2?`<wp:comment><wp:comment_id>${id}</wp:comment_id><wp:comment_approved>1</wp:comment_approved>
      <wp:comment_date_gmt>2026-02-01 00:00:05</wp:comment_date_gmt>
      <wp:comment_content>Reply-${id}</wp:comment_content></wp:comment>
      <wp:comment><wp:comment_id>${id+1}</wp:comment_id><wp:comment_parent>${id}</wp:comment_parent>
      <wp:comment_approved>0</wp:comment_approved><wp:comment_date_gmt>2026-02-01 00:00:06</wp:comment_date_gmt>
      <wp:comment_content>Held-${id}</wp:comment_content></wp:comment>`:'';
    const xml=`<item><title>${title}</title><link>${sourceOrigin}${path}</link>
      <wp:post_id>${id}</wp:post_id><wp:post_parent>${parent}</wp:post_parent>
      <wp:post_type>${kind}</wp:post_type><wp:post_name>${slug}</wp:post_name>
      <wp:status>${state}</wp:status><wp:post_password>${locked?'discard-me':''}</wp:post_password>
      <dc:creator>ImportAuthor</dc:creator>
      <wp:post_date>2026-02-01 09:00:00</wp:post_date><wp:post_date_gmt>2026-02-01 00:00:00</wp:post_date_gmt>
      <wp:post_modified>2026-02-01 09:00:01</wp:post_modified><wp:post_modified_gmt>2026-02-01 00:00:01</wp:post_modified_gmt>
      <content:encoded><![CDATA[<p>Body-${id}</p><a href="${sourceOrigin}/?page_id=${target}">Related</a>]]></content:encoded>
      <wp:postmeta><wp:meta_key>scale-data</wp:meta_key><wp:meta_value><![CDATA[${opaque}]]></wp:meta_value></wp:postmeta>
      <wp:postmeta><wp:meta_key>scale-data</wp:meta_key><wp:meta_value>tail-${id}</wp:meta_value></wp:postmeta>
      ${kind==='post'?'<category domain="post_tag" nicename="sample">Sample</category>':''}
      ${reply}</item>`;
    records.push({id,kind,slug,parent,path,state:locked?'private':state,title,opaque,target,xml});
  }
  return records;
}
function scaleWxr(records,broken=false){
  const choice=Array.from(records).reverse().map(r=>r.xml);
  if(broken) choice[choice.length-1]=choice.at(-1).replace('<wp:post_parent>0</wp:post_parent>',
    '<wp:post_parent>1</wp:post_parent>');
  return `<rss version="2.0" xmlns:wp="http://wordpress.org/export/1.2/" xmlns:content="http://purl.org/rss/1.0/modules/content/" xmlns:dc="http://purl.org/dc/elements/1.1/"><channel>
    <wp:wxr_version>1.2</wp:wxr_version><wp:base_blog_url>${sourceOrigin}</wp:base_blog_url>
    <wp:author><wp:author_id>4</wp:author_id><wp:author_login>ImportAuthor</wp:author_login><wp:author_display_name>Sample author</wp:author_display_name></wp:author>
    <wp:tag><wp:term_id>8</wp:term_id><wp:tag_slug>sample</wp:tag_slug><wp:tag_name>Sample</wp:tag_name></wp:tag>
    ${choice.join('\n')}</channel></rss>`;
}



// A second serializer, independent of WXR. Force the SQL reader to use
// source wall-clock times rather than the destination's UTC settings.
function scaleSql(records,broken=false){
  const sql=[];
  function table(name,columns,rows){
    const scalar=v=>typeof v==='number'?String(v):"'" + v.replaceAll("'","''") + "'";
    const tuples=rows.map(cells=>'('+cells.map(scalar).join(',')+')');
    sql.push(`INSERT INTO lab_${name}(${columns}) VALUES\n${tuples.join(',\n')};`);
  }
  table('options','option_name,option_value',[
    ['home',sourceOrigin],['timezone_string','Asia/Tokyo'],['permalink_structure','/%postname%/'],
  ]);
  table('users','ID,user_login,display_name,user_nicename',[[4,'ImportAuthor','Sample author','importauthor']]);
  table('terms','term_id,name,slug',[[8,'Sample','sample']]);
  table('term_taxonomy','term_taxonomy_id,term_id,taxonomy,description,parent',[[93,8,'post_tag','',0]]);
  const posts=[],metadata=[],comments=[],tags=[];
  for(const row of records){
    const {id,kind,slug,title,parent,target,opaque,state}=row;
    const locked=state==='private';
    const body=`<p>Body-${id}</p><a href="${sourceOrigin}/?page_id=${target}">Related</a>`;
    posts.push([id,4,kind,slug,title,body,locked?'publish':state,locked?'discard-me':'',
      broken&&id===1?1:parent,'2026-02-01 09:00:00','0000-00-00 00:00:00',
      '2026-02-01 09:00:01','0000-00-00 00:00:00']);
    metadata.push([id*2-1,id,'scale-data',opaque],[id*2,id,'scale-data','tail-'+id]);
    if(kind==='post')tags.push([id,93,0]);
    if(id%8===3){
      // Deliberately reverse child and parent within the same post.
      comments.push([id+1,id,id,'0','2026-02-01 09:00:06','Held-'+id],
        [id,id,0,'1','2026-02-01 09:00:05','Reply-'+id]);
    }
  }
  table('posts','ID,post_author,post_type,post_name,post_title,post_content,post_status,post_password,post_parent,post_date,post_date_gmt,post_modified,post_modified_gmt',posts);
  table('postmeta','meta_id,post_id,meta_key,meta_value',metadata);
  table('term_relationships','object_id,term_taxonomy_id,term_order',tags);
  table('comments','comment_ID,comment_post_ID,comment_parent,comment_approved,comment_date,comment_content',comments);
  return sql.join('\n');
}

// Compare each source object and edge to the fixture, not numeric IDs across
// databases. SQL and WXR may traverse the same graph in opposite orders.
function scaleGraph(read,dir,records){
  return read('',dir,db=>{
    const mappings=kind=>new Map(db.prepare("SELECT external_id,local_id FROM wxr_objects WHERE source=? AND kind=?")
      .all(sourceOrigin,kind).map(r=>[Number(r.external_id),r.local_id]));
    const ids=mappings('post'),replies=mappings('comment');
    assert.equal(ids.size,records.length);
    assert.equal(new Set(ids.values()).size,records.length);
    assert.equal(replies.size,records.length/4);
    assert.equal(new Set(replies.values()).size,replies.size);
    const author=db.prepare(`SELECT u.ID,u.role,u.display_name,u.user_pass='!disabled-wxr' AS disabled FROM wxr_objects x
      JOIN wp_users u ON x.local_id=u.ID WHERE x.source=? AND x.kind='author' AND x.external_id='ImportAuthor'`).get(sourceOrigin);
    assert.ok(author?.ID>1);
    assert.equal(author.role,'subscriber');
    assert.equal(author.display_name,'Sample author');
    assert.equal(author.disabled,1);
    const actual=db.prepare('SELECT ID,post_parent,post_type,post_status,post_name,post_content,post_title,post_author,post_date,post_modified FROM wp_posts WHERE ID=?');
    const metadata=db.prepare("SELECT meta_value FROM wp_postmeta WHERE post_id=? AND meta_key='scale-data' ORDER BY meta_id");
    const terms=db.prepare(`SELECT t.slug FROM wp_term_relationships r JOIN wp_term_taxonomy x USING(term_taxonomy_id)
      JOIN wp_terms t USING(term_id) WHERE r.object_id=? AND x.taxonomy='post_tag' ORDER BY r.term_order`);
    const reply=db.prepare(`SELECT comment_post_ID AS post,comment_parent AS parent,comment_approved AS state,
      comment_date AS stamp,comment_content AS body FROM wp_comments WHERE comment_ID=?`);
    for(const row of records){
      const obj=actual.get(ids.get(row.id));
      assert.equal(obj.post_parent,row.parent?ids.get(row.parent):0);
      assert.equal(obj.post_type,row.kind);
      assert.equal(obj.post_status,row.state);
      assert.equal(obj.post_name,row.slug);
      assert.equal(obj.post_title,row.title);
      assert.equal(obj.post_author,author.ID);
      assert.equal(obj.post_date,'2026-02-01 00:00:00');
      assert.equal(obj.post_modified,'2026-02-01 00:00:01');
      assert.ok(obj.post_content.includes('Body-'+row.id+'</p>'));
      assert.ok(obj.post_content.includes(origin+'/?page_id='+ids.get(row.target)+'"'),row.id+': content reference did not follow the local ID');
      assert.deepEqual(metadata.all(obj.ID).map(v=>v.meta_value),[row.opaque,'tail-'+row.id]);
      assert.deepEqual(terms.all(obj.ID).map(t=>t.slug),row.kind==='post'?['sample']:[]);
      if(row.id%8===3){
        const root=replies.get(row.id);
        assert.deepEqual({...reply.get(root)},{post:obj.ID,parent:0,state:'approved',stamp:'2026-02-01 00:00:05',body:'Reply-'+row.id});
        assert.deepEqual({...reply.get(replies.get(row.id+1))},{post:obj.ID,parent:root,state:'hold',stamp:'2026-02-01 00:00:06',body:'Held-'+row.id});
      }
    }
    return ids;
  });
}

async function sampleScale(serve,dir,records,local){
  const n=records.length;
  await serve(dir,async get=>{
    for(const id of new Set([1,2,3,7,8,n-7,n-6,n-5,n-1,n])){
      const row=records[id-1];
      if(row.state!=='publish'){
        await get(row.path,404);
        await get('/wp-json/wp/v2/posts/'+local.get(id),404);
        continue;
      }
      const html=await get(row.path);
      assert.ok(html.includes('Body-'+id+'</p>'),row.path);
      assert.ok(!html.includes('Held-'+id+'</'));
      if(id%8===3){
        const replies=JSON.parse(await get('/wp-json/wp/v2/comments?post='+local.get(id)));
        assert.equal(replies.length,1);
        assert.match(replies[0].content.rendered,new RegExp('Reply-'+id+'(?![0-9])'));
      }
    }
  });
}

async function compareSql(env,records){
  const {cwd,run,read,report,fingerprint,serve}=env;
  const n=records.length;
  const dir='sql-first';
  const cli=(...args)=>JSON.parse(run('',args,{dir}));
  const source='scale.sql';
  const options=[source,'--prefix','lab_','--source-permalinks'];
  const sql=['import-mysql',...options];
  const audit=['audit-import','mysql',...options,'--public-paths','--strict'];
  const wxr=['import','scale.xml'];
  run('',['install'],{dir});
  cli('import','prior.xml');
  const baseline=fingerprint('',dir);
  writeFileSync(join(cwd,source),scaleSql(records,true));
  assert.match(run('',sql,{dir,reject:true}),/Invalid post hierarchy|[Cc]yclic|[Rr]ecursive|hierarchy/);
  assert.equal(fingerprint('',dir),baseline);
  const raw=scaleSql(records);
  writeFileSync(join(cwd,source),raw);
  const preview=cli(...sql,'--dry-run');
  assert.equal(fingerprint('',dir),baseline);
  const content=preview.content;
  assert.equal(content.created,n);
  assert.equal(content.local_dates_converted,2*n+n/4);
  assert.equal(content.dates_defaulted,0);
  assert.equal(content.protected_made_private,n/8);
  assert.equal(content.publish_status,n*3/4);
  assert.equal(content.comments_created,n/4);
  assert.equal(content.missing_parents,0);
  assert.equal(content.authors_disabled,1);
  assert.equal(content.slug_changes,0);
  assert.deepEqual(cli(...sql),{...preview,content:{...content,dry_run:false}});
  const saved=fingerprint('',dir);
  const local=scaleGraph(read,dir,records);
  await sampleScale(serve,dir,records,local);
  for(const [folder,invoke] of [[dir,cli],['data',(...args)=>report('',...args)]]){
    const before=fingerprint('',folder);
    for(const check of [invoke(...audit),invoke('audit-import','wxr','scale.xml','--public-paths','--strict')]){
      assert.equal(check.needs_review,false);
      assert.equal(check.checks.checked_items,n);
      assert.equal(check.checks.checked_replies,n/4);
      assert.equal(check.checks.policy_private,n/8);
      assert.equal(check.checks.public_paths.direct,n*3/4);
      assert.equal(check.checks.rewritten_texts,n);
      assert.ok(check.checks.remapped_ids>0);
    }
    for(const mode of folder===dir?['wxr','sql']:['sql','wxr']){
      const retry=mode==='wxr'?invoke(...wxr):invoke(...sql).content;
      assert.equal(retry.skipped_existing,n);
      assert.equal(retry.created,0);
      assert.equal(retry.comments_created,0);
      assert.equal(fingerprint('',folder),before);
    }
  }
  assert.equal(fingerprint('',dir),saved);
  writeFileSync(join(cwd,source),raw.replace("'試験📘 1'","'Changed'"));
  assert.equal(cli(...sql).content.skipped_existing,n);
  const drift=cli(...audit.slice(0,-1));
  assert.equal(drift.needs_review,true);
  assert.equal(drift.checks.differences.title_changes,1);
  assert.equal(fingerprint('',dir),saved);
}

for(const n of [8,128,1024]) test('WXR and SQL scale '+n+': projection, late rollback, cross-format retry and anonymous resolution',async t=>{
  const env=sandbox(t);
  const {cwd,run,read,report,fingerprint,serve}=env;
  run('', ['install']);
  // Occupy unrelated IDs. Source identity, not the local integer, must win.
  const seed=`<rss version="2.0" xmlns:wp="http://wordpress.org/export/1.2/"><channel>
    <wp:wxr_version>1.2</wp:wxr_version><wp:base_blog_url>https://prior.example.test</wp:base_blog_url>
    ${[1,2,3].map(id=>`<item><title>Prior ${id}</title><wp:post_id>${id}</wp:post_id>
      <wp:post_type>post</wp:post_type><wp:status>publish</wp:status><wp:post_name>prior-${id}</wp:post_name>
      <wp:post_date_gmt>2025-03-01 00:00:00</wp:post_date_gmt></item>`).join('')}</channel></rss>`;
  writeFileSync(join(cwd,'prior.xml'),seed);
  report('', 'import','prior.xml');
  const original=fingerprint('');
  const records=scaleRecords(n);
  const path=join(cwd,'scale.xml');
  writeFileSync(path,scaleWxr(records,true));
  assert.match(run('', ['import','scale.xml'],{reject:true}),/Invalid post hierarchy/);
  assert.equal(fingerprint(''),original);
  writeFileSync(path,scaleWxr(records));
  const preview=report('', 'import', 'scale.xml','--dry-run');
  assert.equal(fingerprint(''),original);
  assert.equal(preview.created,n);
  assert.equal(preview.slug_changes,0);
  assert.equal(preview.protected_made_private,n/8);
  assert.equal(preview.publish_status,n*3/4);
  assert.equal(preview.comments_created,n/4);
  assert.equal(preview.missing_parents,0);
  assert.equal(preview.authors_disabled,1);
  const applied=report('','import','scale.xml');
  assert.deepEqual(applied,{...preview,dry_run:false});
  const before=fingerprint('');
  const audit=report('', 'audit-import', 'wxr', 'scale.xml', '--public-paths','--strict');
  assert.equal(audit.needs_review,false);
  assert.equal(audit.read_only,true);
  const check=audit.checks;
  assert.equal(check.checked_items,n);
  assert.equal(check.checked_replies,n/4);
  assert.equal(check.policy_private,n/8);
  assert.equal(check.public_paths.direct,n*3/4);
  assert.equal(check.rewritten_texts,n);
  assert.ok(check.remapped_ids>0);
  assert.equal(fingerprint(''),before);
  assert.equal(report('','import','scale.xml').skipped_existing,n);
  assert.equal(fingerprint(''),before);

  const local=scaleGraph(read,'data',records);
  await sampleScale(serve,'data',records,local);
  await compareSql(env,records);
  assert.equal(fingerprint(''),before);
  // A second, freshly initialized database must preserve the re-exported
  // records without requiring access to an external server or selecting PHP.
  run('', ['export','exchange.xml']);
  assert.equal(fingerprint(''),before);
  assert.equal(readFileSync(join(cwd,'exchange.xml'),'utf8').includes('discard-me'),false);
  const copy=args=>run('',args,{dir:'roundtrip'});
  copy(['install']);
  const copied=JSON.parse(copy(['import','exchange.xml']));
  assert.equal(copied.created,n+3);
  const saved=fingerprint('','roundtrip');
  const later=JSON.parse(copy(['audit-import','wxr','exchange.xml','--public-paths']));
  assert.equal(later.needs_review,false,JSON.stringify(later.checks.differences));
  assert.equal(later.checks.checked_items,n+3);
  assert.equal(later.checks.public_paths.direct,n*3/4+3);
  assert.equal(JSON.parse(copy(['import','exchange.xml'])).skipped_existing,n+3);
  assert.equal(fingerprint('','roundtrip'),saved);
  const projection=dir=>read('',dir,db=>db.prepare(
    `SELECT ID,post_type,post_name,post_parent,post_status,post_date,post_title,post_content FROM wp_posts ORDER BY ID`
  ).all());
  assert.deepEqual(projection('roundtrip'),projection('data'));
  // A later source change is not permission to overwrite an existing row.
  writeFileSync(path,scaleWxr(records).replace('<title>試験📘 1</title>','<title>Changed</title>'));
  assert.equal(report('','import','scale.xml').skipped_existing,n);
  const drift=report('','audit-import','wxr','scale.xml');
  assert.equal(drift.needs_review,true);
  assert.equal(drift.checks.differences.title_changes,1);
  assert.equal(fingerprint(''),before);
  t.diagnostic(`${n} items; ${check.remapped_ids} moved IDs; ${check.public_paths.direct} public paths; ${check.checked_replies} replies; ${2*n} ordered metadata values.`);
});
