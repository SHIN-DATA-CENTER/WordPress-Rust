// One targeted edit per pinned block name, through the PHP-free executable.
// This checks saved-source transport and recovery, not browser visual parity.
import { strict as assert } from 'node:assert';
import { spawnSync } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { mkdtempDisposableSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join,resolve } from 'node:path';
import test from 'node:test';
import { outlineCases, structuralCases } from './outline-cases.mjs';
import { withLoopback } from './loopback.mjs';
import { parseDocument } from './pinned-parser.mjs';

// These are intentionally shared document markers, not one assertion of
// visual compatibility per block. The source editor still checks every name.
const publicChecks = {
  text:['A winter walk','昼の光 &amp; the <em>blue</em> sky','wp-block-separator'],
  typography:['5 &lt; 12','09:22','Icy stream','<mfrac><mi>a</mi><mi>b</mi></mfrac>'],
  quotes:['wp-block-quote','wp-block-pullquote','wp-block-details','West along the ridge'],
  lists:['wp-block-list','Approach','Return','wp-block-table','Forest'],
  layouts:['wp-block-group','wp-block-columns','A steep climb','A slower path','wp-block-button__link'],
  photos:['wp-block-gallery','Trail near river','wp-block-cover','Skyline','wp-block-media-text'],
  media:['<audio','<video','/media/guide.pdf','wp-block-embed','https://example.invalid/trail/'],
  interactions:['wp-block-tabs','wp-block-tab-panel','Today','Tomorrow','wp-block-accordion','By train'],
  navigation:['/trails/hills/','Highlands','wp-block-breadcrumbs'],
  site:['wp-block-site-title','wp-block-loginout','Find a trail','wp-block-icon','wp-block-social-links'],
  related:['wp-block-archives','wp-block-calendar','wp-block-categories','wp-block-latest-posts'],
  query:['wp-block-query-total','wp-block-post-template','wp-block-post-excerpt','wp-block-read-more','wp-block-query-pagination'],
  terms:['wp-block-term-template','wp-block-term-name','Uncategorized','wp-block-term-count'],
  post:['wp-block-post-time-to-read','wp-block-post-terms','post-navigation-link-previous','wp-block-post-comments-link'],
  authors:['wp-block-post-author','wp-block-avatar','editor-drill'],
  comments:['Edit this paragraph.'], // The interactive thread belongs only on public HTML.
  references:['Park name'],         // Unresolved references do not expose another record.
  legacy:['Out of season','wp-caption','Autumn','North','South','<span>Outdoor</span>']
};

function publicOutput(group,name,id,body,rest){
  assert.ok(publicChecks[group],group);
  for(const [channel,html] of [['web',body],['rest',rest]]){
    const expected=[...publicChecks[group]];
    if(group==='navigation'){
      // Editing the navigation block itself explicitly selects overlayMenu:never.
      assert.equal(html.includes('wpr-nav-disclosure'),name!=='core/navigation',name+': disclosure state');
      expected.push(name==='core/navigation-link'?'>About us</a>':'>About</a>');
    }
    if(group==='legacy')expected.push(name==='core/freeform'?'An earlier account':'From our archive');
    if(group==='text' && channel==='web'){
      // This fixture deliberately requests no teaser after a More marker.
      assert.ok(!html.includes('A winter walk'),name+': hidden lead');
      expected.splice(0,expected.length,'<span id="more-'+id+'"></span>');
    }
    if(group==='post'){
      expected.push('First page');
      if(channel==='web'){
        assert.ok(!html.includes('Second page'),name+': first article page');
        expected.push('class="page-links"');
      }else expected.push('Second page');
    }
    for(const marker of expected)assert.ok(html.includes(marker),name+' ('+channel+'): missing '+marker);
    for(const privateText of ['wpr-control-','試作 · core/']){
      assert.ok(!html.includes(privateText),name+' ('+channel+'): exposed editor data');
    }
    if(group==='comments' && channel==='web')assert.ok(html.includes('id="commentform"'),name+': comment form');
    if(group==='comments' && channel==='rest')assert.ok(!html.includes('<form'),name+': no private comment form');
    if(group==='related')assert.ok(!html.includes('example.invalid/feed'),name+': external feed not hydrated');
  }
}

test('115 saved shapes and fourteen list operations: edit → working copy → save → process restart → revision restore',async t=>{
  const binary=resolve(process.env.WPR_BIN||join(import.meta.dirname,'..','target','debug',
    process.platform==='win32'?'wordpress-rust.exe':'wordpress-rust'));
  const temp=mkdtempDisposableSync(join(tmpdir(),'wpr-outline-'));
  t.after(()=>temp.remove());
  const cwd=temp.path;
  const env=Object.fromEntries(Object.entries(process.env)
    .filter(([key])=>!key.toUpperCase().startsWith('WP_')));
  Object.assign(env,{
    WP_ORIGIN:'http://127.0.0.1:8787',WP_LISTEN:'127.0.0.1:0',
    WP_DATA_DIR:join(cwd,'data'),WP_SITE:''
  });
  const loginName='editor-drill';
  const password=randomUUID();
  const installed=spawnSync(binary,['install'],{cwd,windowsHide:true,encoding:'utf8',timeout:30000,
    env:{...env,WP_ADMIN_USER:loginName,WP_ADMIN_PASSWORD:password,
      WP_TITLE:'Isolated block edits',WP_ADMIN_EMAIL:'drill@example.test',WP_EMPTY:'1'}});
  if(installed.error)throw installed.error;
  assert.equal(installed.status,0,installed.stderr);
  const items=[];
  await withLoopback(binary,cwd,env,async(guest,login)=>{
    const api=await login(loginName,password);
    const found=await api('block-types/core?_fields=name,is_dynamic');
    assert.equal(found.length,115);
    assert.ok(found.every(row=>typeof row.is_dynamic==='boolean'));
    const cases=outlineCases(found);
    assert.equal(cases.length,115);
    assert.ok(cases.every(row=>['native','saved','context','unsupported','feed'].includes(row.review)));
    assert.deepEqual(cases.filter(row=>row.review==='feed').map(row=>row.name),['core/rss']);
    const requiringReview=cases.filter(row=>row.review==='unsupported').map(row=>row.name);
    assert.deepEqual(new Set(requiringReview),new Set([
      'core/legacy-widget','core/widget-group','core/missing',
      'core/template-part','core/page-list-item','core/comment-edit-link'
    ]));
    assert.deepEqual(new Set(cases.map(row=>row.group)),new Set(Object.keys(publicChecks)));
    assert.deepEqual(new Set(found.map(b=>b.name)),new Set(cases.map(b=>b.name)));
    const edits=structuralCases();
    assert.equal(edits.length,14);
    for(const {name,group,source,edited,rendered} of [...cases,...edits]){
      const draft=await api('posts',{status:'draft',title:'Probe '+name,content:source},201);
      const item='posts/'+draft.id;
      assert.equal(draft.content.raw,source,name);
      const copy=await api(item+'/autosaves',{version:draft.version,autosave_id:0,content:edited},201);
      assert.equal(copy.content.raw,edited,name);
      const listing=await api(item+'/autosaves');
      assert.equal(listing[0].content.raw,edited,name);
      const saved=await api(item,{version:draft.version,autosave_id:copy.id,content:edited});
      assert.equal(saved.content.raw,edited,name);
      assert.equal(saved.status,'draft',name);
      assert.equal(typeof saved.content.rendered,'string',name);
      await guest('/wp-json/wp/v2/'+item,404);
      if(rendered)assert.ok(saved.content.rendered.includes(rendered),name+': '+saved.content.rendered);
      items.push({name,group,item,source,edited,rendered,version:saved.version});
    }
  });
  await withLoopback(binary,cwd,env,async(guest,login)=>{
    const api=await login(loginName,password);
    for(const {name,group,item,source,edited,rendered,version} of items){
      const current=await api(item+'?context=edit');
      assert.equal(current.content.raw,edited,name);
      assert.deepEqual(parseDocument(current.content.raw),parseDocument(edited),name);
      assert.equal(current.version,version,name);
      if(rendered)assert.ok(current.content.rendered.includes(rendered),name);
      if(group||rendered){
        // Publish only a separate synthetic clone on the loopback test fixture;
        // the original working draft must remain private and restorable.
        const pub=await api('posts',{status:'publish',title:'Rendered '+name,content:edited,comment_status:'open'},201);
        assert.equal(pub.content.raw,edited,name+': clone raw source');
        const uri=new URL(pub.link);
        const body=await guest(uri.pathname+uri.search,200);
        const publicItem=JSON.parse(await guest('/wp-json/wp/v2/posts/'+pub.id,200));
        assert.ok(!('raw' in publicItem.content),name+': no source in public REST');
        if(group){
          publicOutput(group,name,pub.id,body,publicItem.content.rendered);
          if(group==='post'){
            const later=await guest(uri.pathname+'2/',200);
            assert.ok(later.includes('Second page')&&!later.includes('First page'),name+': continuation');
          }
        }else{
          assert.ok(body.includes(rendered),name+': public rendering');
          assert.ok(publicItem.content.rendered.includes(rendered),name+': public REST');
        }
      }
      assert.deepEqual(await api(item+'/autosaves'),[],name);
      const [revision]=await api(item+'/revisions');
      assert.equal(revision.content.raw,source,name);
      const restored=await api(item+'/revisions/'+revision.id+'/restore',{version});
      assert.equal(restored.content.raw,source,name);
      assert.equal(restored.status,'draft',name);
      await guest('/wp-json/wp/v2/'+item,404);
    }
  });
  t.diagnostic('108 metadata.name edits, 7 explicit source edits and 14 outline edits. 115 edited clones tested with 18 sets of public HTML and REST markers, plus 11 outline clones. No PHP or visual browser comparison.');
});
