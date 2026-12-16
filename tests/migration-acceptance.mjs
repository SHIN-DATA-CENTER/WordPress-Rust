// Optional black-box acceptance test. Only a prebuilt Rust CLI and Node >= 24.4.
// All SQL is synthetic. No source site, user credentials or PHP interpreter.
import { strict as assert } from 'node:assert';
import { spawn, spawnSync } from 'node:child_process';
import { createHash, randomUUID } from 'node:crypto';
import { once } from 'node:events';
import { parseStarter } from './pinned-parser.mjs';
import { existsSync, copyFileSync, mkdirSync, mkdtempDisposableSync, readFileSync, writeFileSync } from 'node:fs';
import { get } from 'node:http';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { createInterface } from 'node:readline';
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

  async function serve(dir, inspect) {
    const server = spawn(binary, ['serve'], {
      cwd, env: config('', dir), windowsHide: true, stdio: ['ignore', 'pipe', 'inherit'],
    });
    const closed = once(server, 'close');
    const timeout = setTimeout(() => server.kill(), 30_000);
    try {
      const lines = createInterface({ input: server.stdout });
      const first = (await lines[Symbol.asyncIterator]().next()).value || '';
      const match = first.match(/^Listening on http:\/\/127\.0\.0\.1:(\d+);/);
      assert.ok(match, 'server did not announce a loopback port');
      const request = async (path, expected = 200) => {
        // No external requests, no redirect following and no shared connection pool.
        const res = await new Promise((ok, fail) => {
          const req = get({ host: '127.0.0.1', port: Number(match[1]), path, agent: false,
            headers: { host: new URL(origin).host } }, ok);
          req.setTimeout(5000, () => req.destroy());
          req.on('error', fail);
        });
        let body = '';
        res.setEncoding('utf8');
        for await (const chunk of res) body += chunk;
        assert.equal(res.statusCode, expected, path + ' returned ' + res.statusCode);
        return body;
      };
      await inspect(request);
    } finally {
      clearTimeout(timeout);
      if (server.exitCode === null && server.signalCode === null) server.kill();
      await closed;
    }
  }
  return { cwd, run, report, fingerprint, rows, serve };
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
