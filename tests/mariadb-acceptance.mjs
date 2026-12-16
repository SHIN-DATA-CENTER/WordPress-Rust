// Start a fresh MariaDB test engine inside each process. No client, socket,
// network listener, operator input or PHP evaluation is used.
import { strict as assert } from 'node:assert';
import { spawnSync } from 'node:child_process';
import { copyFileSync, existsSync, readFileSync, writeFileSync, mkdirSync, mkdtempDisposableSync, realpathSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { tmpdir, userInfo } from 'node:os';
import { test } from 'node:test';
import { DatabaseSync } from 'node:sqlite';
import { createHash, randomUUID } from 'node:crypto';
import { withLoopback } from './loopback.mjs';

async function withEmbeddedMariaDB(inspect) {
  assert.equal(process.platform,'linux','requires a disposable Linux environment');
  const {uid,username}=userInfo();
  assert.ok(uid>0,'run as an unprivileged user, not root');
  assert.match(username,/^[A-Za-z_][a-zA-Z0-9_-]{0,31}$/);
  const {WPR_MARIADB_PREFIX:base,WPR_MARIADB_LIB:lib}=process.env;
  assert.ok(base?.startsWith('/'),'set WPR_MARIADB_PREFIX to a trusted local MariaDB installation');
  const prefix=realpathSync(base);
  assert.match(prefix,/^\/[a-zA-Z0-9/_+.-]+$/);
  const temp=mkdtempDisposableSync(join(tmpdir(),'wpr-db-'));
  const cwd=temp.path;
  try{
    assert.match(cwd,/^\/[a-zA-Z0-9/_+.-]+$/);
    const data=join(cwd,'data'),files=join(cwd,'files');
    mkdirSync(files,{mode:0o700});
    const env={PATH:join(prefix,'bin')+':/usr/bin:/bin',HOME:cwd,TMPDIR:cwd,USER:username,LANG:'C.UTF-8',TZ:'UTC'};
    if(lib){
      const resolved=realpathSync(lib);
      assert.ok(resolved.startsWith(prefix+'/lib/'));
      env.LD_LIBRARY_PATH=resolved;
    }
    const run=(name,args,input)=>{
      const result=spawnSync(join(prefix,'bin',name),['--no-defaults',...args],
        {cwd,env,input,encoding:'utf8',timeout:60_000,maxBuffer:16*1024*1024});
      if(result.error)throw result.error;
      assert.equal(result.status,0,name+': '+(result.stderr||result.stdout).slice(-900));
      return result.stdout;
    };
    const shared=['--basedir='+prefix,'--datadir='+data,'--skip-networking','--skip-name-resolve',
      '--local-infile=0','--secure-file-priv='+files,'--skip-log-bin','--innodb-buffer-pool-size=64M',
      '--innodb-log-file-size=16M','--max-connections=10','--performance-schema=OFF'];
    // Fresh, private directory only. --force avoids external hostname resolution.
    run('mariadb-install-db',[...shared,'--auth-root-authentication-method=socket',
      '--auth-root-socket-user='+username,'--skip-test-db','--force']);
    const query=sql=>run('mariadb-test-embedded',
      ['--database=mysql','--tmpdir='+cwd,'--basedir='+cwd,
        ...['--no-defaults',...shared,'--character-set-server=utf8mb4','--collation-server=utf8mb4_unicode_ci',
            '--plugin-dir='+join(prefix,'lib/mysql/plugin')].map(arg=>'--server-arg='+arg)],
      '--disable_query_log\nSET NAMES utf8mb4;\n'+sql+'\n');
    return await inspect(query,cwd);
  }finally{temp.remove();}
}

// The exact 7.2 distribution is a fixture only. Read data definitions, never
// execute PHP, plugins or unreviewed SQL from an export.
const tables=['posts','postmeta','users','terms','term_taxonomy','term_relationships',
  'termmeta','comments','commentmeta','options'];
function definitions(){
  const text=readFileSync(new URL('../wp-admin/includes/schema.php',import.meta.url),'utf8').replaceAll('\r\n','\n');
  assert.equal(createHash('sha256').update(text).digest('hex'),
    '777dada6fcb9e2b6e17c9084216e6e7349a1aa3cf14875b313407d975f68f907');
  return tables.map(table=>{
    const raw=text.split('CREATE TABLE $wpdb->'+table+' (')[1].split(') $charset_collate;')[0];
    const body=raw.replaceAll('$max_index_length','191').replace(/\s+/g,' ').trim();
    assert.doesNotMatch(body,/[$;`\\]/);
    return 'CREATE TABLE lab_'+table+' ('+body+') ENGINE=InnoDB DEFAULT CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci;';
  }).join('\n');
}

const sql=()=>`SET SESSION sql_mode='STRICT_TRANS_TABLES,NO_ENGINE_SUBSTITUTION';
CREATE DATABASE wpr CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci;
USE wpr;
${definitions()}
START TRANSACTION;
INSERT INTO lab_options(option_name,option_value) VALUES ('home','https://origin.example.test'),('timezone_string','Asia/Tokyo'),('blogname','東京 🍵'),('default_category','14'),('active_plugins','OMIT_PLUGIN_NAMES'),('unused_test','OMIT_OPTION_VALUE');
INSERT INTO lab_users(ID,user_login,user_nicename,user_pass,user_activation_key,user_email,display_name) VALUES (9,'writer','writer','OMIT_PASSWORD','OMIT_ACTIVATION','OMIT_MAIL@example.test','山本');
INSERT INTO lab_terms(term_id,name,slug) VALUES (14,'緑茶','green-tea');
INSERT INTO lab_term_taxonomy(term_taxonomy_id,term_id,taxonomy,description,count) VALUES(15,14,'category','Tea & 🍵',1);
INSERT INTO lab_term_relationships(object_id,term_taxonomy_id) VALUES(101,15);
INSERT INTO lab_termmeta(term_id,meta_key,meta_value) VALUES(14,'colour','green');
INSERT INTO lab_posts(ID,post_author,post_date,post_date_gmt,post_title,post_status,post_password,post_name,post_type,post_content,post_excerpt,to_ping,pinged,post_content_filtered,post_parent) VALUES(101,9,'2026-02-03 09:45:10','0000-00-00 00:00:00','報告 🍵','publish','','news','post',CONCAT('<p>京都 &amp; tea</p>',CHAR(10),'<p>It',CHAR(39),'s ',CHAR(92),'ready</p>'),'Intro','','','',0),(102,9,'2026-02-03 09:55:10','2026-02-03 00:55:10','Private','publish','OMIT_POST_PASSWORD','private-report','page','<p>Internal draft</p>','','','','',0),(103,9,'2026-02-03 09:45:10','2026-02-03 00:45:10','Earlier','inherit','','news-rev','revision','first text','','','','',101),(104,9,'2026-02-03 09:45:10','2026-02-03 00:45:10','Photo','inherit','','cover','attachment','','','','','',101);
INSERT INTO lab_postmeta(post_id,meta_key,meta_value) VALUES (101,'_thumbnail_id','104'),(104,'_wp_attached_file','cover.png'),(101,'repeat','日本語'),(101,'repeat','a:1:{s:1:"v";s:9:"日本語";}');
INSERT INTO lab_comments(comment_ID,comment_post_ID,comment_author,comment_author_email,comment_author_IP,comment_agent,comment_date,comment_date_gmt,comment_content,comment_approved) VALUES(21,101,'Guest','guest@example.test','OMIT_IP','OMIT_AGENT','2026-02-03 10:00:00','2026-02-03 01:00:00','一番','1'),(22,101,'Another','other@example.test','','','2026-02-03 10:01:00','2026-02-03 01:01:00','二番','1');
UPDATE lab_comments SET comment_parent=21 WHERE comment_ID=22;
INSERT INTO lab_commentmeta(comment_id,meta_key,meta_value) VALUES(22,'source','old');
COMMIT;
START TRANSACTION;
UPDATE lab_posts SET post_title='REVERTED' WHERE ID=101;
ROLLBACK;
--error ER_DUP_ENTRY
INSERT INTO lab_options(option_name,option_value) VALUES('HOME','WRONG_CASE');
SELECT VERSION() AS version,@@skip_networking AS offline,@@local_infile AS local_files;
SELECT COUNT(*) AS engines FROM information_schema.TABLES WHERE TABLE_SCHEMA='wpr' AND ENGINE='InnoDB';
`;


test('MariaDB InnoDB 7.2 source → framed capture → reviewed Rust import and anonymous HTTP',async t=>{
  const binary=resolve(process.env.WPR_BIN||join(import.meta.dirname,'..','target','debug','wordpress-rust'));
  await withEmbeddedMariaDB(async (query,cwd)=>{
    const env={PATH:process.env.PATH,HOME:cwd,TMPDIR:cwd,WP_DATA_DIR:join(cwd,'site'),WP_SITE:'',
      WP_ORIGIN:'http://127.0.0.1:8787',WP_LISTEN:'127.0.0.1:0'};
    const run=(args,reject=false)=>{
      const childEnv={...env};
      if(args[0]==='install')Object.assign(childEnv,{
        WP_TITLE:'Migration test',WP_EMPTY:'1',WP_ADMIN_USER:'operator',
        WP_ADMIN_EMAIL:'fixture@example.test',WP_ADMIN_PASSWORD:randomUUID()});
      const p=spawnSync(binary,args,{cwd,env:childEnv,encoding:'utf8',timeout:30_000});
      if(p.error)throw p.error;
      assert.equal(p.status,reject?1:0,args.join(' ')+': '+p.stderr+' '+p.stdout.slice(-800));
      assert.doesNotMatch(p.stderr+p.stdout,/OMIT_|Internal draft|REVERTED/);
      return p.stdout;
    };
    const reader=run(['mysql-capture-query','--prefix','lab_']);
    assert.ok(!existsSync(env.WP_DATA_DIR));
    assert.doesNotMatch(reader,/\b(?:insert|update|delete|alter|call|create|drop|outfile|dumpfile)\b/i);
    assert.ok(reader.split('\n').every(s=>!s||/^(SET |START TRANSACTION |COMMIT;|SELECT )/.test(s)));
    const setup=query(sql());
    assert.match(setup,/23000: Duplicate entry 'HOME'/);
    assert.match(setup,/MariaDB.*embedded\t1\t0/);
    assert.match(setup,/engines\n10\n/);
    t.diagnostic(setup.split('\n').find(row=>row.includes('MariaDB')).split('\t')[0]+': 10 InnoDB tables; no socket; network and local files disabled.');
    // A fresh embedded process opens the same on-disk data for each read.
    // Remove only mysqltest's own column headings and terminal status.
    const capture=()=>query('USE wpr;\n'+reader).split('\n').filter(row=>row!=='wpr'&&row!=='ok').join('\n');
    const snapshot=capture();
    assert.equal(capture(),snapshot);
    assert.ok(snapshot.startsWith('WPR-MYSQL-1|lab_|10\n'));
    assert.ok(snapshot.endsWith('END-WPR-MYSQL-1\n'));
    assert.equal(snapshot.split('\n').filter(x=>x.startsWith('N|')).length,10);
    assert.ok(snapshot.includes('N|options|4\n'));
    assert.doesNotMatch(snapshot,new RegExp(Buffer.from('OMIT_').toString('hex'),'i'));
    assert.ok(snapshot.includes(Buffer.from('protected').toString('hex').toUpperCase()));
    assert.ok(snapshot.includes(Buffer.from('京都').toString('hex').toUpperCase()));
    const source=join(cwd,'input.wpr');
    const put=text=>writeFileSync(source,text,{mode:0o600});
    const args=['import-mysql','input.wpr','--prefix','lab_','--uploads','files'];
    const inspect=fn=>{
      const db=new DatabaseSync(join(env.WP_DATA_DIR,'main.sqlite'),{readOnly:true});
      try{return fn(db);}finally{db.close();}
    };
    const rows=()=>inspect(db=>db.prepare('SELECT COUNT(*) AS n FROM wp_posts').get().n);
    run(['install']);
    copyFileSync(new URL('../wp-includes/images/w-logo-blue.png',import.meta.url),join(cwd,'files','cover.png'));
    for(const bad of [
      snapshot.replace('END-WPR-MYSQL-1\n',''),snapshot.replace('N|options|4','N|options|3'),
      snapshot.replace('R|posts|1|31','R|posts|1|32'),snapshot.replace(/^R\|postmeta\|2\|.*\n/m,'')
    ]){
      assert.notEqual(bad,snapshot);
      put(bad);run(args,true);assert.equal(rows(),0);
    }
    put(snapshot);
    run(['import-mysql','input.wpr'],true);
    run(['plugin-inventory','mysql','input.wpr','--prefix','lab_'],true);
    const preview=JSON.parse(run([...args,'--settings','--dry-run']));
    assert.equal(preview.content.created,3);
    assert.equal(preview.content.images_created,1);
    assert.equal(preview.revisions,1);
    assert.equal(rows(),0);
    const applied=JSON.parse(run([...args,'--settings']));
    assert.equal(applied.content.created,3);
    assert.equal(applied.content.comments_created,2);
    assert.equal(applied.content.protected_made_private,1);
    assert.equal(rows(),3);
    inspect(db=>{
      const story=db.prepare('SELECT post_title,post_date,post_content,featured_media FROM wp_posts WHERE ID=101').get();
      assert.equal(story.post_title,'報告 🍵');
      assert.equal(story.post_date,'2026-02-03 00:45:10');
      assert.equal(story.post_content,"<p>京都 &amp; tea</p>\n<p>It's \\ready</p>");
      assert.equal(story.featured_media,104);
      assert.equal(db.prepare('SELECT post_status FROM wp_posts WHERE ID=102').get().post_status,'private');
      assert.deepEqual(db.prepare("SELECT meta_value FROM wp_postmeta WHERE post_id=101 AND meta_key='repeat' ORDER BY meta_id").all().map(r=>r.meta_value),
        ['日本語','a:1:{s:1:"v";s:9:"日本語";}']);
      assert.equal(db.prepare("SELECT COUNT(*) AS n FROM wp_comments WHERE comment_parent>0").get().n,1);
    });
    const audit=['audit-import','mysql','input.wpr','--prefix','lab_','--settings','--uploads','files','--strict'];
    const proof=JSON.parse(run(audit));
    assert.equal(proof.needs_review,false);
    assert.equal(proof.checks.checked_items,3);
    assert.equal(proof.checks.checked_originals,1);
    const repeated=JSON.parse(run(args));
    assert.equal(repeated.content.skipped_existing,3);
    assert.equal(repeated.content.created,0);
    assert.deepEqual(JSON.parse(run(audit)),proof);
    await withLoopback(binary,cwd,env,async guest=>{
      const item=JSON.parse(await guest('/wp-json/wp/v2/posts/101',200));
      assert.equal(item.title.rendered,'報告 🍵');
      assert.equal(item.featured_media,104);
      const uri=new URL(item.link);
      const page=await guest(uri.pathname+uri.search,200);
      assert.match(page,/京都/);assert.doesNotMatch(page,/Internal draft|OMIT_/);
      await guest('/wp-json/wp/v2/pages/102',404);
    });
    // No data rows at all when a selected source table lacks InnoDB isolation.
    const downgraded=query("USE wpr;\nALTER TABLE lab_termmeta ENGINE=MyISAM;\nSELECT ENGINE FROM information_schema.TABLES WHERE TABLE_SCHEMA='wpr' AND TABLE_NAME='lab_termmeta';");
    assert.match(downgraded,/MyISAM/);
    const unsuitable=capture();
    assert.match(unsuitable,/^WPR-MYSQL-1\|lab_\|9\n/);
    assert.doesNotMatch(unsuitable,/^R\|/m);
    put(unsuitable);run(args,true);assert.equal(rows(),3);
  });
});
