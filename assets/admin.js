'use strict';
(() => {
  const { page, root, role, nonce } = document.body.dataset;
  const panel = document.querySelector('#panel');
  const strings=JSON.parse(document.body.dataset[page+'Catalog'] || '{}');
  const t=message=>Object.hasOwn(strings,message) ? strings[message] : message;
  const editorLang=page==='editor'&&document.body.dataset.editorCatalog?'ja':'en';
  const editorError=message=>Object.assign(new Error(message),{editorMessage:true});
  // Callback replacements preserve literal $ sequences in an author's label.
  const listMessage=(key,label)=>t(key).replace('{block}',()=>label);
  const listNotice=(key,label)=>show(listMessage(key,label),false,editorLang);
  const notification = document.querySelector('#notice');
  const params = new URLSearchParams(location.search);
  const admin = root + '/wp-admin/';
  const endpoints = root + '/wp-json/wp/v2/';
  const canWrite = role !== 'subscriber';
  const canPublish = ['author', 'editor', 'administrator'].includes(role);
  const canEdit = ['editor', 'administrator'].includes(role);
  const isAdmin = role === 'administrator';
  const e = value => String(value ?? '').replace(/[&<>"']/g, ch => ({
    '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;'
  })[ch]);
  const url = (path, q = {}) => path + '?' + new URLSearchParams(q);
  const shortDate = date => String(date).replace('T', ' ').slice(0, 16);
  const title = text => `<h1>${e(text)}</h1>`;
  const pill = text => `<span class="pill">${e(text)}</span>`;
  const link = (to, text, cls = '') => `<a class="${cls}" href="${e(to)}">${e(text)}</a>`;
  const button = (action, text, cls = 'outline') =>
    `<button type="button" class="${cls}" data-action="${e(action)}">${e(text)}</button>`;
  const option = (value, label, selected) => `<option value="${e(value)}" ${String(value) === String(selected) ? 'selected' : ''}>${e(label)}</option>`;
  const select = (name, label, choices, selected) => `<label>${e(label)}<select name="${e(name)}">
    ${choices.map(([k, v]) => option(k, v, selected)).join('')}</select></label>`;
  const input = (name, label, value = '', type = 'text', attrs = '') =>
    `<label>${e(label)}<input name="${e(name)}" type="${type}" value="${e(value)}" ${attrs}></label>`;
  const textarea = (name, label, value = '', rows = 4) =>
    `<label>${e(label)}<textarea name="${e(name)}" rows="${rows}">${e(value)}</textarea></label>`;
  const intro = (name, actions = '') => `<div class="topline">${title(name)}<div class="actions">${actions}</div></div>`;
  const table = (headings, rows) => `<div class="table-scroll"><table><thead><tr>
    ${headings.map(h => `<th scope="col">${e(h)}</th>`).join('')}</tr></thead><tbody>
    ${rows.length ? rows.join('') : `<tr><td colspan="${headings.length}">${e(t('No items found.'))}</td></tr>`}</tbody></table></div>`;
  const row = cells => `<tr>${cells.map(cell => `<td>${cell}</td>`).join('')}</tr>`;
  function show(message = '', fail = false, lang = 'en') {
    notification.lang = lang;
    notification.textContent = message;
    notification.className = fail ? 'error' : 'success';
  }
  async function call(route, body, method = body === undefined ? 'GET' : 'POST', headers = {}) {
    const request = { method, headers: { 'X-WP-Nonce': nonce, ...headers } };
    if (body instanceof File || body instanceof FormData) {
      request.body = body;
    } else if (body !== undefined) {
      request.headers['Content-Type'] = 'application/json';
      request.body = JSON.stringify(body);
    }
    const response = await fetch(endpoints + route, request);
    const json = await response.json().catch(() => ({}));
    if (!response.ok) throw Object.assign(new Error(json.message || `Request failed (${response.status}).`), {status:response.status});
    return { data: json, count: Number(response.headers.get('X-WP-Total')), pages: Number(response.headers.get('X-WP-TotalPages')) };
  }
  const get = async route => (await call(route)).data;
  const act = async fn => {
    show();
    try { await fn(); } catch (err) {
      if(err.editorMessage===true&&page==='editor')show(t(err.message),true,editorLang);
      else show(err.message,true);
    }
  };
  function submit(selector, fn) {
    panel.querySelector(selector)?.addEventListener('submit', event => {
      event.preventDefault();
      const form = event.currentTarget;
      if (form.dataset.busy) return;
      const body = Object.fromEntries(new FormData(form));
      form.dataset.busy = 'true';
      act(() => fn(body, form, event.submitter)).finally(() => { delete form.dataset.busy; });
    });
  }
  function handle(fn) {
    panel.onclick = event => {
      const el = event.target.closest('[data-action]');
      if (el) act(() => fn(...el.dataset.action.split(':')));
    };
  }
  function nav(pages) {
    const n = Number(params.get('paged') || 1);
    const to = i => { const q = new URLSearchParams(params); q.set('paged', String(i)); return location.pathname + '?' + q; };
    if (pages < 2) return '';
    return `<nav class="pagination">${n > 1 ? link(to(n - 1), t('← Previous')) : ''}<span>${n} / ${pages}</span>${n < pages ? link(to(n + 1), t('Next →')) : ''}</nav>`;
  }
  const editUrl = (type, id = '') => url(admin + (id ? 'post.php' : 'post-new.php'), { post_type: type, post: id });
  async function network() {
    const filter = params.get('archived') || '';
    const search = params.get('search') || '';
    const q = {page:params.get('paged') || 1,per_page:20,search};
    if (filter) q.archived=filter;
    const {data, pages, count} = await call(url('network/sites', q));
    const home=admin+'network/sites.php';
    const confirmation=input('current_password','Confirm your primary-site password','','password','autocomplete="current-password" required');
    const items=data.map((site,i)=>row([
      site.archived ? e(site.title) : link(site.url,site.title),
      e(site.primary?'/':'/sites/'+site.slug+'/'),
      pill(site.primary?'Primary':site.archived?'Archived':'Active'),
      e(site.theme), e(site.users), e(site.published_posts), e(site.scheduled),
      site.primary?'':button('toggle:'+i,site.archived?'Unarchive':'Archive')
    ]));
    panel.innerHTML=intro('Network sites',pill(count+' sites'))+`
      <p>Each site has separate logins, media and settings. Network access does not sign you into another site.</p>
      <form method="get" action="${e(home)}" class="actions">
        ${input('search','Title or path',search,'search')}
        ${select('archived','State',[['','All sites'],['false','Active'],['true','Archived']],filter)}
        <button>Filter</button>${link(home,'Clear')}
      </form>
      <section id="network-confirm" aria-live="polite"></section>
      ${table(['Site','Path','State','Theme','Users','Posts','Scheduled',''],items)}
      ${nav(pages)}
      <details class="card"><summary>Create a site</summary>
        <form id="create-site" method="post" autocomplete="off">
          ${input('slug','Path after /sites/','','text','pattern="[a-z0-9][a-z0-9\\-]{0,47}" maxlength="48" required')}
          ${input('title','Title','','text','maxlength="250" required')}
          ${input('user','New site administrator','','text','autocomplete="off" required')}
          ${input('email','Administrator email','','email','required')}
          ${input('password','New, unique site password (12+ characters)','','password','autocomplete="new-password" minlength="12" required')}
          <p>No invitation is sent. The new site has no starter posts.</p>
          ${confirmation}
          <button>Create site</button>
        </form>
      </details>`;
    submit('#create-site',async (body,form)=>{
      body.empty=true;
      form.querySelectorAll('input[type=password]').forEach(el=>{el.value='';});
      const {data:created} = await call('network/sites',body);
      await network();
      show('Created '+created.url+' Sign in separately at '+created.url+'wp-login.php');
    });
    handle((action,index)=>{
      const target=panel.querySelector('#network-confirm');
      if(action==='cancel'){target.replaceChildren();return;}
      const site=data[Number(index)];
      if(action!=='toggle'||!site||site.primary)return;
      const label=site.archived?'Unarchive':'Archive';
      target.innerHTML=`<form method="post" id="toggle-site" class="card">
        <h2>${label} ${e(site.title)}?</h2><p>${e(site.url)}</p>
        <p>${site.archived?'Scheduled posts that are due will publish on the next cron run.':'The public site and dashboard will stop responding with content. Scheduled publishing will pause.'} Sessions, reset links and post access grants will expire. Content is retained.</p>
        ${confirmation}<div class="actions"><button>${label} site</button>${button('cancel','Cancel')}</div></form>`;
      target.querySelector('input').focus();
      submit('#toggle-site',async (body,form)=>{
        form.reset();
        await call('network/sites/'+encodeURIComponent(site.slug),{...body,version:site.version,archived:!site.archived});
        await network();
        show(site.archived?'Site unarchived.':'Site archived.');
      });
    });
  }
  async function dashboard() {
    const [posts, pages, comments] = await Promise.all([
      call('posts?per_page=6&_fields=id,title,status,date,link'),
      call('pages?per_page=1&_fields=id'),
      call('comments?per_page=1&_fields=id')
    ]);
    const stats = [[posts.count,'Published posts'],[pages.count,'Pages'],[comments.count,'Comments']];
    panel.innerHTML = intro(t('Overview'), canWrite ? link(editUrl('post'), t('+ New post'), 'button') : '') +
      `<div class="stats">${stats.map(([n,label]) => `<article><span>${e(t(label))}</span><strong>${n}</strong></article>`).join('')}</div>
      <h2>${e(t('Recently published'))}</h2>` + table([t('Title'),t('Published'),''], posts.data.map(post =>
        row([link(post.link, decode(post.title.rendered) || t('(no title)')),e(shortDate(post.date)),link(post.link,t('View ↗'))])));
  }
  function decode(s) {
    return String(s).replace(/&(amp|lt|gt|quot|#39);/g, (_, name) => ({ amp:'&',lt:'<',gt:'>',quot:'"','#39':"'" })[name]);
  }
  const contentKinds = { post:['posts','post','Posts'], page:['pages','page','Pages'], wp_block:['blocks','pattern','Patterns'], wp_navigation:['navigation','menu','Navigation'] };
  // Never expose permanent deletion in this menu. The endpoint still checks the
  // session nonce, role and ownership for each selected version independently.
  function listActions(trash) {
    if (trash) return new Map([['restore','Restore as draft']]);
    const actions = new Map([['draft','Change to draft'],['pending','Submit for review']]);
    if (canPublish) {
      actions.set('private','Make private');
      actions.set('publish','Publish');
    }
    actions.set('trash','Move to trash');
    return actions;
  }
  function bulkControls(actions) {
    return `<div class="bulk-controls" role="group" aria-label="Bulk actions">
      <label class="check"><input type="checkbox" data-bulk-all>Select visible</label>
      <span role="status" data-bulk-count></span>
      ${select('bulk_action','Bulk action',[['','Choose an action'],...actions],'')}
      <button type="button" data-bulk-apply disabled>Apply</button>
      <button type="button" class="outline" data-bulk-clear disabled>Clear selection</button>
    </div>`;
  }
  function bindBulk(rows, actions, run) {
    const all = panel.querySelector('[data-bulk-all]');
    const choice = panel.querySelector('[name="bulk_action"]');
    const count = panel.querySelector('[data-bulk-count]');
    const apply = panel.querySelector('[data-bulk-apply]');
    const clear = panel.querySelector('[data-bulk-clear]');
    const checks = [...panel.querySelectorAll('[data-bulk-row]')];
    const selected = () => rows.filter((p,i) => checks[i].checked);
    function sync() {
      const n = selected().length;
      all.checked = n === rows.length;
      all.indeterminate = n > 0 && n < rows.length;
      count.textContent = n+' of '+rows.length+' selected';
      clear.disabled = !n;
      apply.disabled = !n || !actions.has(choice.value);
    }
    function choose(checked) {
      for (const box of checks) box.checked = checked;
      sync();
    }
    for (const box of checks) box.addEventListener('change',sync);
    choice.addEventListener('change',sync);
    all.addEventListener('change',() => choose(all.checked));
    clear.addEventListener('click',() => { choose(false); all.focus(); });
    apply.addEventListener('click',() => {
      const op = choice.value, items = selected();
      if (items.length && actions.has(op)) act(() => run(op,items,actions.get(op)));
    });
    sync();
  }
  function patternFiles(){
    return `<section class="card"><h2>Import a WordPress pattern</h2>
      <p>Select a standalone JSON pattern (up to 1 MiB). Check its links and contents before publishing. Imports create drafts only.</p>
      <label>Pattern file<input type="file" accept=".json,application/json" data-pattern-file></label>
      <div class="actions">${button('pattern-review','Review file')}</div>
      <div data-pattern-report role="status" tabindex="-1"></div></section>`;
  }
  function bindPatternFiles(){
    const input=panel.querySelector('[data-pattern-file]');
    const report=panel.querySelector('[data-pattern-report]');
    let plan;
    function clear(){plan=undefined;report.textContent='';}
    input.addEventListener('change',clear);
    return async op=>{
      const file=input.files[0];
      if(op==='pattern-review'){
        clear();
        if(!file||!file.size||file.size>1048576||!file.name.toLowerCase().endsWith('.json')){
          throw new Error('Select a .json file of up to 1 MiB.');
        }
        const json=new TextDecoder('utf-8',{fatal:true,ignoreBOM:true}).decode(await file.arrayBuffer());
        if(input.files[0]!==file)return;
        const {data}=await call('blocks/wpr-pattern-import',{json});
        if(input.files[0]!==file||panel.querySelector('[data-pattern-report]')!==report)return;
        if(data.dry_run!==true||!(/^[a-f0-9]{64}$/).test(data.plan_sha256)||!Number.isSafeInteger(data.blocks)){
          throw new Error('Unable to verify the preview.');
        }
        const preview=JSON.parse(json);
        const title=`<strong>${e(data.title)}</strong> · ${data.blocks} blocks · ${e(data.syncStatus||'synced')}`;
        if(data.existing&&Number.isSafeInteger(data.id)){
          report.innerHTML=`<p>${title}</p><p>Already imported. ${link(editUrl('wp_block',data.id),'Review existing pattern')}</p>`;
        }else{
          report.innerHTML=`<p>${title}</p><details><summary>Review source</summary><pre>${e(preview.content)}</pre></details>
            <p><code>${e(data.plan_sha256)}</code></p>${button('pattern-apply','Create draft')}`;
          plan={file,json,apply:data.plan_sha256};
        }
        report.focus();
        return;
      }
      if(!plan||plan.file!==file)throw new Error('Review the selected file first.');
      const {json,apply}=plan;
      clear();
      const {data}=await call('blocks/wpr-pattern-import',{json,apply});
      if(data.dry_run!==false||data.plan_sha256!==apply||!Number.isSafeInteger(data.id)||data.id<1){
        throw new Error('Draft not confirmed. Review the pattern list before trying again.');
      }
      if(input.files[0]===file){
        report.innerHTML=`<p>${data.existing?'Already imported.':'Draft created.'} ${link(editUrl('wp_block',data.id),'Open pattern')}</p>`;
        report.focus();
      }else show('Import completed. Refresh the pattern list.');
    };
  }
  async function exportPattern(item){
    if(!Number.isSafeInteger(item.version)||item.version<1)throw new Error('Refresh before exporting.');
    const data=await get(url('blocks/'+item.id+'/wpr-pattern-export',{version:item.version}));
    if(data.__file!=='wp_block'||typeof data.content!=='string'||typeof data.title!=='string'||!['','unsynced','partial'].includes(data.syncStatus)){
      throw new Error('Unable to verify pattern JSON.');
    }
    // Recreate exactly the portable fields in the order of the core JS exporter.
    const {__file,title,content,syncStatus}=data;
    const file=new Blob([JSON.stringify({__file,title,content,syncStatus},null,2)],{type:'application/json'});
    const href=URL.createObjectURL(file);
    const a=document.createElement('a');
    a.href=href;a.download='pattern-'+item.id+'.json';
    document.body.append(a);
    try{a.click();}finally{a.remove();setTimeout(()=>URL.revokeObjectURL(href),1000);}
  }
  async function posts() {
    const type=page==='custom_posts' ? params.get('post_type') : Object.keys(contentKinds).find(key=>contentKinds[key][0]===page);
    const details=await get('types/'+encodeURIComponent(type));
    const endpoint=details.rest_base;
    const heading=details.name;
    const canView=type!=='wp_navigation' && type!=='wp_block';
    const managed = page === 'posts' || page === 'pages';
    const exchange=page==='blocks'&&canEdit;
    let patternAction;
    const status = params.get('post_status') || 'any';
    const search = params.get('s') || '';
    const fields = 'id,title,status,modified,link' + (managed ? ',version,parent' : exchange ? ',version' : '');
    const { data, count, pages } = await call(url(endpoint, { context: 'edit', per_page: 20, page: params.get('paged') || 1, status, search, _fields: fields }));
    const statuses = [['any','All'],['publish','Published'],['draft','Draft'],['pending','Pending review'],['future','Scheduled'],['private','Private'],['trash','Trash']];
    let busy = false;
    const removed = new Set();
    // Keep the original page on partial failure: refreshing after every write
    // could move the failed rows off screen or silently adopt a newer version.
    function draw(errors = new Map()) {
      const rows = data.filter(p => !removed.has(p.id));
      const bulk = managed && rows.length && rows.every(p => (p.status === 'trash') === (status === 'trash'));
      const actions = listActions(status === 'trash');
      const total = count-removed.size;
      const last = removed.size ? Math.max(1, Math.ceil(total/20)) : pages;
      const refresh = new URLSearchParams(params);
      if (Number(params.get('paged')) > last) refresh.set('paged',last);
      panel.innerHTML = intro(heading + ' (' + total + ')',(details.archive?link(details.archive,'View archive ↗'):'')+link(editUrl(type),'+ Add new','button')) +
        `<form class="filter" method="get"><input type="hidden" name="post_type" value="${e(type)}">
        ${select('post_status','Status',statuses,status)}${input('s','Search',search,'search')}<button class="outline">Filter</button></form>` +
        (removed.size ? `<p>${link(url(admin+'edit.php',refresh),'Refresh the filtered list')}</p>` : '') +
        (exchange ? patternFiles() : '') +
        (bulk ? bulkControls(actions) : '') +
        table([...(bulk ? ['Select'] : []),'Title','Status','Last change','Actions'],rows.map(p => {
          const name = p.title.raw || '(untitled)';
          const error = errors.get(p.id);
          const check = `<input type="checkbox" data-bulk-row="${p.id}" aria-label="${e('Select '+name+' (#'+p.id+')')}"${error ? ` checked aria-describedby="bulk-error-${p.id}"` : ''}>`;
          return row([
            ...(bulk ? [check] : []),
            (p.status === 'trash' ? e(name) : link(editUrl(type,p.id),name)) +
              (error ? `<small id="bulk-error-${p.id}" class="bulk-error">${e(error)}</small>` : ''),
            pill(p.status),e(shortDate(p.modified)),
            p.status === 'trash' ? button('restore:'+p.id,'Restore')+' '+button('purge:'+p.id,'Delete permanently','danger') :
              (exchange&&['publish','draft'].includes(p.status)?button('pattern-export:'+p.id,'Export JSON')+' ':'')+
              (canView ? link(p.link,'View')+' ': '')+button('trash:'+p.id,'Trash','danger')
          ]);
        })) + (Number(params.get('paged')) > last ? '' : nav(last));
      if (exchange)patternAction=bindPatternFiles();
      if (bulk) bindBulk(rows, actions, batch);
    }
    function guard(p) {
      if (!managed) return {};
      if (!Number.isSafeInteger(p.id) || p.id < 1 || !Number.isSafeInteger(p.version) || p.version < 1)
        throw new Error('Missing or invalid item version. Reload this list.');
      return {version:p.version};
    }
    async function change(p,op) {
      const resource = endpoint+'/'+p.id;
      const version = guard(p);
      // Never send autosave_id, content, passwords or local timestamps.
      if (op === 'trash') return (await call(managed ? url(resource,version) : resource,undefined,'DELETE')).data;
      return (await call(resource,{status:op==='restore'?'draft':op,...version})).data;
    }
    async function batch(op,items,label) {
      if (busy) return;
      const object = items.length === 1 ? type : page;
      if (!confirm(`${label}: ${items.length} selected ${object}?\nThis changes saved versions only. Working copies stay separate.`)) return;
      busy = true;
      panel.setAttribute('aria-busy','true');
      for (const control of panel.querySelectorAll('button, input, select')) control.disabled = true;
      const failed = new Map();
      let changed = 0, skipped = 0, scheduled = 0;
      try {
        const pending = new Map(items.map(p => [p.id,p]));
        while (pending.size) {
          // Restoring a child before a selected parent fails parent validation.
          const next = pending.values().next().value;
          const p = op === 'restore' && type === 'page'
            ? [...pending.values()].find(item => !pending.has(item.parent)) || next : next;
          pending.delete(p.id);
          if (op === p.status) { skipped++; continue; }
          try {
            const saved = await change(p,op);
            const expected = op === 'restore' ? 'draft' : op;
            const future = op === 'publish' && saved?.status === 'future';
            if (saved?.id !== p.id || !Number.isSafeInteger(saved.version) || saved.version <= p.version ||
                (saved.status !== expected && !future))
              throw new Error('Result not confirmed. Refresh before retrying.');
            if (future) scheduled++;
            p.version = saved.version;
            p.status = saved.status;
            p.modified = saved.modified ?? p.modified;
            p.link = saved.link ?? p.link;
            if (op === 'trash' || op === 'restore' || (status !== 'any' && !status.split(',').includes(p.status)))
              removed.add(p.id);
            changed++;
          } catch (err) {
            failed.set(p.id, err.message || 'Request failed. Refresh before retrying.');
          }
        }
      } finally {
        busy = false;
        draw(failed);
        panel.setAttribute('aria-busy','false');
      }
      show(`${changed} updated · ${skipped} already matched · ${failed.size} failed.` +
        (scheduled ? ` ${scheduled} scheduled for a future date.` : '') +
        (failed.size ? ' Failed items remain selected. Review the messages below.' : ''), failed.size > 0);
      (panel.querySelector('[data-bulk-row]:checked') || panel.querySelector('[data-bulk-all]') || panel.querySelector('[name="s"]'))?.focus();
    }
    draw();
    handle(async (op,id) => {
      if(busy)return;
      if(exchange&&['pattern-review','pattern-apply'].includes(op)){
        busy=true;
        try{await patternAction(op);}finally{busy=false;}
        return;
      }
      const item = data.find(p => String(p.id) === id);
      if (!item || removed.has(item.id)) return;
      if(exchange&&op==='pattern-export'){
        busy=true;
        try{await exportPattern(item);}finally{busy=false;}
        return;
      }
      const allowed = item.status === 'trash' ? ['restore','purge'] : ['trash'];
      if (!allowed.includes(op)) return;
      if (op !== 'restore' && !confirm(op === 'purge' ? 'Permanently delete this item?' : 'Move this item to the trash?')) return;
      busy = true;
      try {
        if (op === 'purge') await call(url(endpoint+'/'+id,{force:true,...guard(item)}),undefined,'DELETE');
        else await change(item,op);
        await posts();
      } finally { busy = false; }
    });
  }
  const imageFields='id,status,media_type,title,source_url,alt_text,media_details.sizes.thumbnail.source_url';
  function localImagePath(value){
    if(typeof value!=='string'||!value)return false;
    try{
      const path=new URL(value,location.origin);
      const base=root+'/wp-content/uploads/';
      if(path.origin!==location.origin||!/^https?:$/.test(path.protocol)||path.username||path.password||
         path.search||path.hash||!path.pathname.startsWith(base))return false;
      const leaf=decodeURIComponent(path.pathname.slice(base.length));
      return /^[\p{L}\p{N}_-]+\.(?:jpe?g|png|gif|webp)$/iu.test(leaf);
    }catch{return false;}
  }
  function usableImage(item){
    return Number.isSafeInteger(item?.id)&&item.id>0&&item.status==='inherit'&&
      item.media_type==='image'&&localImagePath(item.source_url);
  }
  const imageLabel=entry=>decode(entry.title?.rendered||'')||t('Image #{id}').replace('{id}',entry.id);
  function featuredChoices(photos,current){
    const list=[[0,t('None')],...photos.map(item=>[item.id,imageLabel(item)])];
    // A title-only save must not clear a selection outside the first REST page.
    if(current&&!list.some(([id])=>id===current)){
      list.push([current,'#'+current+t(' (keep current image)')]);
    }
    return select('featured_media',t('Featured image'),list,current);
  }
  function iconTools(){
    return `<details class="image-picker" data-icon-picker><summary>${e(t('Choose an icon'))}</summary>
      <p>${e(t('Search English names or keywords, or leave blank to see all icons. Insertions switch to source and append a block.'))}</p>
      <div class="actions"><label>${e(t('Search icons'))}<input data-icon-field data-icon-search type="search" maxlength="120"></label>
      ${button('icons-search',t('Search icons'))}</div>
      <label>${e(t('Accessible label (leave blank for decoration)'))}<input data-icon-field data-icon-label type="text" maxlength="256" autocomplete="off"></label>
      <p role="status" data-icon-status></p>
      <div class="icon-grid" data-icon-list></div></details>`;
  }
  function iconPicker(form){
    const box=form.querySelector('[data-icon-picker]');
    const search=box?.querySelector?.('[data-icon-search]');
    if(!search)return null;
    const label=box.querySelector('[data-icon-label]');
    const status=box.querySelector('[data-icon-status]');
    const list=box.querySelector('[data-icon-list]');
    const current=()=>panel.querySelector('#editor')===form&&!form.dataset.busy;
    const names=new Set();
    let busy=false;
    async function run(op,selected){
      if(busy||!current())return;
      if(op==='icons-search'){
        busy=true;
        names.clear();
        list.innerHTML='';
        list.setAttribute('aria-busy','true');
        status.textContent=t('Searching…');
        try{
          const query=search.value.trim();
          const {data}=await call(url('icons/core',{search:query,_fields:'name,label'}));
          if(!current()||search.value.trim()!==query){status.textContent='';return;}
          const cards=[];
          for(const icon of Array.isArray(data)?data:[]){
            if(typeof icon?.name!=='string'||!/^core\/[a-z0-9-]{1,64}$/.test(icon.name)||
               typeof icon.label!=='string'||!icon.label.trim()||names.has(icon.name))continue;
            names.add(icon.name);
            // Request only bundled artwork, never HTML or SVG from API fields.
            const path=e(root+'/assets/core-icons/'+icon.name.slice(5)+'.svg');
            cards.push(`<button type="button" class="outline" data-action="icons-append:${e(icon.name)}">
              <img width="24" height="24" loading="lazy" src="${path}" alt="">${e(icon.label)}</button>`);
            if(names.size===91)break;
          }
          list.innerHTML=cards.join('');
          status.textContent=names.size?t('Icons found: {n}').replace('{n}',names.size):t('No matching icons.');
        }catch(error){status.textContent='';throw error;}
        finally{list.setAttribute('aria-busy','false');busy=false;}
        return;
      }
      if(op!=='icons-append'||!names.has(selected))return;
      const attrs={icon:selected};
      if(label.value.trim())attrs.ariaLabel=label.value.trim();
      const encoded=JSON.stringify(attrs)
        .replaceAll('\\\\','\\u005c').replaceAll('--','\\u002d\\u002d')
        .replaceAll('<','\\u003c').replaceAll('>','\\u003e').replaceAll('&','\\u0026')
        .replaceAll('\\"','\\u0022');
      sourceMode();
      const area=form.elements.namedItem('content');
      area.value+=(area.value.trim()?'\n\n':'')+'<!-- wp:icon '+encoded+' /-->';
      area.dispatchEvent(new Event('input',{bubbles:true}));
      area.focus();area.setSelectionRange(area.value.length,area.value.length);
      label.value='';
      show(t('Icon inserted at the end. Save to keep it.'),false,editorLang);
    }
    for(const input of [search,label])input.addEventListener('keydown',event=>{
      if(event.key!=='Enter'||event.isComposing||event.keyCode===229)return;
      event.preventDefault();
      if(input===search&&!event.repeat)act(()=>run('icons-search'));
    });
    search.addEventListener('input',()=>{names.clear();list.innerHTML='';status.textContent='';});
    return run;
  }
  function imageTools(){
    return `<details class="image-picker" data-image-picker><summary>${e(t('Find library images'))}</summary>
      <p>${e(t('Search all pages of public images. Inserting adds a block at the end, not at the caret.'))}</p>
      <div class="actions"><label>${e(t('Search images'))}<input type="search" data-picture-search maxlength="500"></label>
      ${button('pictures-search',t('Search images'))}</div>
      <p role="status" data-picture-status></p>
      <div data-picture-basket></div><div data-picture-list></div></details>`;
  }
  function appendImages(form,items){
    const images=items.map(item=>({id:item.id,url:item.source_url,alt:item.alt_text||'',sizeSlug:'full',linkDestination:'none'}));
    if(unmount){
      if(!unmount.insertImages?.(images))throw editorError('The visual editor is not ready yet. Try again.');
      return;
    }
    const area=form.elements.namedItem('content');
    const bodyItems=images.map(attrs=>`<!-- wp:image ${JSON.stringify({id:attrs.id,sizeSlug:'full',linkDestination:'none'})} -->
<figure class="wp-block-image size-full"><img src="${e(attrs.url)}" alt="${e(attrs.alt)}" class="wp-image-${attrs.id}"/></figure>
<!-- /wp:image -->`).join('\n\n');
    const body=images.length===1?bodyItems:`<!-- wp:gallery {"linkTo":"none","sizeSlug":"full"} -->
<figure class="wp-block-gallery has-nested-images columns-default is-cropped">${bodyItems}</figure>
<!-- /wp:gallery -->`;
    area.value+=(area.value.trim()?'\n\n':'')+body;
    area.dispatchEvent(new Event('input',{bubbles:true}));
    area.focus();
    area.setSelectionRange(area.value.length,area.value.length);
  }
  function imagePicker(form,story){
    const box=form.querySelector('[data-image-picker]');
    const search=box.querySelector('[data-picture-search]');
    const status=box.querySelector('[data-picture-status]');
    const list=box.querySelector('[data-picture-list]');
    const featured=story?form.elements.namedItem('featured_media'):null;
    let page=0,pages=0,query='',busy=false;
    const available=new Map(),chosen=new Map();
    const basket=box.querySelector('[data-picture-basket]');
    const draw=()=>{
      basket.innerHTML=chosen.size?`<h3>${e(t('Gallery · {n} of 24').replace('{n}',chosen.size))}</h3>
        <ol>${Array.from(chosen.values(),item=>`<li>${e(imageLabel(item))} · #${item.id}
          ${button('pictures-remove:'+item.id,t('Remove'))}</li>`).join('')}</ol>
        ${chosen.size>1?button('pictures-gallery',t('Insert gallery')):'<small>'+e(t('Add another image to insert a gallery.'))+'</small>'}`:'';
    };
    const current=()=>panel.querySelector('#editor')===form&&!form.dataset.busy;
    const render=item=>{
      const preview=item.media_details?.sizes?.thumbnail?.source_url;
      const src=localImagePath(preview)?preview:item.source_url;
      return `<article><img loading="lazy" src="${e(src)}" alt="${e(item.alt_text)}">
        <span>${e(imageLabel(item))} · #${item.id}</span>
        <div class="actions">${button('pictures-append:'+item.id,t('Insert image'))}
          ${button('pictures-queue:'+item.id,t('Add to gallery'))}
          ${featured?button('pictures-feature:'+item.id,t('Set featured image')):''}</div></article>`;
    };
    async function run(op,id){
      if(busy||!current())return;
      busy=true;
      list.setAttribute('aria-busy','true');
      try{
        if(['pictures-search','pictures-prev','pictures-next'].includes(op)){
          const target=op==='pictures-search'?1:page+(op==='pictures-next'?1:-1);
          if(op!=='pictures-search'&&(!page||target<1||target>pages))return;
          const term=op==='pictures-search'?search.value.trim():query;
          const filters={status:'inherit',media_type:'image',page:target,per_page:12,_fields:imageFields};
          if(term)filters.search=term;
          status.textContent=t('Searching…');
          const result=await call(url('media',filters));
          if(!current())return;
          query=term;page=target;pages=result.pages||1;
          available.clear();
          for(const item of result.data)if(usableImage(item))available.set(item.id,item);
          status.textContent=available.size?t('Images · page {page} of {pages}').replace('{page}',page).replace('{pages}',pages):t('No matching images.');
          list.innerHTML=`<div class="image-results">${Array.from(available.values(),render).join('')}</div>
             <div class="actions">${page>1?button('pictures-prev',t('Previous images')):''}
               ${page<pages?button('pictures-next',t('Next images')):''}</div>`;
          return;
        }
        if(op==='pictures-remove'){
          chosen.delete(Number(id));draw();
          status.textContent=t('Selected images: {n}').replace('{n}',chosen.size);return;
        }
        if(op==='pictures-gallery'){
          if(chosen.size<2)return;
          const batch=Array.from(chosen.values());
          const live=await get(url('media',{status:'inherit',media_type:'image',per_page:batch.length,
            include:batch.map(item=>item.id).join(','),_fields:imageFields}));
          if(!current())return;
          const byId=new Map(live.filter(usableImage).map(item=>[item.id,item]));
          if(batch.some(item=>byId.get(item.id)?.source_url!==item.source_url)){
            status.textContent=t('An image changed or is no longer public. Remove it and search again.');
            return;
          }
          appendImages(form,batch.map(item=>byId.get(item.id)));
          chosen.clear();draw();status.textContent=t('Gallery inserted. Save to keep it.');return;
        }
        const selected=available.get(Number(id));
        if(op==='pictures-queue'&&selected){
          if(chosen.has(selected.id)){status.textContent=t('Already in the gallery.');return;}
          if(chosen.size>=24){status.textContent=t('Choose up to 24 images per gallery.');return;}
          chosen.set(selected.id,selected);draw();
          status.textContent=t('Selected images: {n}').replace('{n}',chosen.size);return;
        }
        if(!selected||!['pictures-append','pictures-feature'].includes(op))return;
        const item=await get(url('media/'+selected.id,{_fields:imageFields}));
        if(!current())return;
        if(!usableImage(item)||item.id!==selected.id||item.source_url!==selected.source_url){
          available.delete(selected.id);
          status.textContent=t('Image changed or is no longer public. Search again.');
          return;
        }
        if(op==='pictures-append'){
          appendImages(form,[item]);
          status.textContent=t('Image inserted. Save to keep it.');
        }else if(featured){
          if(!Array.from(featured.options).some(entry=>entry.value===String(item.id))){
            const added=document.createElement('option');
            added.value=String(item.id);added.textContent=imageLabel(item);featured.add(added);
          }
          featured.value=String(item.id);
          featured.dispatchEvent(new Event('change',{bubbles:true}));
          status.textContent=t('Featured image selected. Save to keep it.');
        }
      }catch(err){
        status.textContent=t('Could not use this image. Check the library and try again.');
        throw err;
      }finally{
        busy=false;
        list.setAttribute('aria-busy','false');
      }
    }
    search.addEventListener('keydown',event=>{
      if(event.key==='Enter'&&!event.isComposing&&event.keyCode!==229){
        event.preventDefault();
        act(()=>run('pictures-search'));
      }
    });
    return run;
  }
  let editorBundle, unmount;
  function loadEditor(){
    if (!editorBundle) editorBundle = new Promise((resolve,reject) => {
      const css=document.createElement('link');css.rel='stylesheet';css.href=admin+'editor.css';
      const script=document.createElement('script');script.src=admin+'editor.js';
      script.onload=()=>window.wprMount ? resolve(window.wprMount) : reject(editorError('Block editor failed to initialize.'));
      script.onerror=()=>reject(editorError('Block editor unavailable. The source editor is still usable.'));
      document.head.append(css,script);
    });
    return editorBundle;
  }
  function sourceMode(){
    unmount?.();unmount=undefined;
    const button=panel.querySelector('[data-action="visual"]');
    if (button) {
      button.textContent=t('Visual editor');button.setAttribute('aria-pressed','false');
      panel.querySelector('textarea[name="content"]').closest('label').hidden=false;
      panel.querySelector('.wpr-editor').hidden=true;
    }
  }
  async function visualMode(photos,focus=null){
    if(unmount){sourceMode();return;}
    const button=panel.querySelector('[data-action="visual"]');
    const area=panel.querySelector('textarea[name="content"]');
    const container=panel.querySelector('.wpr-editor');
    button.disabled=true;
    try{
      const mount=await loadEditor();
      if(!button.isConnected || unmount || panel.querySelector('#editor')?.dataset?.busy) return;
      const report=err=>queueMicrotask(()=>{sourceMode();show('Visual editor stopped. Source remains available: '+err.message,true);});
      unmount=mount(container,area,report,photos,focus);
      const chooser=panel.querySelector('[data-block-outline]');
      if(chooser) chooser.hidden=true;
      area.closest('label').hidden=true;container.hidden=false;
      button.setAttribute('aria-pressed','true');button.textContent=t('Edit source');
    }finally{button.disabled=false;}
  }
  let stopEditor;
  function noteTools() {
    return `<details data-note-tools><summary>${e(t('Footnotes'))}</summary>
      <p>In source view, put the caret after the text to annotate, after any earlier note references. Your article and notes save together.</p>
      <div class="actions">${button('note-add',t('Add footnote at caret'))}${button('note-remove',t('Remove last footnote'),'danger')}</div>
      <div data-note-fields></div>
      <small>${e(t('Plain text or basic inline HTML. Preview before saving. Only the last standard reference can be removed here.'))}</small>
    </details>`;
  }
  function footnoteEditor(form,record){
    const tools=form.querySelector('[data-note-tools]');
    const fields=tools.querySelector('[data-note-fields]');
    const area=form.elements.namedItem('content');
    let inputs=[];
    const values=()=>inputs.map(({id,box})=>({id,content:box.value}));
    const raw=()=>JSON.stringify(values());
    const reference=(id,n)=>`<sup data-fn="${id}" class="fn"><a href="#${id}" id="${id}-link">${n}</a></sup>`;
    function display(list){
      const labels=[];
      inputs=list.map(({id,content},index)=>{
        const label=document.createElement('label');
        label.textContent=t('Footnote {n}').replace('{n}',index+1);
        const box=document.createElement('textarea');
        box.rows=2;
        box.value=content;
        label.append(box);
        labels.push(label);
        return {id,box};
      });
      fields.replaceChildren(...labels);
    }
    display(JSON.parse(record.meta?.footnotes||'[]'));
    const initial=raw();
    function replace(text,list){
      area.value=text;
      display(list);
      area.dispatchEvent(new Event('input',{bubbles:true}));
      tools.open=true;
    }
    function add(){
      if(unmount) throw editorError('Switch to source view and place the caret in the text first.');
      if(!globalThis.crypto?.randomUUID) throw editorError('Creating a footnote needs HTTPS or localhost.');
      if(inputs.length>=128) throw editorError('The maximum is 128 notes per article.');
      const pos=area.selectionStart;
      const before=area.value.slice(0,pos), after=area.value.slice(pos);
      if(!before.trim() || pos!==area.selectionEnd || before.lastIndexOf('<')>before.lastIndexOf('>') ||
         before.lastIndexOf('<!--')>before.lastIndexOf('-->') ||
         /<!--\s*wp:(?:core\/)?footnotes\b/.test(before) ||
         /<sup\b[^>]*\bdata-fn\s*=/i.test(after) ||
         inputs.some(({id})=>!before.includes('href="#'+id+'"'))){
        throw editorError('Place the caret after the last reference, in text before the footnote list. Do not select text or edit inside markup.');
      }
      // A new anchor must never be inserted in a link, a code example or
      // the source of another non-text control.
      for(const tag of ['a','pre','code','sup','script','style','textarea','button']){
        const lower=before.toLowerCase();
        if(Math.max(lower.lastIndexOf('<'+tag+'>'),lower.lastIndexOf('<'+tag+' '))>lower.lastIndexOf('</'+tag+'>')){
          throw editorError('Move the caret outside the current link, note or code sample first.');
        }
      }
      const id=globalThis.crypto.randomUUID();
      const pair=reference(id,inputs.length+1);
      const append=/<!--\s*wp:(?:core\/)?footnotes\b/.test(after)?'':'\n\n<!-- wp:footnotes /-->';
      replace(before+pair+after+append,[...values(),{id,content:''}]);
      area.setSelectionRange(pos+pair.length,pos+pair.length);
      inputs.at(-1).box.focus();
    }
    function remove(){
      if(unmount) throw editorError('Switch to source view to remove a reference.');
      if(!inputs.length) throw editorError('No footnotes to remove.');
      const {id}=inputs.at(-1);
      const pair=reference(id,inputs.length);
      const [before,after,...extra]=area.value.split(pair);
      if(after===undefined||extra.length||before.includes(id)||after.includes(id)){
        throw editorError('The original reference is custom, missing or repeated. No text or note was removed.');
      }
      if(!confirm(t('Remove footnote {n} and its reference from this draft?').replace('{n}',inputs.length)))return;
      // Keep the block in place. An empty list renders nothing and the
      // block may carry deliberate alignment or other editor settings.
      replace(before+after,values().slice(0,-1));
      area.focus();
      area.setSelectionRange(before.length,before.length);
    }
    return {raw,add,remove,restore:value=>display(JSON.parse(value||'[]')),
      collect(body){const text=raw();if(text!==initial)body.meta={...body.meta,footnotes:text};}};
  }
  function workingCopies(form, endpoint, p, initialCopy, notes) {
    const fields = ['title','content','excerpt'];
    const route = endpoint+'/'+p.id;
    const snapshot = () => {
      const body=Object.fromEntries(fields.map(key=>[key,form.elements.namedItem(key).value]));
      if(notes)body.meta={footnotes:notes.raw()};
      return body;
    };
    const fromRecord = value => Object.fromEntries(fields.map(key=>[key,value[key].raw]));
    const stamp = form.querySelector('[data-copy-status]');
    const recovery = form.querySelector('[data-recovery]');
    const save = form.querySelector('[data-save]');
    const field = name => form.elements.namedItem(name);
    // datetime-local may normalize the server timestamp (e.g. omit :00).
    const initialDate = field('date').value;
    let copy=initialCopy, unresolved=!!copy, pending, closed=false, conflict=false, dirty=false, hold=false;
    let previous=JSON.stringify(snapshot());
    const ask = event => {if(dirty){event.preventDefault();event.returnValue=true;}};
    const changed = event => {
      if(!event?.target?.matches?.('[data-menu-field]')&&!event?.target?.matches?.('[data-picture-search]')&&!event?.target?.matches?.('[data-icon-field]')&&!event?.target?.matches?.('[data-term-filter]')&&!event?.target?.matches?.('[data-outline-index]')&&!event?.target?.matches?.('[data-outline-name]')) dirty=true;
    };
    form.addEventListener('input',changed);
    form.addEventListener('change',changed);
    // Match core/editor/save on the editor form, not elsewhere in wp-admin.
    form.addEventListener('keydown',event=>{
      if(event.key==='Enter' && !event.isComposing && event.keyCode!==229 && event.target?.matches?.('[data-menu-field]')){
        event.preventDefault();return;
      }
      if(event.defaultPrevented || event.isComposing || event.keyCode===229 ||
         event.ctrlKey===event.metaKey || event.altKey || event.shiftKey ||
         event.key.toLowerCase()!=='s') return;
      event.preventDefault();
      if(closed || !dirty || event.repeat || form.dataset.busy) return;
      // This editor combines publishing and saving in one form. A shortcut
      // must not silently change visibility, scheduling or password access.
      if(hold){
        show(t('Automatic saves paused. Review the current text, then choose Save or Save working copy.'),false,editorLang);
        save.focus();
        return;
      }
      if(field('status').value!==(p.status || 'draft') || field('date').value!==initialDate ||
         field('password')?.value || field('remove_password')?.checked){
        show(t('Visibility, publish date or password changed. Review these settings, then choose Save.'),false,editorLang);
        save.focus();
        return;
      }
      form.requestSubmit(save);
    });
    window.addEventListener('beforeunload',ask);
    const safeToReplace = () => {
      if(unresolved) throw editorError('Recover or discard the previous working copy first.');
      if(conflict) throw editorError('Another editor changed this draft. Copy your edits before reloading.');
    };
    function failed(error){
      if(error.status===409){
        conflict=true;
        stamp.textContent=t('Edit conflict. Download a local copy before reloading this item.');
      }else if(error.status===401||error.status===403){
        hold=true;
        stamp.textContent=t('Permission changed. Automatic saves paused; download a local copy before leaving.');
      }else stamp.textContent=t('Save not confirmed. Check your connection and keep a local copy.');
      throw error;
    }
    const clearLocal=window.wprLocalCopy?.({
      slot:panel.querySelector('[data-local-copy]'),lang:document.documentElement?.lang,
      site:location.origin+root,actor:Number(document.body.dataset.currentUser),endpoint,
      id:p.id||0,version:p.id?p.version:0,notes:!!notes,snapshot,
      canRestore:()=>!closed&&!unresolved&&!conflict&&!pending&&!form.dataset.busy&&
        panel.querySelector('#editor')===form,
      restore:changes=>{
        sourceMode();
        hold=dirty=true;
        if(notes&&Object.hasOwn(changes,'footnotes'))notes.restore(changes.footnotes);
        for(const name of fields)if(Object.hasOwn(changes,name))field(name).value=changes[name];
        field('content').dispatchEvent(new Event('input',{bubbles:true}));
        stamp.textContent=t('Local changes in editor. Automatic saves paused until explicit save.');
      }
    });
    async function autosave(manual) {
      if(!p.id || closed || form.dataset.busy) return;
      if(pending) return pending;
      if(!manual && (unresolved || conflict || hold)) return;
      safeToReplace();
      const body=snapshot();
      if(!manual && previous===JSON.stringify(body)) return;
      stamp.textContent=t('Saving a working copy…');
      pending=call(route+'/autosaves',{...body,version:p.version,autosave_id:copy?.id||0})
        .then(({data})=>{
          copy=data;
          hold=false;
          previous=JSON.stringify(body);
          stamp.textContent=t('Working copy saved')+' · '+shortDate(copy.date_gmt)+' UTC';
        }).catch(failed).finally(()=>{pending=undefined;});
      return pending;
    }
    const timer=p.id && setInterval(()=>autosave(false).catch(err=>err.editorMessage===true?show(t(err.message),true,editorLang):show(err.message,true)),30000);
    function stop(){
      closed=true;
      if(timer) clearInterval(timer);
      clearLocal?.();
      window.removeEventListener('beforeunload',ask);
    }
    stopEditor=stop;
    return {
      stop,
      failed,
      autosave,
      async prepare(d){
        if(pending) await pending;
        safeToReplace();
        if(p.id){ d.version=p.version;d.autosave_id=copy?.id||0; }
      },
      async discard(){
        if(!copy || !confirm(t('Discard your previous working copy? The saved post will not change.'))) return;
        await call(route+'/autosaves/'+copy.id,undefined,'DELETE');
        copy=undefined;unresolved=false;recovery.hidden=true;
        stamp.textContent=t('Previous working copy discarded.');
      },
      recover(){
        if(!copy || (dirty && !confirm(t('Replace editor text and available footnotes with the working copy?')))) return;
        sourceMode();
        const fields=fromRecord(copy);
        for(const [key,value] of Object.entries(fields)) form.elements.namedItem(key).value=value;
        if(notes&&typeof copy.meta?.footnotes==='string')notes.restore(copy.meta.footnotes);
        previous=JSON.stringify(snapshot());
        unresolved=false;dirty=true;recovery.hidden=true;
        stamp.textContent=t('Working copy recovered into the editor. Save to apply.');
      },
      async compare(id){
        const revision=await get(route+'/revisions/'+id);
        const old=fromRecord(revision);
        const now=snapshot();
        const details=panel.querySelector('#comparison');
        const cell=value=>`<pre>${e(value)}</pre>`;
        const names=[...fields];
        if(notes){
          old.footnotes=revision.meta?.footnotes??t('No snapshot (keeps current footnotes)');
          now.footnotes=now.meta.footnotes;
          names.push('footnotes');
        }
        details.innerHTML='<h2>'+e(t('Compare with current editor'))+'</h2>'+table([t('Field'),t('Revision'),t('Current')],names.map(key=>
          row([e(t(key)),old[key]===now[key]?e(t('Unchanged')):cell(old[key]),old[key]===now[key]?'':cell(now[key])])
        ))+button('close-compare',t('Close'));
        details.hidden=false;details.focus();
      }
    };
  }
  function menuTools() {
    return `<fieldset class="menu-tools"><legend>${e(t('Custom links and submenus'))}</legend>
      <label>${e(t('Link or group label'))}<input data-menu-field="label" maxlength="2048"></label>
      <label>${e(t('Destination (optional for groups)'))}<input data-menu-field="url" maxlength="4096" inputmode="url" placeholder="https://… /path/ or #section"></label>
      <label class="check"><input type="checkbox" data-menu-field="tab"> ${e(t('Open in a new tab'))}</label>
      <div class="actions">${button('insert-custom',t('Add link')) }${button('insert-submenu',t('Group selected links'))}</div>
      <small>${e(t('To group entries, select complete blocks in the menu source below, then choose Group selected links. Review the source before saving.'))}</small>
    </fieldset>`;
  }
  function wholeMenuEntries(source){
    let pos=0, count=0;
    const open=[];
    for (const token of source.matchAll(/<!--\s*(\/?)wp:(?:core\/)?(navigation-link|navigation-submenu|home-link|page-list)\s*(.*?)-->/gs)) {
      if(source.slice(pos,token.index).trim()) return false;
      pos=token.index+token[0].length;
      if(token[1]){
        if(token[3].trim() || open.pop()!==token[2]) return false;
        continue;
      }
      if(++count>255 || open.length>=11) return false;
      const raw=token[3].trim(), leaf=raw.endsWith('/');
      const attrs=leaf ? raw.slice(0,-1).trim() : raw;
      if(attrs) {
        try{
          const data=JSON.parse(attrs);
          if(!data || typeof data!=='object' || Array.isArray(data)) return false;
        }catch{return false;}
      }
      if(!leaf){
        if(!['navigation-link','navigation-submenu'].includes(token[2])) return false;
        open.push(token[2]);
      }
    }
    return count>0 && open.length===0 && !source.slice(pos).trim();
  }
  function insertMenuEntry(form,group) {
    const area=form.elements.namedItem('content');
    const field=name=>form.querySelector('[data-menu-field="'+name+'"]');
    const label=field('label').value.trim(), url=field('url').value.trim();
    const bytes=s=>new TextEncoder().encode(s).length;
    if(!label || bytes(label)>2048 || /[\p{Cc}]/u.test(label)) throw editorError('Enter a label of 1–2,048 bytes without control characters.');
    if(url || !group) {
      let valid=url.startsWith('#') || (url.startsWith('/') && !url.startsWith('//'));
      if(/^https?:\/\//i.test(url)){
        try{const u=new URL(url);valid=!!u.hostname && !u.username && !u.password;}catch{valid=false;}
      }
      if(!valid || bytes(url)>4096 || /[\\\s\p{Cc}]/u.test(url)) throw editorError('Use an HTTP(S) address without credentials, a /path or a #fragment.');
    }
    const attrs={kind:'custom',type:'custom',label};
    if(url) attrs.url=url;
    if(url && field('tab').checked) attrs.opensInNewTab=true;
    // Keep block delimiters and HTML inert inside the JSON comment.
    const encoded=JSON.stringify(attrs).replace(/[<>&-]/g,ch=>'\\u'+ch.charCodeAt(0).toString(16).padStart(4,'0'));
    const {selectionStart:start,selectionEnd:end}=area;
    let next, cursor;
    if(group){
      const selected=area.value.slice(start,end);
      if(!wholeMenuEntries(selected)) throw editorError('Select complete menu blocks first. The selection was not changed.');
      const wrapped='<!-- wp:navigation-submenu '+encoded+' -->\n'+selected+'\n<!-- /wp:navigation-submenu -->';
      next=area.value.slice(0,start)+wrapped+area.value.slice(end);
      cursor=start+wrapped.length;
    }else{
      next=area.value+(area.value.trim()?'\n\n':'')+'<!-- wp:navigation-link '+encoded+' /-->';
      cursor=next.length;
    }
    if(bytes(next)>131072) throw editorError('Menu is over the 128 KiB rendering limit.');
    area.value=next;
    area.dispatchEvent(new Event('input',{bubbles:true}));
    area.focus();area.setSelectionRange(cursor,cursor);
    field('label').value='';field('url').value='';field('tab').checked=false;
  }
  // Preview a restrictive allowlist in a separate tab. Never serialize the
  // editor form itself (password, visibility and schedule are not preview data).
  function previewText(form,type,id,version,notes){
    const preview=document.createElement('form');
    preview.hidden=true;
    preview.method='post';
    preview.target='_blank';
    preview.rel='noopener';
    preview.action=admin+'post-preview.php';
    const body={_wpnonce:nonce,post_type:type,id,version};
    if(notes)body.footnotes=notes.raw();
    for(const name of ['title','content','excerpt','template']){
      const field=form.elements.namedItem(name);
      if(field)body[name]=field.value;
    }
    for(const [name,value] of Object.entries(body)){
      const input=document.createElement('input');
      input.type='hidden';input.name=name;input.value=String(value);
      preview.append(input);
    }
    document.body.append(preview);
    try{preview.submit();}finally{preview.remove();}
  }
  const postFormats=['standard','aside','gallery','link','image','quote','status','video','audio','chat'];
  const formatChoices=defaults=>postFormats.map(value=>[defaults&&value==='standard'?'0':value,t(value[0].toUpperCase()+value.slice(1))]);
  // A visible page of checkboxes is not an assignment list. The server
  // preserves order; omit unmodified lists, including imported lists >100.
  function termGroup(key,base,label,initial,original){
    const L=(en,ja)=>document.documentElement?.lang==='ja'?ja:en;
    const valid=id=>Number.isSafeInteger(id)&&id>0;
    if(!Array.isArray(original)||!original.every(valid)||new Set(original).size!==original.length){
      throw new Error('Cannot safely edit the assignments for '+label+'.');
    }
    const old=new Set(original),selected=new Set(original);
    const values=()=>[...original.filter(id=>selected.has(id)),...[...selected].filter(id=>!old.has(id))];
    function collect(d){
      const ids=values();
      delete d[key];
      if(ids.length===original.length&&ids.every((n,i)=>n===original[i]))return;
      if(ids.length>100)throw new Error(label+L(': use at most 100 items to change this selection.',' は変更後の選択数を100件以下にしてください。'));
      d[key]=ids;
    }
    const attrs='data-term-';
    const control=(op,label)=>`<button type="button" class="outline" data-term-${op}>${e(label)}</button>`;
    function markup(index){
      const lang=L('en','ja');
      return `<fieldset data-term-group="${index}" lang="${lang}"><legend>${e(label)}</legend>
        <div class="actions"><label>${L('Name or slug','名前またはスラッグ')}<input type="search" maxlength="128" data-term-filter></label>
        ${control('find',L('Search','検索'))}${control('reset',L('All','すべて'))}
        ${control('assigned',L('Selected','選択中'))}</div>
        <p role="status" data-term-status></p><div data-term-items></div>
        <div class="actions">${control('prev',L('Previous','前へ'))}${control('next',L('Next','次へ'))}</div>
      </fieldset>`;
    }
    function bind(form,index){
      const box=form.querySelector('[data-term-group="'+index+'"]');
      const q=key=>box.querySelector('['+attrs+key+']');
      const previous=q('prev'),next=q('next'),chosen=q('assigned'),filter=q('filter'),items=q('items'),status=q('status');
      let query='',view=null,page=1,pages=1,sequence=0,waiting=false;
      function indicator(){
        previous.disabled=waiting||page<=1;
        next.disabled=waiting||page>=pages;
        chosen.disabled=!selected.size;
        const count=selected.size;
        const mode=view?L('Selection at last review','確認時の選択一覧'):query?'“'+query+'”':L('All','すべて');
        status.textContent=waiting?L('Loading terms…','読み込み中…'):
          mode+' · '+page+' / '+pages+' · '+L(count+' selected',count+'件を選択中');
        box.setAttribute('aria-busy',String(waiting));
      }
      function display(rows){
        if(rows.length>100||rows.some(x=>!valid(x.id)||typeof x.name!=='string')||new Set(rows.map(r=>r.id)).size!==rows.length){
          throw new Error('Invalid or repeated terms for '+label+'.');
        }
        items.innerHTML=rows.map(row=>{
          const summary=[row.slug,'#'+row.id,row.parent?L('parent #','親 #')+row.parent:''].filter(Boolean).join(' · ');
          return `<label class="check"><input type="checkbox" data-term-id="${row.id}" ${selected.has(row.id)?'checked':''}>${e(row.name)} <small>${e(summary)}</small></label>`;
        }).join('')||`<small>${L('No matches.','該当なし。')}</small>`;
        for(const checkbox of items.querySelectorAll('[data-term-id]')){
          const id=Number(checkbox.dataset.termId);
          checkbox.addEventListener('change',()=>{
            if(form.dataset.busy){checkbox.checked=selected.has(id);return;}
            if(checkbox.checked)selected.add(id);
            else selected.delete(id);
            indicator();
          });
        }
      }
      async function load(n,search,subset){
        if(form.dataset.busy)return;
        const ticket=++sequence;
        waiting=true;indicator();
        const ids=subset?.slice((n-1)*100,n*100);
        const args={per_page:100,_fields:'id,name,slug,parent'};
        if(ids){args.include=ids.join(',');args.orderby='include';}
        else{args.page=n;if(search)args.search=search;}
        try{
          if(ids&&!ids.length)throw new Error('Select at least one term first.');
          const result=await call(url(base,args));
          if(ticket!==sequence||panel.querySelector('#editor')!==form||form.dataset.busy)return;
          let rows=result.data;
          if(!Array.isArray(rows))throw new Error('Cannot read assignments for '+label+'.');
          if(ids){
            const found=new Map(rows.map(r=>[r.id,r]));
            rows=ids.map(id=>found.get(id)||{id,name:L('Unavailable','現在取得不可')});
          }
          display(rows);
          view=subset;
          query=search;
          page=n;
          pages=subset?Math.ceil(subset.length/100):Math.max(1,result.pages||0);
        }catch(error){
          if(ticket===sequence&&panel.querySelector('#editor')===form)throw error;
        }finally{
          if(ticket===sequence){waiting=false;indicator();}
        }
      }
      const find=()=>act(()=>load(1,filter.value.trim(),null));
      q('find').onclick=find;
      q('reset').onclick=()=>{filter.value='';return find();};
      filter.onkeydown=event=>{
        if(event.key!=='Enter'||event.isComposing||event.keyCode===229)return;
        event.preventDefault();
        if(!event.repeat)find();
      };
      chosen.onclick=()=>act(()=>load(1,'',values()));
      previous.onclick=()=>act(()=>load(page-1,query,view));
      next.onclick=()=>act(()=>load(page+1,query,view));
      display(initial.data);
      pages=Math.max(1,initial.pages||0);
      indicator();
    }
    return {markup,bind,collect};
  }
  async function editor() {
    stopEditor?.();sourceMode();
    const type=params.get('post_type') || 'post';
    const definition=await get('types/'+encodeURIComponent(type));
    const endpoint=definition.rest_base;
    const label=contentKinds[type]?.[1] || type;
    const id = Number(params.get('post')) || 0;
    // Only translate built-in keys. Custom type slugs and imported labels are data.
    const heading=Object.hasOwn(contentKinds,type)?t((id?'Edit ':'New ')+label)
      :(id?t('Edit {type}'):t('New {type}')).replace('{type}',()=>type);
    const story=type!=='wp_block' && type!=='wp_navigation';
    const supportsNotes=story&&definition.wpr_footnotes===true;
    const taxKeys=definition.taxonomies.filter(k=>!['category','post_tag'].includes(k));
    const menu = type==='wp_navigation';
    const [p,categories,allTags,revisions,images,copies,patterns,targets,library] = await Promise.all([
      id ? get(endpoint+'/'+id+'?context=edit') : {},
      type === 'post' ? call('categories?per_page=100') : null,
      type === 'post' ? call('tags?per_page=100') : null,
      id ? get(endpoint+'/'+id+'/revisions?per_page=20&_fields=id,date,title') : [],
      canPublish && !menu ? get('media?per_page=100&status=inherit&media_type=image&_fields='+imageFields) : [],
      id ? get(endpoint+'/'+id+'/autosaves') : [],
      canEdit && story ? get('blocks?per_page=100&status=publish&context=edit&_fields=id,title,wp_pattern_sync_status,wpr_pattern_sync_unavailable') : [],
      menu ? get('pages?status=publish&per_page=100&_fields=id,title') : [],
      story && canWrite ? get('block-patterns/patterns?_fields=name,title,content,inserter').catch(()=>[]) : []
    ]);
    const photos=images.filter(usableImage);
    const currentImage=Number(p.featured_media)||0;
    const extraTaxes=await Promise.all(taxKeys.map(async key=>{
      const tax=await get('taxonomies/'+encodeURIComponent(key));
      const terms=await call(tax.rest_base+'?per_page=100');
      return [key,tax.rest_base,tax.name,terms];
    }));
    const choices = definition.wpr_templates || [];
    const assigned = p.template === 'default' ? '' : p.template || '';
    const templates = [['',t('Default template')],...choices.map(item=>[item.name,item.title+(item.generated?t(' (replaces page body)'):'')])];
    if (assigned && !choices.some(t=>t.name===assigned)) templates.push([assigned,t('Not available in this theme (keep current)')]);
    const status = [['draft',t('Draft')],['pending',t('Pending review')]];
    if (canPublish) status.push(['publish',t('Published')],['future',t('Scheduled')],['private',t('Private')]);
    const localized=document.documentElement?.lang==='ja';
    const groups=[
      ...(type==='post'?[['categories','categories',localized?'カテゴリー':'Categories',categories],
        ['tags','tags',localized?'タグ':'Tags',allTags]]:[]),...extraTaxes
    ].filter(([key,,,result])=>result.data.length||p[key]?.length)
      .map(([key,base,label,result])=>termGroup(key,base,label,result,p[key]||[]));
    const insert = (list,label,action) => list.length ? `<label>${e(label)}<select id="insert-source">${list.map(t=>option(t.id,decode(t.title.rendered)||'#'+t.id,'')).join('')}</select></label>${button(action,t('Insert'))}` : '';
    const extensionBlocks=story?(definition.wpr_blocks||[]).filter(b=>
      typeof b?.name==='string'&&/^[a-z][a-z0-9-]{0,63}\/[a-z][a-z0-9-]{0,63}$/.test(b.name)&&!b.name.includes('--')&&b.title):[];
    const extensionChooser=extensionBlocks.length?`<label>${e(t('Extension block'))}<select id="extension-block">${extensionBlocks.map(b=>option(b.name,b.title,'')).join('')}</select></label>${button('insert-extension',t('Insert block'))}`:'';
    const synced=patterns.filter(p=>!p.wpr_pattern_sync_unavailable&&['','partial'].includes(p.wp_pattern_sync_status));
    const independent=patterns.filter(p=>!p.wpr_pattern_sync_unavailable&&p.wp_pattern_sync_status==='unsynced');
    const copyChooser=independent.length ? `<label>${e(t('Unsynced pattern'))}<select id="copy-pattern">${independent.map(p=>option(p.id,p.title.raw||decode(p.title.rendered)||'#'+p.id,'')).join('')}</select></label>${button('insert-copy',t('Insert copy'))}` : '';
    const mode=type==='wp_block'?(p.wpr_pattern_sync_unavailable
      ? '<p>'+e(t('Imported sync data needs review. This setting will not be overwritten.'))+'</p>'
      : select('pattern_sync',t('Pattern behavior'),[['',t('Synced')],['partial',t('Synced with overrides')],['unsynced',t('Unsynced · insert a copy')]],p.wp_pattern_sync_status||'')):'';
    const starters=library.filter(p=>p.inserter&&p.name&&p.title&&p.content);
    const patternChooser=starters.length ? `<label>${e(t('Starter pattern'))}<select id="starter-pattern">${starters.map(p=>option(p.name,p.title,'')).join('')}</select></label>${button('insert-starter',t('Insert copy'))}` : '';
    const controls = menu
      ? `${button('insert-home',t('+ Home'))}${insert(targets,t('Published page'),'insert-page')}<small>${e(t('Add links here, publish, then select the menu under Settings.'))}</small>`
      : `${button('visual',t('Visual editor'))}${button('outline',t('Browse blocks'))}${insert(synced,t('Synced pattern'),'insert-pattern')}${copyChooser}${patternChooser}${extensionChooser}<small>Gutenberg · WordPress 7.2</small>`;
    panel.innerHTML = `<form id="editor">${intro(heading, (story ? button('preview-text',t('Preview text ↗')) : '') + (id && story ? link(p.link,t('View saved ↗')) : '') + '<button type="submit" data-save aria-keyshortcuts="Control+S Meta+S" title="'+e(t('Save (Ctrl+S or Command+S)'))+'">'+e(t('Save'))+'</button>')}
      ${copies.length?`<div class="card recovery" data-recovery><strong>${e(t('Previous working copy'))} · ${e(shortDate(copies[0].date))} UTC</strong><p>${e(copies[0].title.raw)}</p><div class="actions">${button('recover',t('Recover in editor'))}${button('discard',t('Discard'),'danger')}</div></div>`:''}
      <div class="editor-grid"><div class="card">
      ${input('title',t('Title'),p.title?.raw,'text','maxlength="4096"')}
      <div class="actions insert-tools">${controls}</div>
      ${menu ? menuTools() : canPublish ? imageTools() : ''}
      ${!menu&&canWrite ? iconTools() : ''}
      ${menu?'':`<div class="card" data-block-outline hidden lang="${editorLang}">
        <label>${e(t('Document blocks'))}<select data-outline-index></select></label>
        <div class="actions"><label>${e(t('List label'))} <input data-outline-name type="text" maxlength="128" autocomplete="off" placeholder="${e(t('Clear to reset'))}"></label>${button('outline-rename',t('Apply label'))}</div>
        <small data-outline-hint></small>
        <p role="status" data-outline-review hidden></p>
        <small data-outline-output aria-live="polite"></small>
        <div class="actions">${button('outline-select',t('Select in source'))}${button('outline-visual',t('Edit this block visually'))}${button('outline-up',t('Move up'))}${button('outline-down',t('Move down'))}</div>
        <div class="actions">${button('outline-copy',t('Duplicate')) }${button('outline-remove',t('Remove'),'danger')}${button('outline-undo',t('Undo list edit'))}</div>
        <div class="actions">
          <label>${e(t('Block type'))} <select data-outline-type></select></label>${button('outline-transform',t('Switch type'))}
          ${button('outline-line',t('Edit text'))}
          <label>${e(t('New block text'))} <input data-outline-text type="text" maxlength="2048" autocomplete="off"></label>
          ${button('outline-before',t('Insert before'))}${button('outline-after',t('Insert after'))}
        </div>
        <small>${e(t('Insert one line of plain text. Switch type changes only an existing plain paragraph or heading, without losing formatting on other blocks.'))}</small>
        <small data-outline-status role="status"></small>
        <small>${e(t('Only supported blocks can open visually. The rest of your source stays intact. Save still saves the whole document.'))}</small>
      </div>`}
      <div class="wpr-editor" hidden lang="en"></div>
      ${textarea('content',menu?t('Menu · navigation block markup'):t('Content · blocks, HTML or plain text'),p.content?.raw,17)}
      ${supportsNotes?(p.wpr_footnotes_unavailable?'<p>'+e(t('Imported footnote data needs review. No notes will be overwritten.'))+'</p>':noteTools()):''}
      ${story ? textarea('excerpt',t('Excerpt'),p.excerpt?.raw,3) : textarea('excerpt',t('Description'),p.excerpt?.raw,2)}</div>
      <div class="card">${select('status',t('Visibility'),status,p.status || 'draft')}
      ${input('slug',t('Permalink slug'),p.slug)}
      ${type==='post'?select('format',t('Post format'),formatChoices(false),p.format||definition.wpr_default_post_format||'standard'):''}
      ${mode}
      ${story && templates.length > 1 ? select('template',t('Template'),templates,assigned) : ''}
      ${story ? `${input('password',p.content?.protected?t('Change post password'):t('Post password (optional)'),'','password','minlength="12" maxlength="1024" autocomplete="new-password"')}
      ${p.content?.protected?'<label class="check"><input type="checkbox" name="remove_password">'+e(t('Remove password protection'))+'</label>':''}
      <small>${e(t('A password hides the text, not linked media files.'))}</small>`:''}
      ${input('date',t('Publish date ({zone})').replace('{zone}',()=>document.body.dataset.timezone),p.date || '','datetime-local','step="1"')}
      ${story ? select('comment_status',t('Comments'),[['open',t('Open')],['closed',t('Closed')]],p.comment_status || (type === 'page'?'closed':'open')):''}
      ${type === 'page' ? input('parent',t('Parent page ID'),p.parent || 0,'number','min="0"') + input('menu_order',t('Menu order'),p.menu_order || 0,'number'):''}
      ${canPublish && story ? featuredChoices(photos,currentImage) : ''}
      ${groups.map((group,i)=>group.markup(i)).join('')}
      ${customFields(definition,p)}
      ${id ? button('autosave',t('Save working copy')) : ''}<small role="status" data-copy-status>${e(id ? t('Text and supported footnotes autosave every 30 seconds after changes.') : t('Save a draft once to start autosaving.'))}</small>
      </div></div></form>
      ${story?'<details class="card" data-local-copy hidden></details>':''}
      ${revisions.length ? '<h2>'+e(t('Revisions'))+'</h2>'+table([t('Title'),t('Saved'),''],revisions.map(v=>row([e(v.title.raw),e(shortDate(v.date)),button('compare:'+v.id,t('Compare'))+' '+button('restore:'+v.id,t('Restore'))]))) : ''}
      <section id="comparison" tabindex="-1" hidden></section>`;
    const form=panel.querySelector('#editor');
    groups.forEach((group,i)=>group.bind(form,i));
    const pictures=canPublish&&!menu?imagePicker(form,story):null;
    const icons=canWrite&&!menu?iconPicker(form):null;
    const notes=supportsNotes&&!p.wpr_footnotes_unavailable?footnoteEditor(form,p):null;
    const copiesApi=workingCopies(form,endpoint,p,copies[0],notes);
    submit('#editor',async (d,form) => {
      if(chooser?.querySelector?.('[data-outline-text]')?.value&&!confirm(t('New block text was not inserted. Save without it and discard that line?')))return;
      await copiesApi.prepare(d);
      if(d.remove_password) {
        if(d.password)throw editorError('Change or remove the password, not both.');
        d.password='';
      }else if(!d.password) delete d.password;
      delete d.remove_password;
      collectFields(d,definition,p);
      if(type==='wp_block'&&typeof d.pattern_sync==='string'){
        if(!p.wpr_pattern_sync_unavailable&&d.pattern_sync!==(p.wp_pattern_sync_status||'')){
          d.meta={...d.meta,wp_pattern_sync_status:d.pattern_sync||null};
        }
        delete d.pattern_sync;
      }
      notes?.collect(d);
      for(const group of groups)group.collect(d);
      if (d.date?.length === 16) d.date += ':00';
      // Do not reinterpret unchanged timestamps during a DST fold.
      if (!d.date || d.date === p.date) delete d.date;
      if (d.template === assigned) delete d.template;
      if (id && d.format===p.format) delete d.format;
      if (Number(d.featured_media)===currentImage) delete d.featured_media;
      const saved=(await call(endpoint+(id?'/'+id:''),d).catch(copiesApi.failed)).data;
      copiesApi.stop();
      params.set('post',saved.id);
      history.replaceState({},'',editUrl(type,saved.id));
      await editor();
      const savedLabel=status.find(([key])=>key===saved.status)?.[1];
      show(t('Saved as {status}.').replace('{status}',()=>editorLang==='ja'?(savedLabel||saved.status):saved.status),false,editorLang);
    });
    let loadingPattern=false, outline, undoList, blockCatalog;
    const chooser=form.querySelector('[data-block-outline]');
    const area=form.querySelector('textarea[name="content"]');
    function showOutline(selected=0){
      chooser.hidden=true;
      outline=window.wprOutline(area);
      const checks=outline.review(blockCatalog,extensionBlocks);
      const messages={
        unavailable:t('Block information unavailable. Check the preview before publishing.'),
        unknown:t('Unsupported block. Its source is kept, but only permitted saved HTML can appear.'),
        feed:t('Only article feeds on this site can appear. External URLs are not fetched.'),
        unsupported:t('No native renderer here. Review the saved source and the preview.'),
        orphan:t('This block needs a matching parent to display. Its source is kept.'),
        context:t('Rendered as part of its parent. The layout may differ.'),
        native:t('Native block. Data, settings and context can affect the output.'),
        saved:t('Uses saved markup. Some formatting may be removed.'),
        extension:t('A local extension is registered for this content type. Check its data and preview.')
      };
      const needsReview=status=>['unsupported','unavailable','unknown','orphan','feed'].includes(status);
      const flagged=checks.filter(needsReview).length;
      const summary=chooser.querySelector('[data-outline-review]');
      summary.hidden=flagged===0;
      summary.textContent=flagged?t('Blocks to review: {n}. Check the marked entries before publishing.').replace('{n}',flagged):'';
      const index=chooser.querySelector('[data-outline-index]');
      index.innerHTML=outline.labels.map((label,i)=>option(i,
        needsReview(checks[i])?'['+t('Review')+'] '+label:label,selected)).join('');
      const label=chooser.querySelector('[data-outline-name]');
      const apply=chooser.querySelector('[data-action="outline-rename"]');
      label.onkeydown=event=>{
        if(event.key!=='Enter'||event.isComposing||event.keyCode===229)return;
        event.preventDefault();
        if(!event.repeat&&!apply.disabled)apply.click();
      };
      const update=()=>{
        if(chooser.hidden||!outline)return;
        chooser.querySelector('[data-outline-output]').textContent=messages[checks[index.selectedIndex]];
        label.value=outline.label(index.selectedIndex);
        label.disabled=apply.disabled=!outline.canRename(index.selectedIndex);
        chooser.querySelector('[data-outline-hint]').textContent=label.disabled
          ? t('Name unavailable for this block, context or binding. Source is unchanged.')
          : t('This label appears only in the editor. Apply it before saving. Clear to reset.');
        const up=chooser.querySelector('[data-action="outline-up"]'),down=chooser.querySelector('[data-action="outline-down"]');
        up.disabled=!outline.canMove(index.selectedIndex,-1);
        down.disabled=!outline.canMove(index.selectedIndex,1);
        const kind=chooser.querySelector('[data-outline-type]');
        const types=outline.textTypes(index.selectedIndex);
        const selected=types.includes(kind.value)?kind.value:types[0];
        const title=type=>type==='paragraph'?t('Paragraph'):type==='list-item'?t('List item'):t('Heading {level}').replace('{level}',type[1]);
        kind.innerHTML=types.map(type=>option(type,title(type),selected)).join('');
        kind.disabled=!types.length;
        const transform=chooser.querySelector('[data-action="outline-transform"]');
        chooser.querySelector('[data-action="outline-line"]').disabled=outline.readLine(index.selectedIndex)===null;
        const text=chooser.querySelector('[data-outline-text]');
        const refreshType=()=>{
          transform.disabled=!!text.value||!outline.canTransform(index.selectedIndex,kind.value);
        };
        kind.onchange=text.oninput=()=>act(refreshType);
        refreshType();
        const unavailable=chooser.querySelector('[data-action="outline-before"]').disabled=
          chooser.querySelector('[data-action="outline-after"]').disabled=!outline.canInsert(index.selectedIndex);
        text.disabled=unavailable&&!text.value;
        text.onkeydown=event=>{
          if(event.key!=='Enter'||event.isComposing||event.keyCode===229)return;
          event.preventDefault();
          if(!event.repeat&&!unavailable)chooser.querySelector('[data-action="outline-after"]').click();
        };
        chooser.querySelector('[data-action="outline-copy"]').disabled=!outline.canDuplicate(index.selectedIndex);
        chooser.querySelector('[data-action="outline-remove"]').disabled=!outline.canRemove(index.selectedIndex);
        chooser.querySelector('[data-action="outline-undo"]').disabled=!undoList||area.value!==undoList.after;
        chooser.querySelector('[data-outline-status]').textContent=up.disabled&&down.disabled
          ? t('No unlocked adjacent content block at this level.') : t('Move swaps adjacent blocks without saving.');
      };
      index.onchange=()=>act(update);
      chooser.hidden=false;
      update();
      index.focus();
    }
    if(chooser) form.addEventListener('input',event=>{
      if(event.target===area){chooser.hidden=true;outline=undoList=undefined;}
    });
    handle(async (op,rid) => {
      if(form.dataset.busy||loadingPattern) return;
      if(op==='note-add'&&notes)return notes.add();
      if(op==='note-remove'&&notes)return notes.remove();
      if(op==='preview-text'&&story) return previewText(form,type,id,id?p.version:0,notes);
      if(op==='visual') return visualMode(photos);
      if(op==='outline'&&chooser){
        sourceMode();
        // Request only server-side names and rendering flags. Never include
        // working content in a catalog request, even for private drafts.
        const [,catalog]=await Promise.all([loadEditor(),
          get('block-types/core?_fields=name,is_dynamic').catch(()=>null)]);
        blockCatalog=catalog;
        if(panel.querySelector('#editor')!==form||form.dataset.busy||unmount)return;
        return showOutline();
      }
      if(op==='outline-undo'&&outline&&chooser&&!chooser.hidden){
        if(!undoList||area.value!==undoList.after)return show(t('The source changed. Undo is unavailable.'),true,editorLang);
        const {before,at}=undoList;
        undoList=undefined;
        area.value=before;
        area.dispatchEvent(new Event('input',{bubbles:true}));
        showOutline(at);listNotice('Restored the previous list edit in source. Save to keep it.');
        return;
      }
      if(op==='outline-line'&&outline&&chooser&&!chooser.hidden){
        const at=chooser.querySelector('[data-outline-index]').selectedIndex;
        const previous=outline.readLine(at);
        if(previous===null)return show(t('Only a single plain line can be edited here.'),true,editorLang);
        const value=prompt(t('Edit the selected line as plain text. Save the post to keep the change.'),previous);
        if(value===null||value===previous)return;
        const before=area.value;
        const selected=outline.replaceLine(at,value);
        undoList={before,after:area.value,at};
        showOutline(selected);
        listNotice('Changed {block}. Save to keep the change.',outline.labels[selected]);
        return;
      }
      if(['outline-before','outline-after','outline-transform'].includes(op)&&outline&&chooser&&!chooser.hidden){
        const at=chooser.querySelector('[data-outline-index]').selectedIndex;
        const kind=chooser.querySelector('[data-outline-type]').value;
        const text=chooser.querySelector('[data-outline-text]');
        const before=area.value,transform=op==='outline-transform';
        if(transform&&text.value)return show(t('Clear new block text before changing an existing block.'),true,editorLang);
        const selected=transform?outline.transform(at,kind)
          :outline.insertText(at,op==='outline-before'?'before':'after',kind,text.value);
        undoList={before,after:area.value,at};
        text.value='';
        showOutline(selected);
        listNotice(transform?'Changed {block}. Save to keep the change.':'Inserted {block}. Save to keep the change.',outline.labels[selected]);
        return;
      }
      if((op==='outline-copy'||op==='outline-remove')&&outline&&chooser&&!chooser.hidden){
        const at=chooser.querySelector('[data-outline-index]').selectedIndex;
        const before=area.value,copy=op==='outline-copy';
        if(!copy&&!confirm(listMessage('Remove {block} and its contents from this draft?',outline.labels[at])))return;
        const selected=copy?outline.duplicate(at):outline.remove(at);
        undoList={before,after:area.value,at};
        showOutline(selected);
        listNotice(copy?'Duplicated the block. Save to keep the copy.':'Removed from the source buffer only. Save to keep the change.');
        return;
      }
      if(op==='outline-rename'&&outline&&chooser&&!chooser.hidden){
        const at=chooser.querySelector('[data-outline-index]').selectedIndex;
        const label=chooser.querySelector('[data-outline-name]');
        const before=area.value;
        if(!outline.rename(at,label.value)) {listNotice('Label unchanged.');return;}
        undoList={before,after:area.value,at};
        showOutline(at);
        listNotice('Updated {block}. Save to keep the change.',outline.labels[at]);
        return;
      }
      if((op==='outline-up'||op==='outline-down')&&outline&&chooser&&!chooser.hidden){
        const at=chooser.querySelector('[data-outline-index]').selectedIndex;
        const before=area.value;
        const moved=outline.move(at,op==='outline-up'?-1:1);
        if(before!==area.value)undoList={before,after:area.value,at};
        showOutline(moved);
        listNotice('Moved {block}. Save to keep this order.',outline.labels[moved]);
        return;
      }
      if((op==='outline-select'||op==='outline-visual')&&outline&&chooser&&!chooser.hidden){
        const at=chooser.querySelector('[data-outline-index]').selectedIndex;
        if(op==='outline-select')return outline.select(at);
        return visualMode(photos,outline.focus(at));
      }
      if(op.startsWith('icons-')&&icons)return icons(op,rid);
      if(op.startsWith('pictures-')&&pictures)return pictures(op,rid);
      if(op==='compare') return copiesApi.compare(rid);
      if(op==='close-compare') {panel.querySelector('#comparison').hidden=true; return;}
      if(op==='recover') return copiesApi.recover();
      if(op==='discard') return copiesApi.discard();
      if(op==='autosave') return copiesApi.autosave(true);
      if(op==='restore'&&confirm(t('Restore this revision immediately? Unsaved edits will be discarded.'))) {
        await call(endpoint+'/'+id+'/revisions/'+rid+'/restore',{version:p.version}).catch(copiesApi.failed);await editor();show(t('Revision restored.'),false,editorLang);
      }
      if(menu && (op==='insert-custom' || op==='insert-submenu')) return insertMenuEntry(form,op==='insert-submenu');
      if(op.startsWith('insert-')){
        const starter=op==='insert-starter' ? starters.find(p=>p.name===form.querySelector('#starter-pattern')?.value) : null;
        if(op==='insert-starter'&&!starter){show(t('Choose a starter pattern first.'),true,editorLang);return;}
        let extension='';
        if(op==='insert-extension'){
          const input=form.querySelector('#extension-block');
          const chosen=extensionBlocks.find(b=>b.name===input?.value);
          if(!chosen){show(t('Choose an available extension block.'),true,editorLang);return;}
          loadingPattern=true;
          try{
            const current=await get('block-types/'+chosen.name+'?_fields=name,wpr_post_type');
            if(panel.querySelector('#editor')!==form||form.dataset.busy||input.value!==chosen.name)return;
            if(current.name!==chosen.name||current.wpr_post_type!==type){
              show(t('Block registration changed. Reload before inserting.'),true,editorLang);return;
            }
            extension='<!-- wp:'+chosen.name+' /-->';
          }finally{loadingPattern=false;}
        }
        const copy=op==='insert-copy';
        const selector=copy?'#copy-pattern':'#insert-source';
        const id=Number(form.querySelector(selector)?.value);
        let copied='';
        if(copy||op==='insert-pattern'){
          const choice=(copy?independent:synced).find(item=>item.id===id);
          if(!choice){show(t('Choose a published pattern first.'),true,editorLang);return;}
          loadingPattern=true;
          try{
            const selected=await get('blocks/'+id+'?context=edit&_fields=id,status,wp_pattern_sync_status,wpr_pattern_sync_unavailable'+(copy?',content.raw':''));
            if(panel.querySelector('#editor')!==form||form.dataset.busy||Number(form.querySelector(selector)?.value)!==id)return;
            if(selected.id!==id||selected.status!=='publish'||selected.wpr_pattern_sync_unavailable||selected.wp_pattern_sync_status!==choice.wp_pattern_sync_status){
              show(t('The pattern changed. Reload before inserting it.'),true,editorLang);return;
            }
            if(copy){
              copied=selected.content?.raw||'';
              if(!copied.trim()){show(t('The pattern is empty.'),true,editorLang);return;}
            }
          }finally{loadingPattern=false;}
        }
        sourceMode();
        const snippet=extension?extension:copy?copied:starter ? starter.content : op==='insert-home'?'<!-- wp:home-link /-->':op==='insert-page'
          ? '<!-- wp:navigation-link '+JSON.stringify({kind:'post-type',type:'page',id})+' /-->'
          : '<!-- wp:block '+JSON.stringify({ref:id})+' /-->';
        const area=form.elements.namedItem('content');
        area.value+= (area.value.trim() ? '\n\n' : '')+snippet;
        area.dispatchEvent(new Event('input',{bubbles:true}));
        area.focus();area.setSelectionRange(area.value.length,area.value.length);
        if(extension)show(t('Inserted in source mode. Check any required public fields before saving.'),false,editorLang);
        if(starter||copy) show(t('Inserted an editable copy in source mode. Save to keep it.'),false,editorLang);
        if(op==='insert-pattern') show(t('Synced pattern added. This block uses source editing.'),false,editorLang);
      }
    });
  }
  function previewMedia(m){
    if (!m.source_url) return '<p>Original media pending import.</p>';
    const src=e(m.source_url);
    if(m.media_type==='image') return `<img loading="lazy" src="${e(m.media_details.sizes.thumbnail?.source_url || m.source_url)}" alt="${e(m.alt_text)}">`;
    if(m.mime_type.startsWith('audio/')) return `<audio controls preload="none" src="${src}"></audio>`;
    if(m.mime_type.startsWith('video/')) return `<video controls preload="metadata" src="${src}"></video>`;
    return '<p>PDF · download only</p>';
  }
  async function media() {
    const family=params.get('media_type')||'';
    const q={ context:'edit', page:params.get('paged') || 1, per_page:24 };
    const search=params.get('s')||'';
    if(search) q.search=search;
    if(family) q.media_type=family;
    const { data, pages } = await call(url('media',q));
    const canRepair=m=>m.media_type==='image'&&m.status==='inherit'&&m.source_url&&m.missing_image_sizes?.length>0;
    const pending=new Set();
    const kinds=[['','All'],['image','Images'],['audio','Audio'],['video','Video'],['application','Documents']];
    const accept='image/jpeg,image/png,image/gif,image/webp,audio/wav,audio/mpeg,audio/ogg,video/mp4,video/webm,application/pdf';
    panel.innerHTML=intro('Media library')+
      `<form id="upload" class="card inline">${input('file','Select a file','','file','required accept="'+accept+'"')}${input('alt_text','Alternative text')}<button>Upload</button></form>
      <p>Uploads are public. Maximum size 10 MiB.</p>
      <form action="${e(admin+'upload.php')}" method="get" class="inline" role="search">
        <input type="hidden" name="media_type" value="${e(family)}">
        ${input('s','Search media',search,'search','maxlength="500"')}<button>Search</button>
        ${search?link(url(admin+'upload.php',{media_type:family}),'Clear'):''}
      </form>
      <div class="actions">${kinds.map(([k,label])=>link(url(admin+'upload.php',{media_type:k,s:search}),label,family===k?'button':'')).join(' ')}</div>
      <div class="photos">${data.map(m => `<article class="card">${previewMedia(m)}<h3>${e(m.title.raw)}</h3>
      <p>#${e(m.id)} · ${m.media_type==='image'?m.media_details.width+' × '+m.media_details.height:e(m.mime_type)} · ${Math.ceil((m.media_details.filesize || 0)/1024)} KiB</p>
      ${canRepair(m)?`<p>Missing image sizes: ${e(m.missing_image_sizes.join(', '))}</p>${button('repair:'+m.id,'Rebuild missing sizes')}`:''}
      <div class="actions">${m.source_url?link(m.source_url,m.mime_type==='application/pdf'?'Download':'View ↗'):''}${m.media_type==='image'?button('edit:'+m.id,'Alt text')+button('rotate:'+m.id,'Rotate copy'):''}${button('delete:'+m.id,'Delete','danger')}</div></article>`).join('')}</div>`+nav(pages);
    submit('#upload',async (d,form) => {
      if(d.file.size>10*1024*1024) throw new Error('Maximum upload is 10 MiB.');
      const body=new FormData(form);
      body.set('title',d.file.name);
      await call('media',body,'POST');await media();show('File uploaded.');
    });
    handle(async (op,id) => {
      const original=data.find(m=>m.id===Number(id));
      if(!original||pending.has(id)) return;
      if(op==='repair'){
        if(!canRepair(original)) return;
        pending.add(id);
        try{
          const result=await call('media/'+id+'/post-process',{action:'create-image-subsizes',version:original.version});
          if(result.data.missing_image_sizes?.length) throw new Error('Some sizes are still missing. Reload the library.');
          await media();show('Missing image sizes rebuilt. Original unchanged.');
        } finally {pending.delete(id);}
        return;
      }
      if(op==='rotate'){
        await call('media/'+id+'/edit',{src:original.source_url,modifiers:[{type:'rotate',args:{angle:90}}]});
        show('Created a new image. The original is unchanged.');
      }
      if(op==='delete'&&confirm('Delete this file permanently?')) await call('media/'+id+'?force=true&version='+encodeURIComponent(original.version),undefined,'DELETE');
      if(op==='edit'){
        const value=prompt('Alternative text',original.alt_text);
        if(value!==null) await call('media/'+id,{alt_text:value,version:original.version});
      }
      await media();
    });
  }
  async function taxonomy(){
    const custom=page==='custom_terms';
    const id=custom ? params.get('taxonomy') : page==='tags'?'post_tag':'category';
    const definition=await get('taxonomies/'+encodeURIComponent(id));
    const route=definition.rest_base;
    const { data, pages }=await call(url(route,{ per_page:30,page:params.get('paged') || 1 }));
    panel.innerHTML=intro(definition.name)+
      `<form class="card inline" id="new-term">${input('name','Name','','text','required')}${input('slug','Slug (optional)')}${definition.hierarchical ? input('parent','Parent ID',0,'number','min="0"') : ''}<button>Add term</button></form>`+
      table(['Name','Slug','Posts',''],data.map(t=>row([link(t.link,t.name),e(t.slug),t.count,button('edit:'+t.id,'Rename')+' '+button('delete:'+t.id,'Delete','danger')]))) + nav(pages);
    submit('#new-term',async d => {if(!d.slug) delete d.slug;await call(route,d);await taxonomy();});
    handle(async (op,id)=>{
      if(op==='delete'&&confirm('Delete this term? Posts will be retained.')) await call(route+'/'+id+'?force=true',undefined,'DELETE');
      if(op==='edit'){
        const name=prompt('Name',data.find(t=>t.id===Number(id)).name);
        if(name) await call(route+'/'+id,{name});
      }
      await taxonomy();
    });
  }
  async function comments() {
    const statuses=[['all','All'],['hold','Pending'],['approved','Approved'],['spam','Spam'],['trash','Trash']];
    const actions=[['approved','Approve'],['hold','Hold'],['spam','Mark as spam'],['trash','Move to Trash']];
    const kinds=[['','All types'],['comment','Comment'],['pingback','Pingback'],['trackback','Trackback']];
    const labels=items=>items.map(([key,text])=>[key,t(text)]);
    const choose=(list,key)=>list.find(([k])=>k===params.get(key))?.[0] ?? list[0][0];
    const status=choose(statuses,'comment_status'), kind=choose(kinds,'comment_type');
    const search=params.get('s')||'', post=params.get('p')||'';
    const query={context:'edit',status,page:params.get('paged')||1,per_page:20,
      _fields:'id,post,parent,author_name,type,date,status,content.raw,version,can_reply'};
    if(search)query.search=search;
    if(kind)query.type=kind;
    if(/^[1-9]\d*$/.test(post))query.post=post;
    const {data,pages,count}=await call(url('comments',query));
    const find=id=>data.find(item=>String(item.id)===String(id));
    const lang=document.body.dataset.commentsCatalog?'ja':'en';
    const tell=(key,fail=false)=>show(t(key),fail,lang);
    const stateLabel=value=>t(statuses.find(([k])=>k===value)?.[1] || value);
    const out=comment=>{
      const controls=actions.filter(([k])=>k!==comment.status)
        .map(([k,text])=>button(k+':'+comment.id,t(text),k==='trash'?'danger':'outline'));
      controls.unshift(button('edit:'+comment.id,t('Quick Edit')));
      if(comment.can_reply)controls.push(button('reply:'+comment.id,t('Reply')));
      return row([
        `<label><input type="checkbox" name="selected" value="${comment.id}"> #${comment.id}</label>`,
        `<strong>${e(comment.author_name)}</strong><br><small>${e(shortDate(comment.date))}</small>`,
        `<p>${e(comment.content.raw)}</p>`+link(url(admin+'edit-comments.php',{p:comment.post}),t('Post')+' #'+comment.post)+
        ' · '+e(t(kinds.find(([k])=>k===comment.type)?.[1]||'Comment'))+(comment.parent?' · '+e(t('In reply to'))+' #'+comment.parent:''),
        pill(stateLabel(comment.status)),`<div class="actions">${controls.join(' ')}</div>`
      ]);
    };
    panel.innerHTML=intro(t('Comments')+' ('+count+')')+
      `<form class="filter" method="get">
      ${select('comment_status',t('Status'),labels(statuses),status)}
      ${select('comment_type',t('Type'),labels(kinds),kind)}
      ${input('s',t('Search'),search,'search','maxlength="500"')}
      ${query.post?`<input type="hidden" name="p" value="${e(query.post)}">`:''}
      <button class="outline">${e(t('Filter'))}</button>${link(admin+'edit-comments.php',t('Clear filters'))}</form>
      <div id="comment-editor"></div>`+
      (data.length?`<form id="comment-bulk" class="actions">
      <label><input type="checkbox" id="comment-all"> ${e(t('Select page'))}</label>
      ${select('action',t('Bulk actions'),[['',t('Choose an action')],...labels(actions)],'')}
      <button>${e(t('Apply'))}</button></form>`:'')+
      table(['Select','Author','Comment','Status','Moderation'].map(t),data.map(out))+nav(pages);
    const editor=panel.querySelector('#comment-editor');
    const boxes=()=>Array.from(panel.querySelectorAll('input[name="selected"]'));
    panel.querySelector('#comment-all')?.addEventListener('change',event=>{
      for(const box of boxes())box.checked=event.target.checked;
    });
    let busy=false,editing=null;
    async function save(route,body){
      if(busy)return;
      busy=true;
      let saved=false;
      try{
        await call(route,body);
        saved=true;
        await comments();
        tell('Changes saved.');
      }catch(err){
        if(!saved){busy=false;throw err;}
        // Never repeat an accepted write: a filtered last page can disappear.
        if(err.status===400&&Number(query.page)>1){
          const q=new URLSearchParams(params);q.set('paged',String(Number(query.page)-1));
          location.assign(location.pathname+'?'+q);return;
        }
        tell('Saved. Reload to see the updated list.',true);
      }
    }
    function leave(){
      if(!editing)return true;
      if(editor.querySelector('textarea').value!==editing.initial&&!confirm(t('Discard unsaved comment text?')))return false;
      editing=null;
      editor.replaceChildren();
      return true;
    }
    submit('#comment-bulk',async ({action})=>{
      if(busy)return;
      const selected=boxes().filter(box=>box.checked).map(box=>find(box.value));
      if(!selected.length||selected.some(item=>!item)||!actions.some(([k])=>k===action)){
        tell('Select comments and an action.',true);return;
      }
      if(!confirm(t('Apply to the selected comments?')+' ('+selected.length+')')||!leave())return;
      await save('comments/moderate',{status:action,items:selected.map(({id,version})=>({id,version}))});
    });
    handle(async(op,id)=>{
      if(busy)return;
      if(op==='cancel'){leave();return;}
      const item=find(id);
      if(!item)return;
      if(op==='edit'||op==='reply'){
        const isReply=op==='reply';
        if((isReply&&!item.can_reply)||!leave())return;
        const initial=isReply?'':item.content.raw;
        const heading=t(isReply?'Reply':'Quick Edit')+' #'+item.id;
        editor.innerHTML=`<form id="comment-form" class="card"><h2>${e(heading)}</h2>
          ${textarea('content',t('Comment'),initial,5)}
          <div class="actions"><button>${e(t(isReply?'Publish reply':'Save changes'))}</button>
          ${button('cancel',t('Cancel'))}</div></form>`;
        const area=editor.querySelector('textarea');
        const current={initial:area.value};
        editing=current;
        area.focus();
        submit('#comment-form',async ({content})=>{
          if(busy||editing!==current)return;
          if(!content?.trim()){tell('Enter a comment.',true);return;}
          if(isReply)await save('comments',{post:item.post,parent:item.id,parent_version:item.version,content});
          else await save('comments/'+item.id,{version:item.version,content});
        });
        return;
      }
      if(!actions.some(([k])=>k===op)||!leave())return;
      await save('comments/'+item.id,{version:item.version,status:op});
    });
  }
  const roles = ['subscriber','contributor','author','editor','administrator'].map(v=>[v,t(v)]);
  let handlingSessions=false;
  async function endSessions(id,label){
    if(handlingSessions)return;
    const own=String(id)===document.body.dataset.currentUser;
    const prompt=own?t('Log out all your other browsers on this site?'):
      t('End all browser sessions on this site for %s? Application passwords are unaffected.').replace('%s',()=>label);
    if(!confirm(prompt))return;
    handlingSessions=true;
    try {
      const response=await fetch(admin+'admin-ajax.php',{
        method:'POST',headers:{'X-WP-Nonce':nonce,'Content-Type':'application/json'},
        body:JSON.stringify({action:'destroy-sessions',user_id:id})
      });
      const result=await response.json();
      if(!response.ok||result.success!==true||result.data?.kept_current!==own)throw new Error();
      show(own?t('You are now logged out everywhere else.'):t('This user’s browser sessions have ended.'),false,panel.lang);
    } catch {
      show(t('Could not end sessions. Reload this page and try again.'),true,panel.lang);
    } finally {handlingSessions=false;}
  }
  async function reviewRemoval(){
    const id=params.get('remove');
    const back=admin+'users.php';
    if(!/^[1-9][0-9]{0,14}$/.test(id)||id===document.body.dataset.currentUser)throw new Error(t('Select a different local user.'));
    const route='users/'+id;
    const selected=await get(url(route,{context:'edit',_fields:'id,username,wpr_account_kind'}));
    if(selected.wpr_account_kind!=='local')throw new Error(t('Select a different local user.'));
    panel.innerHTML=intro(t('Review account removal'),link(back,t('Cancel')))+
      `<form class="card" id="review-removal">
        <p><strong>${e(selected.username)} · #${e(id)}</strong></p>
        <p>${e(t('Back up the site first. Content must be reassigned to a local author, editor or administrator.'))}</p>
        ${input('reassign',t('New owner: user ID'),'','number','required min="1" step="1"')}
        <button>${e(t('Review reassignment'))}</button></form><div data-summary aria-live="polite"></div>`;
    const summary=panel.querySelector('[data-summary]');
    const owner=panel.querySelector('[name="reassign"]');
    const review=panel.querySelector('#review-removal');
    let token=0,deleting=false;
    const clear=()=>{token++;summary.innerHTML='';};
    owner.addEventListener('input',clear);
    submit('#review-removal',async d=>{
      if(deleting)return;
      clear();
      const seq=token;
      if(!/^[1-9][0-9]{0,14}$/.test(d.reassign)||d.reassign===id)throw new Error(t('Select a different local user.'));
      const {wpr_reassignment:plan}=await get(url(route,{context:'edit',wpr_reassign:d.reassign,_fields:'wpr_reassignment'}));
      if(seq!==token||owner.value!==d.reassign)return;
      if(String(plan.from)!==id||String(plan.to)!==d.reassign||plan.username!==selected.username||!/^[0-9a-f]{64}$/.test(plan.plan_sha256))
        throw new Error(t('Review the current accounts again.'));
      const privateWork=plan.private_autosaves>0||plan.private_templates>0;
      const metrics=[['Content records',plan.content],['Nonpublic or protected',plan.nonpublic_or_protected],['Saved revisions',plan.revisions],
        ['Former paths',plan.former_paths],['Comments retained',plan.retained_comments],['Private autosaves',plan.private_autosaves],
        ['Private templates',plan.private_templates]];
      summary.innerHTML=`<form id="confirm-removal" class="card">
        <h2>${e(plan.username)} (#${e(plan.from)}) → ${e(plan.assignee)} (#${e(plan.to)} · ${e(t(plan.role))})</h2>
        <dl>${metrics.map(([k,v])=>`<dt>${e(t(k))}</dt><dd>${e(v)}</dd>`).join('')}</dl>
        <p>${e(t('This permanently deletes the account, sessions and profile. Comments and their author details remain. This is not a privacy erasure.'))}</p>
        ${privateWork?`<label><input type="checkbox" required name="discard" value="yes"> ${e(t('Permanently discard the private copies listed above. They cannot transfer to the new owner.'))}</label>`:''}
        ${input('username',t('Type the username to remove')+': '+plan.username,'','text','required autocomplete="off"')}
        <button class="danger">${e(t('Delete account and reassign content'))}</button> ${link(back,t('Cancel'))}</form>`;
      submit('#confirm-removal',async data=>{
        if(deleting||seq!==token||owner.value!==d.reassign)return;
        if(data.username!==plan.username||privateWork&&data.discard!=='yes')throw new Error(t('Review the current accounts again.'));
        if(!confirm(plan.username+' → '+plan.assignee+'\n'+t('Permanently delete this account now?')))return;
        deleting=true;owner.disabled=true;clear();
        const params={force:'true',reassign:d.reassign,wpr_review:plan.plan_sha256};
        if(privateWork)params.wpr_discard_private='true';
        try{
          await call(url(route,params),undefined,'DELETE');
          review.hidden=true;
          summary.innerHTML=`<p>${link(back,t('Users'))}</p>`;
          show(t('Account removed and content reassigned.'),false,panel.lang);
        }catch(error){owner.disabled=false;deleting=false;throw error;}
      });
    });
  }
  async function users(){
    if(params.has('remove'))return reviewRemoval();
    const search=(params.get('s')||'').trim().slice(0,160);
    const filter=roles.find(([k])=>k===params.get('role'))?.[0]||'';
    const sort=[['name',t('Name')],['registered_date',t('Registered')],['id','ID']];
    const orderby=sort.find(([k])=>k===params.get('orderby'))?.[0]||'name';
    const order=params.get('order')==='desc'?'desc':'asc';
    const q={context:'edit',per_page:30,page:params.get('paged')||1,orderby,order};
    if(filter)q.roles=filter;
    if(search)Object.assign(q,{search,search_columns:'id,username,name,slug'});
    const {data,pages,count}=await call(url('users',q));
    const own=u=>String(u.id)===document.body.dataset.currentUser;
    const local=u=>!u.wpr_account_kind||u.wpr_account_kind==='local';
    const actions=u=>{
      if(own(u))return link(admin+'profile.php',t('My profile'));
      if(u.wpr_account_kind==='network_member')return pill(t('Network member'));
      if(!local(u))return pill(t(u.wpr_account_kind==='imported_author'?'Imported byline only':'Network operator'));
      return `<div class="inline">${select('next-role-'+u.id,t('New role for')+' '+(u.username||u.name),roles,u.roles[0])}
        ${button('role:'+u.id,t('Change role'))}${button('logout:'+u.id,t('Log out user'),'danger')}
        ${link(url(admin+'users.php',{remove:u.id}),t('Review account removal'))}</div>`;
    };
    panel.innerHTML = intro(t('Users'))+
      `<form method="get" action="${e(admin+'users.php')}" class="inline card" role="search">
      ${input('s',t('Name, username, slug or ID'),search,'search','maxlength="160"')}
      ${select('role',t('Role'),[['',t('All roles')],...roles],filter)}
      ${select('orderby',t('Sort by'),sort,orderby)}
      ${select('order',t('Order'),[['asc',t('Ascending')],['desc',t('Descending')]],order)}
      <button>${e(t('Filter'))}</button>${link(admin+'users.php',t('Reset filters'))}</form>
      <p role="status">${e(t('Users'))}: ${e(count||data.length)}</p>`+
      table([t('Name'),t('Email'),t('Role'),t('Registered'),t('Actions')],data.map(u=>row([
        `<strong>${e(u.name)}</strong><br><small>${e(u.username)} · #${e(u.id)}</small>`,
        e(u.email),pill(t(u.roles[0])),e(shortDate(u.registered_date||'')),actions(u)])))+
      nav(pages)+`<h2>${e(t('Add user'))}</h2><form id="new-user" class="card narrow">
      ${input('username',t('Username'),'','text','required') }${input('email',t('Email'),'','email','required')}
      ${input('password',t('Password'),'','password','required minlength="12" autocomplete="new-password"')}
      ${select('role',t('Role'),roles,'subscriber')}<button>${e(t('Add user'))}</button></form>`;
    submit('#new-user',async d=>{await call('users',d);await users();show(t('Account created.'),false,panel.lang);});
    const pending=new Set();
    handle(async (action,id)=>{
      const target=data.find(u=>u.id===Number(id));
      if(!target||own(target)||!local(target)||pending.has(id))return;
      if(action==='logout')return endSessions(target.id,target.name);
      if(action!=='role')return;
      const role=panel.querySelector('[name="next-role-'+target.id+'"]')?.value;
      if(role===target.roles[0]||!roles.some(([key])=>key===role)){
        show(t('Choose a different role.'),true,panel.lang);return;
      }
      const detail=`${target.username||target.name} (#${target.id}): ${t(target.roles[0])} → ${t(role)}`;
      if(!confirm(detail+'\n'+t('Revoke sessions, reset links and application passwords?')))return;
      pending.add(id);
      try{
        await call('users/'+target.id,{roles:[role],wpr_expected_role:target.roles[0]});
        // A role filter can lose its last match on this page. A fresh first
        // page avoids a now-invalid paged request and preserves the filters.
        if(filter&&data.length===1&&Number(q.page)>1){
          const next=new URLSearchParams(params);next.delete('paged');
          location.assign(admin+'users.php?'+next);return;
        }
        await users();show(t('Role changed.'),false,panel.lang);
      }finally{pending.delete(id);}
    });
  }
  // Load this account's queue on demand. Refresh only its region:
  // never discard the profile form or a just-revealed application key.
  function privacyRequests(region){
    const names={export:t('Personal report'),'anonymize-comments':t('Comment identity removal')};
    const states={pending:t('Awaiting your confirmation'),confirmed:t('Awaiting administrator review'),
      completed:t('Processed'),withdrawn:t('Withdrawn'),expired:t('Expired')};
    let busy=false,records=[];
    async function exchange(body){
      const reply=await fetch(admin+'privacy-requests.php',{
        method:body?'POST':'GET',headers:{'X-WP-Nonce':nonce,'Content-Type':'application/json'},
        body:body?JSON.stringify(body):undefined
      });
      if(!reply.ok)throw new Error();
      return reply.json();
    }
    function display(items){
      if(!Array.isArray(items)||items.some(i=>!Object.hasOwn(names,i.action)||!Object.hasOwn(states,i.state)
        ||!/^[a-f0-9]{64}$/.test(i.request_id)||!Number.isSafeInteger(i.created_at)||!Number.isSafeInteger(i.expires_at)))throw new Error();
      records=items;
      const pending=kind=>items.some(i=>i.action===kind&&['pending','confirmed'].includes(i.state));
      const controls=(pending('export')?'':button('privacy-request:export',t('Request a report')))+
        (pending('anonymize-comments')?'':button('privacy-request:anonymize-comments',t('Request comment identity removal')));
      const stamp=seconds=>e(shortDate(new Date(seconds*1000).toISOString()));
      region.innerHTML='<div class="actions">'+controls+'</div>'+table([t('Request'),t('Status'),t('Created (UTC)'),t('Expires (UTC)'),t('Actions')],items.map(i=>{
        const active=['pending','confirmed'].includes(i.state);
        const tools=(i.state==='pending'?button('privacy-confirm:'+i.request_id,t('Confirm request')):'')+
          (active?button('privacy-withdraw:'+i.request_id,t('Withdraw')):'');
        return row([e(names[i.action]),e(states[i.state]),stamp(i.created_at),active?stamp(i.expires_at):'–',tools]);
      }));
      region.focus();
    }
    return async function operate(operation,id){
      if(busy||!region)return;
      busy=true;
      region.setAttribute('aria-busy','true');
      try {
        let body;
        if(operation==='privacy-request'){
          if(!Object.hasOwn(names,id))return;
          body={operation:'request',action:id};
        }else if(operation==='privacy-confirm'||operation==='privacy-withdraw'){
          const current=records.find(i=>i.request_id===id);
          if(!current||!['pending','confirmed'].includes(current.state))return;
          const approve=operation==='privacy-confirm';
          if(approve&&current.state!=='pending')return;
          const remove=current.action==='anonymize-comments';
          const prompt=approve?(remove?t('Allow an administrator to remove your identity from eligible comments? Comment text, dates, replies and metadata stay on the site.'):
            t('Allow an administrator to prepare a private report with your profile, matching comments and public upload links?')):
            t('Withdraw this request before processing?');
          if(!confirm(prompt))return;
          body={operation:approve?'confirm':'withdraw',action:current.action,request_id:id};
          if(remove&&approve)body.retain_comment_text=true;
        }else if(operation!=='privacy-refresh')return;
        if(body)await exchange(body);
        display((await exchange()).requests);
      }catch{
        records=[];
        region.textContent=t('Could not verify request status. Refresh this list before trying again.');
      }finally{
        busy=false;
        region.setAttribute('aria-busy','false');
      }
    };
  }
  async function profile(){
    const me=await get('users/me?context=edit');
    const linked=me.wpr_account_kind==='network_member';
    const keys=linked?[]:await get('users/me/application-passwords');
    const preference=me.wpr_locale_preference??'';
    panel.innerHTML = intro(t('My profile'))+`<form id="profile" class="card narrow">
      ${select('locale',t('Language'),[['',t('Site default')],['en_US','English'],['ja','日本語']],preference)}
      ${input('first_name',t('First name'),me.first_name,'text','maxlength="250" autocomplete="given-name"')}
      ${input('last_name',t('Last name'),me.last_name,'text','maxlength="250" autocomplete="family-name"')}
      ${input('nickname',t('Nickname'),me.nickname,'text','required maxlength="250" autocomplete="nickname"')}
      ${input('name',t('Display name'),me.name,'text','required maxlength="250"')}
      ${linked?`<p>${e(t('Your email and password are managed on the primary site.'))}</p>`:input('email',t('Email'),me.email,'email','required')}${input('url',t('Website'),me.url,'url')}
      ${textarea('description',t('Biography'),me.description)} ${linked?'':input('current_password',t('Current password (required for email or password changes)'),'','password','autocomplete="current-password"')}
      ${linked?'':input('password',t('New password (optional)'),'','password','minlength="12" autocomplete="new-password"')}
      <button>${e(t('Save changes'))}</button></form>
      <h2>${e(t('Sessions'))}</h2><p>${e(t('Keep this browser signed in. Application passwords are unaffected.'))}</p>
      ${button('logout',t('Log out everywhere else'))}
      ${linked?'':`<h2>${e(t('Privacy requests'))}</h2>
      <p>${e(t('Confirm in this browser within 24 hours and stay signed in until review. Nothing is emailed or removed automatically.'))}</p>
      <p>${e(t('Comment identity removal keeps the text, dates, replies and metadata.'))}</p>
      ${button('privacy-refresh',t('View or refresh requests'))}
      <div id="privacy-requests" tabindex="-1" aria-live="polite"></div>
      <h2>${e(t('Application passwords'))}</h2><p>${e(t('Each password grants your current REST permissions. Use a different password per client.'))}</p>
      <form class="inline card" id="new-key">${input('name',t('Application name'),'','text','required')}<button>${e(t('Generate'))}</button></form>
      <div id="one-time"></div><div id="application-list"></div>`}`;
    const list=panel.querySelector('#application-list'),area=panel.querySelector('#one-time');
    const keyRoute='users/me/application-passwords';
    let keyBusy=false,revealed=null;
    function renderKeys(){
      list.innerHTML=table([t('Name'),t('Created'),t('Last used (UTC)'),''],keys.map(k=>row([
        e(k.name),e(shortDate(k.created)),e(k.last_used?shortDate(k.last_used):t('Never')),
        button('rename:'+k.uuid,t('Rename'))+button('revoke:'+k.uuid,t('Revoke'),'danger')
      ])))+(keys.length?button('revoke-all',t('Revoke all application passwords'),'danger'):'');
    }
    if(!linked)renderKeys();
    submit('#profile',async d=>{
      if(!d.password)delete d.password;
      await call('users/me',d);
      if(d.password)location.assign(root+'/wp-login.php');
      else if(d.locale!==preference)location.reload();
      else show(t('Profile saved.'),false,panel.lang);
    });
    if(linked){
      handle(async action=>{if(action==='logout')return endSessions(me.id,me.name);});
      return;
    }
    const privacy=privacyRequests(panel.querySelector('#privacy-requests'));
    submit('#new-key',async (d,form)=>{
      if(keyBusy)return;
      keyBusy=true;
      try {
        const {password,...item}=(await call(keyRoute,d)).data;
        // Display the sole copy immediately. Do not risk losing it to a
        // failed second request or replace unrelated pending profile edits.
        area.innerHTML=`<p>${e(t('Copy this password now. It is displayed only once.'))}</p><input readonly aria-label="${e(t('New application password'))}">`;
        area.querySelector('input').value=password;
        area.querySelector('input').select();
        revealed=item.uuid;
        keys.unshift(item);
        form.reset();
        renderKeys();
      } finally {keyBusy=false;}
    });
    handle(async (action,uuid)=>{
      if(action==='logout')return endSessions(me.id,me.name);
      if(action.startsWith('privacy-'))return privacy(action,uuid);
      if(keyBusy)return;
      const index=keys.findIndex(item=>item.uuid===uuid);
      if(index===-1&&action!=='revoke-all')return;
      keyBusy=true;
      try {
        if(action==='rename'){
          const name=prompt(t('Application name'),keys[index].name)?.trim();
          if(!name||name===keys[index].name)return;
          keys[index]=(await call(keyRoute+'/'+uuid,{name},'PATCH')).data;
          show(t('Application name updated.'),false,panel.lang);
        } else if(action==='revoke'&&confirm(t('Revoke this application password?'))){
          await call(keyRoute+'/'+uuid,undefined,'DELETE');
          keys.splice(index,1);
          if(revealed===uuid){area.replaceChildren();revealed=null;}
          show(t('Application password revoked.'),false,panel.lang);
        } else if(action==='revoke-all'&&keys.length&&confirm(t('Revoke all application passwords for this account? All connected REST clients will lose access.'))){
          await call(keyRoute,undefined,'DELETE');
          keys.length=0;revealed=null;
          area.replaceChildren();
          show(t('All application passwords revoked.'),false,panel.lang);
        } else return;
        renderKeys();
      } finally {keyBusy=false;}
    });
  }
  async function settings(){
    const [s,menus,images,patterns]=await Promise.all([get('settings'),get('navigation?status=publish&per_page=100&_fields=id,title'),
      get('media?media_type=image&per_page=100&_fields=id,title,media_details'),
      get('blocks?per_page=100&status=publish&_fields=id,title')]);
    const hasClassic=Object.hasOwn(s,'classic_primary');
    const classic=hasClassic?await get('menus?per_page=100&_fields=id,name'):[];
    let navChoice=s.classic_primary?'classic:'+s.classic_primary:(s.primary_navigation??0);
    const menuOptions=[[0,t('Automatic page list')],...menus.map(menu=>[menu.id,decode(menu.title.rendered)]),
      ...classic.map(menu=>['classic:'+menu.id,t('Classic menu')+' · '+menu.name])];
    if(!menuOptions.some(([id])=>String(id)===String(navChoice)))menuOptions.push([navChoice,t('Header menu')+' #'+navChoice]);
    const imageField=(key,label)=>{
      const choices=images.filter(({media_details: d}) => d?.width>0 && d.height>0 &&
        (key!=='site_icon' || d.width===d.height && d.width>=512));
      return input(key,t(label),s[key]??0,'number',`min="0" step="1" required list="${key}-choices" aria-describedby="image-help"`)+
        `<datalist id="${key}-choices">${option(0,t('No image'))}${choices.map(m=>option(m.id,
          decode(m.title.rendered)+' · '+m.media_details.width+' × '+m.media_details.height)).join('')}</datalist>`;
    };
    const imageSizes=[
      ['thumbnail','Thumbnail',150,150],['medium','Medium',300,300],
      ['medium_large','Medium large',768,0],['large','Large',1024,1024]
    ].map(([name,label,w,h])=>{
      const sizeField=(axis,text,def)=>{
        const key=name+'_size_'+axis;
        return input(key,t(label)+' · '+t(text),s[key]??def,'number',
          'min="0" max="2048" step="1" required aria-describedby="size-help"');
      };
      return sizeField('w','Width',w)+sizeField('h','Height',h);
    }).join('');
    panel.innerHTML=intro(t('Settings'))+`<form id="settings" class="card narrow">
      ${input('title',t('Site title'),s.title,'text','required')}${input('description',t('Tagline'),s.description)}${input('email',t('Administration email'),s.email,'email','required')}
      <p id="image-help">${e(t('Choose from recent public images or enter a media ID. Icons must be square and at least 512 × 512 pixels. Use 0 to remove.'))}
      ${link(admin+'upload.php?media_type=image',t('Media library'))}</p>
      ${imageField('site_logo','Site logo ID')}${imageField('site_icon','Site icon ID')}
      ${input('timezone',t('Site timezone'),s.timezone,'text','required maxlength="80" placeholder="Asia/Tokyo"')}
      <p>${e(t('Use UTC, an IANA city such as Asia/Tokyo, or a fixed offset such as +05:45. Existing scheduled instants stay fixed.'))}</p>
      ${input('date_format',t('Date format'),s.date_format,'text','required maxlength="80"')}
      ${input('time_format',t('Time format'),s.time_format,'text','required maxlength="80"')}
      ${select('language',t('Site language'),[['en_US','English'],['ja','日本語']],s.language)}
      ${select('start_of_week',t('Week starts on'),['Sunday','Monday','Tuesday','Wednesday','Thursday','Friday','Saturday'].map((day,i)=>[i,t(day)]),s.start_of_week)}
      ${input('permalink_structure',t('Permalink format (blank for plain links)'),s.permalink_structure)}
      ${input('category_base',t('Category base'),s.category_base,'text','maxlength="240" placeholder="category"')}
      ${input('tag_base',t('Tag base'),s.tag_base,'text','maxlength="240" placeholder="tag"')}
      <p>${e(t('Use local paths like library/topics. Blank restores the default.'))}</p>
      <details><summary>${e(t('Image sizes'))}</summary>
      <p id="size-help">${e(t('Pixels, 0–2048. A single zero keeps proportions. Two zeroes disable a size. Changes do not replace existing files.'))}</p>
      ${imageSizes}
      ${select('thumbnail_crop',t('Thumbnail crop'),[[true,t('Center crop')],[false,t('Fit inside')]],s.thumbnail_crop!==false)}
      </details>
      ${input('posts_per_page',t('Posts per page'),s.posts_per_page,'number','min="1" max="100" required')}
      ${input('posts_per_rss',t('Items per feed'),s.posts_per_rss,'number','min="1" max="100" required')}
      ${select('default_post_format',t('Default post format'),formatChoices(true),s.default_post_format||'0')}
      ${select('use_smilies',t('Emoticons'),[[true,t('Convert on display')],[false,t('Leave as text')]],s.use_smilies!==false)}
      ${select('rss_use_excerpt',t('Feed content'),[[false,t('Full articles')],[true,t('Excerpts only')]],s.rss_use_excerpt)}
      ${select('primary_navigation',t('Header menu'),menuOptions,navChoice)}
      ${input('sidebar_pattern',t('Sidebar pattern ID'),s.sidebar_pattern??0,'number','min="0" step="1" required list="sidebar-patterns" aria-describedby="sidebar-help"')}
      <datalist id="sidebar-patterns">${option(0,t('No sidebar pattern'))}${patterns.map(m=>option(m.id,decode(m.title.rendered))).join('')}</datalist>
      <p id="sidebar-help">${e(t('Use 0 to disable the pattern only. Active widgets are separate. Only layouts with {{sidebar}} show them.'))}</p>
      ${select('show_on_front',t('Homepage'),[['posts',t('Latest posts')],['page',t('A static page')]],s.show_on_front)}
      ${input('page_on_front',t('Homepage ID (0 = none)'),s.page_on_front,'number','min="0"')}
      ${input('page_for_posts',t('Posts page ID (0 = none)'),s.page_for_posts,'number','min="0"')}
      ${input('page_for_privacy_policy',t('Privacy policy page ID (0 = none)'),s.page_for_privacy_policy||0,'number','min="0"')}
      ${select('default_comment_status',t('Comments on new posts'),[['open',t('Open')],['closed',t('Closed')]],s.default_comment_status)}
      ${select('comment_registration',t('Who may comment'),[[false,t('Visitors and members')],[true,t('Logged-in users only')]],s.comment_registration??false)}
      ${select('close_comments_for_old_posts',t('Comments on older posts'),[[false,t('No age limit')],[true,t('Close automatically')]],s.close_comments_for_old_posts??false)}
      ${input('close_comments_days_old',t('Days after publication (0 disables the cutoff)'),s.close_comments_days_old??14,'number','min="0" max="36500" required')}
      ${select('thread_comments',t('Threaded comments'),[[true,t('Enable replies')],[false,t('Flat list')]],s.thread_comments)}
      ${input('thread_comments_depth',t('Maximum levels'),s.thread_comments_depth,'number','min="2" max="10" required')}
      ${select('page_comments',t('Comment pages'),[[true,t('Custom page size')],[false,t('Up to 100 per page')]],s.page_comments)}
      ${select('comment_page_mode',t('Count per comment page'),[['threads',t('Top-level threads')],['rows',t('Individual comments')]],s.comment_page_mode??'rows')}
      ${select('default_comments_page',t('Show by default'),[['oldest',t('Oldest page')],['newest',t('Newest page')]],s.default_comments_page??'oldest')}
      ${select('comment_order',t('Top-level order'),[['asc',t('Oldest first')],['desc',t('Newest first')]],s.comment_order??'asc')}
      ${input('comments_per_page',t('Comments per page'),s.comments_per_page,'number','min="1" max="100" required')}
      ${select('comment_moderation',t('Comment moderation'),[[true,t('Require approval')],[false,t('Publish immediately')]],s.comment_moderation)}
      ${select('users_can_register',t('Subscriber registration'),[[false,t('Registration closed')],[true,t('Open (no email verification)')]],s.users_can_register)}
      ${select('blog_public',t('Search engines'),[[true,t('Allow indexing')],[false,t('Discourage indexing')]],s.blog_public)}
      <button>${e(t('Save changes'))}</button></form>`;
    submit('#settings',async d=>{
      const intended=d.primary_navigation;
      if(d.primary_navigation!==undefined){
        const choice=String(d.primary_navigation);
        if(choice===String(navChoice)){
          // Saving an unrelated setting should not restore a stale selection.
          delete d.primary_navigation;
        }else if(choice.startsWith('classic:')){
          d.classic_primary=Number(choice.slice(8)); d.primary_navigation=0;
        }else if(hasClassic)d.classic_primary=0;
      }
      await call('settings',d);
      if(intended!==undefined)navChoice=intended;
      if(d.language!==s.language) location.reload();
      else show(t('Settings saved.'),false,panel.lang);
    });
  }
  async function widgets(focus=''){
    const live='sidebar-1',tray='wp_inactive_widgets';
    const [areas,items]=await Promise.all([get('sidebars'),get('widgets?context=edit&_fields=id,sidebar,instance,wpr_version')]);
    const active=areas.find(area=>area.id===live),inactive=areas.find(area=>area.id===tray);
    const version=active?.wpr_version;
    const ids=[...(active?.widgets||[]),...(inactive?.widgets||[])];
    if(!Number.isSafeInteger(version)||inactive?.wpr_version!==version||items.length!==ids.length||
      items.some((item,index)=>item.wpr_version!==version||item.id!==ids[index]||!/^block-[1-9][0-9]*$/.test(item.id)||
        item.sidebar!==(index<active.widgets.length?live:tray)||typeof item.instance?.raw?.content!=='string')){
      throw new Error(t('The list changed. Reload before editing.'));
    }
    const label=area=>area===live?t('Sidebar'):t('Inactive widgets');
    const zone=(area)=>`<section class="card"><h2>${e(label(area.id))}</h2>
      ${area.widgets.length?'<ol>'+area.widgets.map((id,i)=>{
        const action=(op,copy,style='outline')=>button(op+':'+id,copy+' · '+id,style);
        return `<li><div class="actions">${action('edit',t('Edit'))}
          ${i?action('up',t('Move up')):''}${i+1<area.widgets.length?action('down',t('Move down')):''}
          ${area.id===live?action('deactivate',t('Deactivate')):action('delete',t('Delete permanently'),'danger')}</div></li>`;
      }).join('')+'</ol>':'<p>'+e(t('No widgets.'))+'</p>'}</section>`;
    panel.innerHTML=intro(t('Widgets'),link(root+'/',t('View site')))+
      `<p>${e(t('Active widgets follow the optional pattern in layouts that include {{sidebar}}. Inactive widgets stay private.'))}</p>
      ${zone(active)}${zone(inactive)}
      <form id="widgets" class="card"><h2 data-widget-heading></h2>
      ${select('sidebar',t('Destination'),[[tray,label(tray)],[live,label(live)]],tray)}
      ${textarea('content',t('Block source'),'',7)}
      <p>${e(t('Up to 32 KiB per widget. The two lists share a 24-widget and 64 KiB limit.'))}</p>
      <div class="actions"><button type="submit">${e(t('Save widget'))}</button>
      ${button('new',t('New widget'))}</div></form>`;
    const form=panel.querySelector('#widgets');
    const source=form.elements.namedItem('content');
    const area=form.elements.namedItem('sidebar');
    let selected,busy=false;
    const say=(message,fail=false)=>show(t(message),fail,document.documentElement.lang);
    const dirty=()=>source.value!==(selected?.instance.raw.content||'')||area.value!==(selected?.sidebar||tray);
    const open=(item,move=true)=>{
      if(move&&dirty()&&!confirm(t('Discard your unsaved widget changes?')))return;
      selected=item;
      source.value=item?.instance.raw.content||'';
      area.value=item?.sidebar||tray;
      form.querySelector('[data-widget-heading]').textContent=item?t('Edit')+' · '+item.id:t('New widget');
      if(move)source.focus();
    };
    open(undefined,false);
    if(focus)panel.querySelector('[data-action="edit:'+focus+'"]')?.focus();
    const write=async(route,data,id,method='POST')=>{
      if(busy)return;
      busy=true;
      const buttons=[...panel.querySelectorAll('button, textarea, select')];
      buttons.forEach(node=>node.disabled=true);
      let committed=false;
      try{
        const result=await call(route,data,method);
        committed=true;
        await widgets(id||(method!=='DELETE'?result.data.id:''));
        say('Widgets saved.');
      }catch(err){
        if(committed)say('Saved, but refresh failed. Reload the page.',true);
        else if(err.status===409)say('The list changed. Reload before editing.',true);
        else show(err.message,true);
      }finally{
        if(!committed){buttons.forEach(node=>node.disabled=false);busy=false;}
      }
    };
    submit('#widgets',async data=>{
      if(busy)return;
      if(!data.content.trim()){say('Enter block source.',true);return;}
      if((data.sidebar===live||selected?.sidebar===live)&&!confirm(t('Change the public sidebar now?')))return;
      const id=selected?.id;
      await write(id?'widgets/'+id:'widgets',{id_base:'block',sidebar:data.sidebar,
        instance:{raw:{content:data.content}},wpr_version:version},id);
    });
    handle(async(op,id)=>{
      if(busy)return;
      if(op==='new'){open();return;}
      const item=items.find(w=>w.id===id);
      if(!item)return;
      if(op==='edit'){open(item);return;}
      if(dirty()){say('Save your edits or open a new widget first.',true);return;}
      if(op==='up'||op==='down'){
        const order=[...(item.sidebar===live?active:inactive).widgets];
        const i=order.indexOf(id),j=i+(op==='up'?-1:1);
        if(i<0||j<0||j>=order.length)return;
        if(item.sidebar===live&&!confirm(t('Change the public sidebar now?')))return;
        [order[i],order[j]]=[order[j],order[i]];
        await write('sidebars/'+item.sidebar,{widgets:order,wpr_version:version},id);
      }
      if(op==='deactivate'&&item.sidebar===live&&confirm(t('Move this widget to the inactive list?'))){
        await write('widgets/'+id+'?wpr_version='+version,undefined,id,'DELETE');
      }
      if(op==='delete'&&item.sidebar===tray&&confirm(t('Permanently delete this inactive widget?'))){
        await write('widgets/'+id+'?force=true&wpr_version='+version,undefined,'','DELETE');
      }
    });
  }
  // Deliberately load this panel on demand. Library writes and public
  // selection are separate; a stale view cannot remove a family or swap fonts.
  function fontManager(say){
    let state;
    const launch=()=>panel.querySelector('#native-fonts');
    const choices=slot=>['body','heading'].map(kind=>Number(slot.querySelector('[name="font-'+kind+'"]').value));
    const current=(slot,data)=>choices(slot).every((id,i)=>id===data.selected[i]);
    const normal=face=>face.fontStyle==='normal'&&['400','300 900'].includes(face.fontWeight);
    const label=face=>(face.fontStyle==='italic'?t('Italic'):t('Normal'))+' · '+face.fontWeight;
    const op=(name,slug,text)=>button('font-'+name+':'+slug,t(text));
    async function load(slot){
      const settings=await get('settings?_fields=wpr_body_font,wpr_heading_font,wpr_fonts_version');
      const version=settings.wpr_fonts_version;
      if(!Number.isSafeInteger(version)||version<0){
        slot.textContent=t('The local font library is not available on this site.');
        slot.hidden=false;slot.focus();return false;
      }
      const [catalog,installed]=await Promise.all([
        get('font-collections/bundled'),get('font-families?_embed=font_faces&per_page=100')
      ]);
      if(installed.some(item=>item.wpr_fonts_version!==version))throw Object.assign(new Error(),{status:409});
      const selected=[settings.wpr_body_font,settings.wpr_heading_font];
      const families=new Map();
      const options=[[0,t('Theme default')]];
      const cards=catalog.font_families.map(entry=>{
        const {fontFace,...family}=entry.font_family_settings;
        const slug=family.slug;
        if(!['inter','cardo'].includes(slug)||families.has(slug))throw new Error();
        const item=installed.find(row=>row.font_family_settings.slug===slug);
        const faces=item?item._embedded?.font_faces?.map(face=>face.font_face_settings)||[]:[];
        const next=fontFace.find(face=>!faces.some(f=>f.src[0]===face.src[0]));
        const active=!!item&&selected.includes(item.id);
        if(item&&faces.some(normal))options.push([item.id,family.name]);
        families.set(slug,{family,item,next,active});
        let actions='';
        if(!item)actions=op('install',slug,'Install locally');
        else if(active)actions=pill(t('In use'));
        else{
          if(next)actions+=button('font-face:'+slug,t('Add face')+' · '+label(next));
          actions+=op('remove',slug,'Remove family');
        }
        const list=faces.map(label).join(' / ')||t('No faces installed');
        return `<article class="card"><h3>${e(family.name)}</h3><p>${e(list)}</p>
          <div class="actions">${actions}${link(root+'/assets/native-fonts/'+slug+'-LICENSE.txt',t('Font license'))}</div></article>`;
      });
      if(selected.some(id=>!options.some(([key])=>id===key)))throw Object.assign(new Error(),{status:409});
      slot.innerHTML=`<h2>${e(t('Font library'))}</h2>
        <p>${e(t('Fonts are bundled locally. Installation alone does not change the site.'))}</p>
        <div class="theme-grid">${cards.join('')}</div>
        <div class="card">${select('font-body',t('Body font'),options,selected[0])}
        ${select('font-heading',t('Heading font'),options,selected[1])}
        ${button('font-apply',t('Apply fonts to site'))}</div>`;
      state={selected,families,version};
      slot.hidden=false;slot.focus();
      return true;
    }
    return async (action,slug)=>{
      const slot=launch();
      if(!slot)return;
      let changed=false;
      try{
        if(state&&action!=='font-apply'&&!current(slot,state)){
          say('Apply or undo your font choices first.',true);return;
        }
        if(action==='font-open'){
          state=null;await load(slot);return;
        }
        if(!state)return;
        const {version,families,selected}=state;
        const record=families.get(slug);
        if(action==='font-apply'){
          if(current(slot,state))return;
          const [body,heading]=choices(slot);
          const supported=id=>id===0||[...families.values()].some(row=>row.item?.id===id);
          if(!supported(body)||!supported(heading))return;
          await call('settings',{wpr_fonts_version:version,wpr_body_font:body,wpr_heading_font:heading});
        }else if(record&&!record.active){
          const {item,family,next}=record;
          if(action==='font-install'&&!item){
            await call('font-families',{font_family_settings:JSON.stringify(family),wpr_install_faces:true,wpr_fonts_version:version});
          }else if(action==='font-face'&&item&&next){
            await call('font-families/'+item.id+'/font-faces',{font_face_settings:JSON.stringify(next),wpr_fonts_version:version});
          }else if(action==='font-remove'&&item&&!selected.includes(item.id)){
            if(!confirm(t('Remove this family and its installed faces?')+'\n'+family.name))return;
            await call('font-families/'+item.id+'?force=true&wpr_fonts_version='+version,undefined,'DELETE');
          }else{return;}
        }else{return;}
        changed=true;
        state=null;
        if(await load(slot))say(action==='font-apply'?'Fonts applied.':'Font library updated.');
      }catch(err){
        state=null;slot.hidden=true;
        say(changed?'Change saved. Reopen the font library to verify.':
          err.status===409?'The font library changed. Reopen it before trying again.':'Could not verify the font library. Reopen it and check.',true);
      }
    };
  }

  async function themes(){
    const items=await get('themes');
    const active=items.find(item=>item.status==='active')?.stylesheet;
    const reviewed=new Map();
    const say=(message,fail=false)=>show(t(message),fail,panel.lang);
    const digest=value=>typeof value==='string'&&/^[0-9a-f]{64}$/.test(value);
    const text=key=>e(t(key));
    const action=(key,id,label)=>button(key+':'+id,t(label));
    const compare=entry=>`<dl>
      <dt>${text('Package SHA-256')}</dt><dd><code>${e(entry.revision)}</code></dd>
      <dt>${text('Browser JS · SHA-256')}</dt><dd><code>${e(entry.browser_script.sha256)}</code></dd>
      <dt>${text('CSS · SHA-256')}</dt><dd><code>${e(entry.stylesheet.sha256)}</code></dd>
      <dt>${text('Templates / parts / assets')}</dt><dd>${e(entry.templates)} / ${e(entry.parts)} / ${e(entry.assets)}</dd>
      <dt>${text('Patterns / placeholder links')}</dt><dd>${e(entry.patterns)} / ${e(entry.placeholders)}</dd>
      </dl>`;
    const card=item=>{
      const id=item.stylesheet;
      return `<article class="card" aria-labelledby="theme-${e(id)}">
        <div class="theme-preview ${e(id)}" aria-hidden="true">Aa</div>
        <h2 id="theme-${e(id)}">${e(item.name.raw)}</h2>
        <p>${e(item.description.raw)}</p><small>${e(item.author.raw)} · ${e(item.version)}</small>
        <div class="actions">${item.status==='active'?pill(t('Active')):action('activate',id,'Activate')}
        ${item.wpr_builtin?'':action('inspect',id,'Review versions')}</div>
        ${item.wpr_builtin?'':`<section class="theme-history" id="revisions-${e(id)}" tabindex="-1" aria-label="${text('Package history')}" hidden></section>`}
      </article>`;
    };
    panel.innerHTML=intro(t('Appearance'),link(root+'/',t('Visit site ↗')))+`<div class="theme-grid">${items.map(card).join('')}</div>
      <div class="actions">${button('font-open',t('Manage local fonts'))}</div>
      <section id="native-fonts" tabindex="-1" hidden aria-label="${text('Font library')}"></section>`;
    const manageFonts=fontManager(say);
    let busy=false;
    handle(async (op,id)=>{
      if(op.startsWith('font-')){
        if(busy)return;
        busy=true;panel.setAttribute('aria-busy','true');
        try{await manageFonts(op,id);}
        finally{busy=false;panel.setAttribute('aria-busy','false');}
        return;
      }
      const item=items.find(it=>it.stylesheet===id);
      if(!item||busy)return;
      busy=true;
      panel.setAttribute('aria-busy','true');
      let changed=false;
      try{
        const route='themes/'+encodeURIComponent(id)+'/wpr-';
        if(op==='inspect'&&!item.wpr_builtin){
          const slot=panel.querySelector('#revisions-'+id);
          reviewed.delete(id);
          slot.hidden=true;
          slot.textContent='';
          const info=await get(route+'revisions');
          if(info.stylesheet!==id||info.active!==(id===active)||!digest(info.current?.revision)
             ||item.wpr_revision!==info.current.revision){
            say('Theme changed. Reload and review again.',true);return;
          }
          const previous=info.previous;
          const ready=previous&&digest(previous.revision)&&previous.revision!==info.current.revision&&!info.invalid_previous;
          const revision=(label,entry)=>`<h3>${text(label)} · ${e(entry.name)} ${e(entry.version)}</h3>${compare(entry)}`;
          slot.innerHTML=revision('Installed',info.current)+(ready?
             revision('Previous build',previous)+`<p>${text(info.active?'Restoring updates the live site immediately.':'Restoring will not activate this theme.')}</p>`+
               action('restore',id,'Restore previous build'):
             `<p>${text(info.invalid_previous?'The saved copy could not be verified.':'No earlier build available.')}</p>`);
          if(ready)reviewed.set(id,{revision:info.current.revision,restore_revision:previous.revision,active:info.active});
          slot.hidden=false;
          slot.focus();
          return;
        }
        if(op==='restore'){
          const body=reviewed.get(id);
          if(!body)return;
          const message=body.active?'Restore this build on the live site now?':'Restore the inactive theme without activating it?';
          if(!confirm(t(message)+'\n'+id+' · '+body.restore_revision.slice(0,12)))return;
          reviewed.delete(id);
          await call(route+'rollback',body);
        }else if(op==='activate'&&id!==active){
          if(!active||(!item.wpr_builtin&&!digest(item.wpr_revision))){
            say('Theme changed. Reload and review again.',true);return;
          }
          const body={theme:id,theme_expected_active:active};
          if(!item.wpr_builtin)body.theme_revision=item.wpr_revision;
          await call('settings',body);
        }else{return;}
        changed=true;
        await themes();
        say(op==='restore'?'Previous build restored.':'Appearance updated.');
      }catch(err){
        if(changed){
          panel.onclick=null;
          say('Change saved. Reload to see the latest version.',true);
        }else if(err.status===409){
          reviewed.clear();
          say('Theme changed. Reload and review again.',true);
        }else{
          say('Could not verify the operation. Reload and check the installed build.',true);
        }
      }finally{
        busy=false;
        panel.setAttribute('aria-busy','false');
      }
    });
  }
  async function designImports(){
    const {data,count,pages}=await call(url('site-design-imports',{per_page:20,page:params.get('paged')||1}));
    const tool=link(admin+'site-editor.php','Back to site editor');
    panel.innerHTML=intro('Imported designs ('+count+')',tool)+
      '<p>Imported templates and styles stay private until reviewed. Applying one replaces only the named target on the active theme.</p>'+
      table(['Source','Theme','Destination','Review'],data.map(item=>row([
        e(item.title || item.slug || item.type)+'<br><small>'+e(item.type)+'</small>',
        e(item.source_theme || 'Unknown'),
        e(item.target_theme)+' / '+e(item.target || '—'),
        item.compatible ? button('inspect:'+item.id,'Review') : e(item.reason)
      ])))+nav(pages)+'<section id="candidate" tabindex="-1" hidden></section>';
    let selected;
    handle(async(op,id)=>{
      const area=panel.querySelector('#candidate');
      if(op==='inspect'){
        selected=await get('site-design-imports/'+id);
        if(!selected.compatible) throw new Error(selected.reason);
        area.innerHTML=`<h2>${e(selected.target_theme)} / ${e(selected.target)}</h2>
          <p>${selected.has_override?'This replaces an existing customization.':'No prior override.'} Review the normalized design:</p>
          <pre>${e(selected.preview)}</pre>
          <div class="actions">${button('apply:'+selected.id,'Apply to this theme') + button('cancel','Cancel')}</div>`;
        area.hidden=false;area.focus();
      }else if(op==='apply' && selected && selected.id===Number(id)){
        if(!confirm('Apply this design to '+selected.target_theme+' / '+selected.target+' now?'))return;
        const {target_theme,target,version,source_digest}=selected;
        await call('site-design-imports/'+id,{target_theme,target,version,source_digest});
        await designImports();show('Design applied. The imported record is still private.');
      }else{
        selected=undefined;area.hidden=true;
      }
    });
  }
  async function designTransfer(){
    const route='site-design-imports/transfer';
    const lang=document.documentElement.lang;
    const note=message=>show(message,false,lang);
    const tip=t('Only published overrides move. Check the file for private text or links. Install the same trusted theme build separately.');
    panel.innerHTML=intro(t('Transfer design'),link(admin+'site-editor.php',t('Back to site editor')))+
      `<section class="card"><p>${e(tip)}</p>
        ${button('download',t('Download live overrides'))}
        <p data-file-info role="status"></p></section>
        <section class="card">
        <label>${e(t('Choose a design file (JSON, up to 3 MiB)'))}<input type="file" accept=".json,application/json" data-design-source></label>
        <p>${e(t('Review before publishing. Entries not in the file and private copies stay untouched.'))}</p>
        ${button('review',t('Review changes'))}
        <div data-review aria-live="polite"></div>
        <button type="button" data-action="apply" disabled>${e(t('Publish reviewed changes'))}</button></section>
        <section class="card">
        <h2>${e(t('WordPress block theme'))}</h2>
        <p>${e(t('This ZIP is a starting point, not a backup. It includes published layouts and global styles but not theme CSS, scripts, media or widgets. Review the text and wpr-export.json before sharing.'))}</p>
        ${button('block-zip',t('Download block theme ZIP'))}
        <p data-zip-info role="status"></p></section>`;
    const input=panel.querySelector('[data-design-source]');
    const report=panel.querySelector('[data-review]');
    const publish=panel.querySelector('[data-action="apply"]');
    const summary=panel.querySelector('[data-file-info]');
    let reviewed,busy=false;
    function clear(){
      reviewed=null;report.innerHTML='';publish.disabled=true;
    }
    function download(blob,name){
      const href=URL.createObjectURL(blob);
      const anchor=document.createElement('a');
      anchor.href=href;anchor.download=name;
      try{anchor.click();}finally{setTimeout(()=>URL.revokeObjectURL(href),30000);}
    }
    async function blockTheme(){
      const status=panel.querySelector('[data-zip-info]');
      status.textContent='';
      try{
        const response=await fetch(root+'/wp-json/wp-block-editor/v1/export',{
          method:'GET',headers:{'X-WP-Nonce':nonce},credentials:'same-origin',redirect:'error',cache:'no-store'
        });
        const size=Number(response.headers.get('content-length'));
        if(!response.ok||response.headers.get('content-type')!=='application/zip'||
          !Number.isSafeInteger(size)||size<22||size>4*1024*1024)throw new Error();
        const blob=await response.blob();
        if(blob.size!==size||await blob.slice(0,4).text()!=='PK\x03\x04')throw new Error();
        const filename=/^attachment; filename=(wpr-[a-z][a-z0-9-]{0,47}\.zip)$/
          .exec(response.headers.get('content-disposition')||'')?.[1]||'wpr-block-theme.zip';
        download(blob,filename);
        status.textContent=t('Download started. Review the ZIP before use.');
      }catch{
        show(t('The theme ZIP could not be downloaded. Check the active theme and published layouts.'),true,lang);
      }
    }
    input.onchange=clear;
    panel.onclick=ev=>act(async()=>{
      const action=ev.target.closest('button[data-action]')?.dataset.action;
      if(!action||busy)return;
      const file=input.files[0];
      busy=true;
      try{
        if(action==='block-zip'){await blockTheme();return;}
        if(action==='download'){
          const info=await get(route);
          if(!info.count){summary.textContent=t('No published overrides to export.');return;}
          download(new Blob([info.file],{type:'application/json'}),info.theme+'.wpr-design.json');
          summary.textContent=info.theme+' · '+info.revision+' · SHA-256 '+info.file_sha256;
          return;
        }
        if(action==='review'){
          clear();
          if(!file||!file.size||file.size>3*1024*1024)throw new Error(t('Choose a design file (JSON, up to 3 MiB)'));
          const source=new TextDecoder('utf-8',{fatal:true,ignoreBOM:true}).decode(await file.arrayBuffer());
          if(input.files[0]!==file)return;
          const {data}=await call(route,{source});
          if(input.files[0]!==file)return;
          report.innerHTML=`<h2>${e(data.theme)} · ${e(data.revision)}</h2><p>SHA-256 ${e(data.file_sha256)}</p>`+
            data.entries.map(entry=>`<details><summary>${e(t(entry.action))} · ${e(entry.key)} · v${e(entry.version)}</summary>
              <h3>${e(t('Current source'))}</h3><pre>${e(entry.previous??'')}</pre>
              <h3>${e(t('Incoming source'))}</h3><pre>${e(entry.source)}</pre>
              <h3>${e(t('Validated output'))}</h3><pre>${e(entry.normalized)}</pre></details>`).join('');
          if(data.changes){
            reviewed={file,source,apply:data.plan_sha256};publish.disabled=false;
            note(t('Changes to review:')+' '+data.changes);
          }else note(t('Already up to date.'));
          return;
        }
        if(action==='apply'&&reviewed&&reviewed.file===file&&confirm(t('Publish all reviewed changes now?'))){
          const {source,apply}=reviewed;
          clear();
          await call(route,{source,apply});
          note(t('Design published. Review the public site.'));
        }
      }finally{busy=false;}
    });
  }
  let stopDesign;
  async function siteEditor(){
    stopDesign?.();
    if(params.get('layout')==='transfer')return designTransfer();
    if(params.get('layout')==='imports')return designImports();
    const [templates,parts]=await Promise.all([get('templates?per_page=100'),get('template-parts?per_page=100')]);
    const all=templates.concat(parts);
    const selected=all.find(item=>item.slug===params.get('layout')) || all[0];
    const theme=selected.theme;
    const styles=params.get('layout')==='styles';
    const part=selected.type==='wp_template_part';
    const item=styles ? await get('global-styles/themes/'+encodeURIComponent(theme)) : selected;
    const endpoint=(styles?'global-styles/':part?'template-parts/':'templates/')+item.id;
    const history=await get(endpoint+'/revisions?per_page=12');
    let copy=styles?null:(await get(endpoint+'/autosaves'))[0];
    let editingCopy=false;
    const group=(label,items)=>`<h2>${label}</h2>${items.map(t=>link(url(admin+'site-editor.php',{layout:t.slug}),t.title.raw+(t.source==='custom'?' ·':''),
      !styles && t.id===selected.id?'current':'')).join('')}`;
    const navigation=`<nav class="design-menu card" aria-label="Edit layout">
      ${link(url(admin+'site-editor.php',{layout:'styles'}),'Global styles',styles?'current':'')}
      ${group('Templates',templates)}${group('Template parts',parts)}
      <h2>Migration</h2>${link(url(admin+'site-editor.php',{layout:'imports'}),'Imported designs')}
      ${link(url(admin+'site-editor.php',{layout:'transfer'}),'Transfer design')}</nav>`;
    const color=(id,label,value)=>input(id,label,value||'','text','pattern="#[a-fA-F0-9]{6}" placeholder="#123456"');
    const size=(id,label,value,min,max)=>input(id,label,(value||'').replace(/px$/,''),'number','min="'+min+'" max="'+max+'" placeholder="Theme default"');
    const fields=styles ? `<p>Leave a field blank to use the theme default.</p><div class="design-fields">
      ${color('background','Background',item.styles.color?.background)}
      ${color('text','Text',item.styles.color?.text)}
      ${color('link','Link',item.styles.elements?.link?.color?.text)}
      ${size('font','Body type (px)',item.styles.typography?.fontSize,12,32)}
      ${size('content','Content width (px)',item.settings.layout?.contentSize,320,1800)}
      ${size('wide','Wide width (px)',item.settings.layout?.wideSize,480,2400)}</div>` :
      `<p>${part?'Parts cannot contain {{content}}.':'Use exactly one {{content}} slot.'} Choose structural HTML with slots, or supported WordPress blocks. Check the normalized layout before saving.</p>
      <div class="actions">${['siteLink','siteLogo','siteLogoImage','siteTitle','siteDescription','navigation','searchForm','loginOut','pageTitle','year',...(part?[]:['header','content','sidebar','footer'])].map(k=>button('slot:'+k,'+ '+k)).join('')}</div>
      ${textarea('content','Template source',item.content.raw,13)}
      <section class="card" aria-label="Private working copy">
        <p data-design-copy role="status"></p>
        <div class="actions">${button('copy-save','Save private copy')}&nbsp;${button('copy-load','Load private copy')}${button('copy-discard','Discard private copy','danger')}</div>
        <small>Only you can load this copy. Saving a copy does not change the public site. Save changes publishes the layout.</small>
      </section>
      <details id="compiled"><summary>Normalized layout</summary><pre>${e(item.content.rendered)}</pre></details>`;
    const versions=history.length?'<h2>Revisions</h2>'+table(['Version','Saved','Source',''],history.map(v=>row([
      e(v.id),e(shortDate(v.date||v.modified)),pill(v.source),button('revision:'+v.id,'Restore')
    ]))):'';
    panel.innerHTML=intro('Site editor · '+theme,link(root+'/','View site ↗'))+
      `<div class="design-grid">${navigation}<div><form id="design" class="card">
      <div class="topline"><h2>${styles?'Global styles':e(item.title.raw)}</h2>${pill(item.source)}</div>
      ${fields}<div class="actions"><button>Save changes</button>
      ${styles?'':button('preview','Check layout')}
      ${item.source==='custom'?button('reset','Reset to theme','danger'):''}</div>
      <small>Changes apply to this site's active theme immediately. The installed package is not modified.</small>
      </form>${versions}</div></div>`;
    const form=panel.querySelector('#design');
    let dirty=false;
    const ask=event=>{if(dirty){event.preventDefault();event.returnValue=true;}};
    form.addEventListener('input',()=>{dirty=true;});
    window.addEventListener('beforeunload',ask);
    stopDesign=()=>window.removeEventListener('beforeunload',ask);
    const refresh=async message=>{dirty=false;await siteEditor();show(message);};
    const version=item.version;
    const area=styles?null:form.elements.namedItem('content');
    const themeRevision=item.wpr_theme_revision;
    function status(){
      if(styles)return;
      form.querySelector('[data-design-copy]').textContent=!copy?'No private copy.':
        'Private copy · '+shortDate(copy.modified)+' UTC. '+
        (copy.wpr_stale?'The active layout changed. Load, review and save a new private copy before publishing.':
        editingCopy?'Loaded for review.':'Not loaded. Your public layout is shown.');
      form.querySelector('[data-action="copy-load"]').disabled=!copy;
      form.querySelector('[data-action="copy-discard"]').disabled=!copy;
      form.querySelector('[data-action="copy-save"]').disabled=!!copy&&!editingCopy;
    }
    status();
    async function working(op){
      if(!area)return;
      if(op==='copy-load'){
        if(!copy || (dirty&&!confirm('Replace the unsaved source in this tab with your private copy?')))return;
        area.value=copy.content.raw;
        editingCopy=true;dirty=false;
        area.focus();status();show('Loaded private source. Review the layout before publishing.');
        return;
      }
      form.dataset.busy='true';
      try{
        if(op==='copy-discard'){
          if(!copy||!confirm('Discard only this private copy? The source in this tab will not be replaced.'))return;
          await call(endpoint+'/autosaves/'+copy.id+'?force=true',undefined,'DELETE');
          copy=null;editingCopy=false;dirty=area.value!==item.content.raw;
          status();show('Private copy discarded. No public change.');
        }else if(op==='copy-save'){
          if(copy&&!editingCopy)throw new Error('Load or discard your existing private copy first.');
          if(copy?.wpr_stale&&!confirm('Confirm you reviewed the current template. Rebase your private copy on the current version?'))return;
          const content=area.value;
          const result=await call(endpoint+'/autosaves',{content,version,autosave_id:copy?.id||0,
            wpr_theme_revision:themeRevision,wpr_rebase:!!copy?.wpr_stale});
          copy=result.data;editingCopy=true;
          dirty=area.value!==content;status();
          show(dirty?'Saved the earlier source privately. Newer edits are still unsaved.':'Private copy saved. No public change.');
        }
      }finally{delete form.dataset.busy;}
    }
    submit('#design',async d=>{
      if(copy&&!editingCopy)throw new Error('Load or discard the private copy before publishing.');
      if(copy?.wpr_stale)throw new Error('Review and save a new private copy before publishing.');
      const px=s=>s?s+'px':null;
      const data=styles?{
        styles:{color:{background:d.background||null,text:d.text||null},elements:{link:{color:{text:d.link||null}}},typography:{fontSize:px(d.font)}},
        settings:{layout:{contentSize:px(d.content),wideSize:px(d.wide)}}
      }:{content:d.content,autosave_id:copy?.id||0,wpr_theme_revision:themeRevision};
      if(area)area.readOnly=true;
      try{await call(endpoint,{version,...data});}finally{if(area)area.readOnly=false;}
      await refresh('Design saved.');
    });
    handle(async(op,id)=>{
      if(form.dataset.busy) return;
      if(op==='copy-load'||op==='copy-save'||op==='copy-discard')return working(op);
      if(op==='slot'){
        area.setRangeText('{{'+id+'}}',area.selectionStart,area.selectionEnd,'end');
        area.focus();dirty=true;
      }else if(op==='preview'){
        const result=await call(endpoint+'/preview',{content:form.elements.namedItem('content').value});
        const details=panel.querySelector('#compiled');
        details.querySelector('pre').textContent=result.data.rendered;
        details.open=true;
        show('Layout checked. No changes saved.');
      }else if(op==='reset' && confirm('Reset only this design to the theme default?')){
        if(styles)await call(endpoint,{version,reset:true});
        else await call(endpoint+'?force=true&version='+version,undefined,'DELETE');
        await refresh('Theme default restored.');
      }else if(op==='revision' && confirm('Replace this design with the selected revision?')){
        await call(endpoint+'/revisions/'+id+'/restore',{version});
        await refresh('Design revision restored.');
      }
    });
  }
  async function plugins(){
    const entries=await get('plugins');
    panel.innerHTML=intro(t('Native plugins'))+
      '<p>'+e(t('Install a reviewed, local JSON manifest from the command line. No executable code is loaded.'))+'</p>'+
      table([t('Plugin'),t('Registers'),t('Status'),''],entries.map(item=>{
        const types=Object.keys(item.post_types).concat(Object.keys(item.taxonomies),
          Object.keys(item.blocks||{}).map(key=>'wp:'+key),Object.keys(item.shortcodes||{}).map(key=>'['+key+']'));
        const fields=Object.entries(item.fields).flatMap(([kind,map])=>Object.entries(map).map(([key,field])=>
          kind+'.'+key+' · '+field.type+' · '+t(field.public?'Public':'Edit context only')+(field.display?' · '+t('Displayed on posts'):'')));
        const on=item.status==='active';
        const receipt=/^[a-f0-9]{64}$/.test(item.wpr_revision||'')?' · '+item.wpr_revision.slice(0,12):'';
        return row([`<strong>${e(item.name)}</strong><br><small>${e(item.version+receipt)}</small>`,
          types.concat(fields).map(e).join('<br>'),pill(t(item.status)),
          button((on?'inactive:':'active:')+item.plugin,t(on?'Deactivate':'Activate'))]);
      }));
    handle(async(status,id)=>{
      const item=entries.find(entry=>entry.plugin===id);
      if(!item||!/^[a-f0-9]{64}$/.test(item.wpr_revision||''))return show(t('Reload and review the current plugin version.'),true,document.documentElement?.lang||'en');
      const warning=status==='active'?'Enable the registered routes and public fields for this site?':'Hide the routes and registered fields? Stored data will remain.';
      if(!confirm(item.name+' '+item.version+'\n'+t(warning)))return;
      try{await call('plugins/'+encodeURIComponent(id),{status,wpr_revision:item.wpr_revision});}
      catch(err){
        if(err.status===409)return show(t('The plugin or its activation changed. Reload, review and retry.'),true,document.documentElement?.lang||'en');
        throw err;
      }
      location.reload();
    });
  }
  function customFields(definition,item){
    const controls=Object.entries(definition.meta_fields||{}).map(([key,spec])=>{
      const value=item.meta?.[key]??'';
      const name='meta:'+key;
      const label=spec.label+' · '+(spec.public?t('public'):t('editor only'));
      if(spec.type==='boolean')return select(name,label,[['',t('Not set')],['true',t('Yes')],['false',t('No')]],value);
      if(spec.type==='string')return textarea(name,label,value,2);
      return input(name,label,value,'number',spec.type==='integer'?'step="1"':'step="any"');
    });
    return controls.length ? `<fieldset><legend>${e(t('Custom fields'))}</legend>${controls.join('')}</fieldset>` : '';
  }
  function collectFields(d,definition,item){
    const changes={};
    for(const [key,spec] of Object.entries(definition.meta_fields||{})){
      const name='meta:'+key;
      const raw=d[name];
      delete d[name];
      if(raw===undefined || raw===String(item.meta?.[key]??'')) continue;
      if(raw==='') changes[key]=null;
      else if(spec.type==='string') changes[key]=raw;
      else if(spec.type==='boolean') changes[key]=raw==='true';
      else {
        const value=Number(raw);
        if(!Number.isFinite(value) || spec.type==='integer' && !Number.isSafeInteger(value)){
          throw new Error('Check the number for '+spec.label+'.');
        }
        changes[key]=value;
      }
    }
    if(Object.keys(changes).length) d.meta=changes;
  }
  // The import and export screens use admin-only POST endpoints, not REST
  // application passwords. Never put file contents or passwords in a URL.
  async function tools() {
    const exporting = location.pathname.endsWith('/export.php');
    const error = 'Check the file, sign-in and password, then try again.';
    const interrupted = 'Connection interrupted. Check the site before retrying.';
    const tell = (message, fail = false) => show(t(message), fail, panel.lang);
    const explanation = key => `<p>${e(t(key))}</p>`;
    const confirmation = (warning, label) => `<label><input type="checkbox" required name="acknowledge"> ${e(t(warning))}</label>
      ${input('current_password', t('Current password'), '', 'password', 'required autocomplete="current-password" maxlength="1024"')}
      <button type="submit">${e(t(label))}</button>`;
    const transfer = async (route, body) => {
      let response;
      try {
        response = await fetch(admin + route, {
          method: 'POST', mode: 'same-origin', credentials: 'same-origin', redirect: 'error', cache: 'no-store',
          headers: { 'Content-Type': 'application/json', 'X-WP-Nonce': nonce }, body: JSON.stringify(body)
        });
      } catch { tell(interrupted, true); return; }
      if (!response.ok) {
        tell(response.status === 409 ? 'This preview is no longer current. Preview again.' : error, true);
        return;
      }
      return response;
    };
    const approval = (data, form) => {
      form.elements.current_password.value = '';
      if (!data.current_password || data.acknowledge !== 'on') {
        tell('Review the confirmation and enter your current password.', true);
        return;
      }
      return { acknowledge:true, current_password:data.current_password };
    };
    if (exporting) {
      panel.innerHTML = intro(t('Export WordPress content'), link(admin+'import.php', t('Import'))) +
        `<form id="wxr-download" method="post" class="card">
          ${explanation('This WXR file includes private content, comments and metadata. Store it privately. It is not a full backup and excludes media files.')}
          ${confirmation('I understand this download contains private information.', 'Download WXR')}</form>`;
      submit('#wxr-download', async (data, form) => {
        const auth = approval(data, form);
        if (!auth) return;
        const response = await transfer('export.php', { intent:'download', ...auth });
        if (!response) return;
        if (response.headers.get('content-type')?.split(';')[0] !== 'application/xml') {
          tell(error,true);
          return;
        }
        try {
          const anchor = document.createElement('a');
          const url = URL.createObjectURL(await response.blob());
          try {
            anchor.download = 'wordpress-export.xml';
            anchor.href = url;
            anchor.hidden = true;
            document.body.append(anchor);
            anchor.click();
          } finally {
            anchor.remove();
            setTimeout(() => URL.revokeObjectURL(url), 30000);
          }
          form.reset();
          tell('Download started.');
        } catch { tell(interrupted, true); }
      });
      return;
    }
    panel.innerHTML = intro(t('Import WordPress content'), link(admin+'export.php',t('Export'))) +
      `<form id="wxr-review" method="post" class="card">
        ${explanation('Choose a trusted UTF-8 WXR file (up to 1 MiB). Preview rolls back all changes.')}
        ${explanation('Back up this site first. Media files are not downloaded. Use the offline importer for larger files or local uploads.')}
        <label>${e(t('WordPress export (.xml)'))}<input type="file" name="file" accept=".xml,application/xml,text/xml" required></label>
        <button type="submit">${e(t('Preview import'))}</button>
      </form><div id="wxr-summary" tabindex="-1"></div>`;
    const summary = panel.querySelector('#wxr-summary');
    const review = panel.querySelector('#wxr-review');
    const fileInput = review.elements.file;
    const lock = value => {
      fileInput.disabled = value;
      review.querySelector('button').disabled = value;
    };
    fileInput.addEventListener('change', () => { summary.replaceChildren(); show(); });
    const details = ({counts, sha256}) => {
      const fields = [
        ['created','New records'],['publish_status','Published status'],['future_status','Scheduled status'],
        ['skipped_existing','Previously imported'],['authors_disabled','Disabled authors'],
        ['comments_created','Comments'],['terms_created','New terms'],['pending_attachments','Missing media'],
        ['protected_made_private','Protected items made private'],['unsupported_types_private','Unsupported types made private'],
        ['slug_changes','Slug changes'],['missing_parents','Missing parents']
      ];
      return `<dl>${fields.map(([key,label]) => `<dt>${e(t(label))}</dt><dd>${e(counts[key])}</dd>`).join('')}
        <dt>SHA-256</dt><dd><code class="digest">${e(sha256)}</code></dd></dl>`;
    };
    submit('#wxr-review', async ({file}) => {
      if (fileInput.disabled) return;
      lock(true);
      summary.replaceChildren();
      try {
        let xml;
        try {
          if (!file?.size || file.size > 1024 * 1024) throw new Error();
          xml = new TextDecoder('utf-8', { fatal:true, ignoreBOM:true }).decode(await file.arrayBuffer());
        } catch {
          tell('Select a UTF-8 WXR file of at most 1 MiB.', true);
          return;
        }
        const response = await transfer('import.php', { intent:'review', xml });
        if (!response) return;
        const result = await response.json();
        if (result.applied !== false || !result.receipt) { tell(error,true); return; }
        summary.innerHTML = `<form id="wxr-apply" method="post" class="card">
          <h2>${e(t('Review import'))}</h2>${details(result)}
          ${explanation('Check the results and approve within ten minutes. A different file needs a new preview.')}
          ${confirmation('I have reviewed the preview. Published content may go live immediately, and scheduled items may publish later.', 'Apply import')}
          </form>`;
        submit('#wxr-apply', async (data, form) => {
          const auth = approval(data, form);
          if (!auth || fileInput.disabled) return;
          lock(true);
          summary.replaceChildren();
          try {
            const commit = await transfer('import.php', {intent:'apply', receipt:result.receipt, xml, ...auth});
            if (!commit) return;
            const done = await commit.json();
            if (done.applied !== true || done.sha256 !== result.sha256) { tell(interrupted, true); return; }
            review.reset();
            summary.innerHTML = `<div class="card"><h2>${e(t('Import complete.'))}</h2>${details(done)}</div>`;
            summary.focus();
            tell('Import complete.');
          } catch { tell(interrupted, true); }
          finally { lock(false); }
        });
        summary.focus();
        tell('Preview ready. No records were saved.');
      } catch { tell(interrupted,true); }
      finally { lock(false); }
    });
  }
  const views={tools,widgets,network,site_editor:siteEditor,plugins,custom_posts:posts,custom_terms:taxonomy,dashboard,posts,pages:posts,blocks:posts,navigation:posts,editor,media,categories:taxonomy,tags:taxonomy,comments,users,profile,settings,themes};
  const view=views[page];
  if(!canWrite && ['posts','editor'].includes(page)||!canEdit&&['custom_posts','custom_terms','pages','blocks','navigation','categories','tags','comments'].includes(page)||!isAdmin&&['network','widgets','site_editor','plugins','themes','users','settings','tools'].includes(page)){
    panel.textContent='This page is not available to your account.';
  }else{
    view().catch(err=>{panel.textContent='';show(err.message,true);}).finally(()=>panel.setAttribute('aria-busy','false'));
  }
})();
