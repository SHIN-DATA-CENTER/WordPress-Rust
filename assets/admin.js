'use strict';
(() => {
  const { page, root, role, nonce } = document.body.dataset;
  const panel = document.querySelector('#panel');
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
    ${rows.length ? rows.join('') : `<tr><td colspan="${headings.length}">No items found.</td></tr>`}</tbody></table></div>`;
  const row = cells => `<tr>${cells.map(cell => `<td>${cell}</td>`).join('')}</tr>`;
  function show(message = '', fail = false) {
    notification.textContent = message;
    notification.className = fail ? 'error' : 'success';
  }
  async function call(route, body, method = body === undefined ? 'GET' : 'POST', headers = {}) {
    const request = { method, headers: { 'X-WP-Nonce': nonce, ...headers } };
    if (body instanceof File) {
      request.body = body;
    } else if (body !== undefined) {
      request.headers['Content-Type'] = 'application/json';
      request.body = JSON.stringify(body);
    }
    const response = await fetch(endpoints + route, request);
    const json = await response.json().catch(() => ({}));
    if (!response.ok) throw new Error(json.message || `Request failed (${response.status}).`);
    return { data: json, count: Number(response.headers.get('X-WP-Total')), pages: Number(response.headers.get('X-WP-TotalPages')) };
  }
  const get = async route => (await call(route)).data;
  const act = async fn => {
    show();
    try { await fn(); } catch (err) { show(err.message, true); }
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
    return `<nav class="pagination">${n > 1 ? link(to(n - 1), '← Previous') : ''}<span>${n} / ${pages}</span>${n < pages ? link(to(n + 1), 'Next →') : ''}</nav>`;
  }
  const editUrl = (type, id = '') => url(admin + (id ? 'post.php' : 'post-new.php'), { post_type: type, post: id });
  async function dashboard() {
    const [posts, pages, comments] = await Promise.all([
      call('posts?per_page=6&_fields=id,title,status,date,link'),
      call('pages?per_page=1&_fields=id'),
      call('comments?per_page=1&_fields=id')
    ]);
    const stats = [[posts.count,'Published posts'],[pages.count,'Pages'],[comments.count,'Comments']];
    panel.innerHTML = intro('Overview', canWrite ? link(editUrl('post'), '+ New post', 'button') : '') +
      `<div class="stats">${stats.map(([n,label]) => `<article><span>${label}</span><strong>${n}</strong></article>`).join('')}</div>
      <h2>Recently published</h2>` + table(['Title','Published',''], posts.data.map(post =>
        row([link(post.link, decode(post.title.rendered) || '(no title)'),e(shortDate(post.date)),link(post.link,'View ↗')])));
  }
  function decode(s) {
    return String(s).replace(/&(amp|lt|gt|quot|#39);/g, (_, name) => ({ amp:'&',lt:'<',gt:'>',quot:'"','#39':"'" })[name]);
  }
  async function posts() {
    const type = page === 'pages' ? 'page' : 'post';
    const status = params.get('post_status') || 'any';
    const search = params.get('s') || '';
    const { data, count, pages } = await call(url(page, { context: 'edit', per_page: 20, page: params.get('paged') || 1, status, search, _fields: 'id,title,status,modified,link' }));
    const statuses = [['any','All'],['publish','Published'],['draft','Draft'],['pending','Pending review'],['future','Scheduled'],['private','Private'],['trash','Trash']];
    panel.innerHTML = intro((type === 'page' ? 'Pages' : 'Posts') + ' (' + count + ')',link(editUrl(type),'+ Add new','button')) +
      `<form class="filter" method="get"><input type="hidden" name="post_type" value="${type}">
      ${select('post_status','Status',statuses,status)}${input('s','Search',search,'search')}<button class="outline">Filter</button></form>` +
      table(['Title','Status','Last change',''],data.map(p => row([
        p.status === 'trash' ? e(p.title.raw) : link(editUrl(type,p.id),p.title.raw || '(untitled)'),
        pill(p.status),e(shortDate(p.modified)),
        p.status === 'trash' ? button('restore:'+p.id,'Restore')+' '+button('purge:'+p.id,'Delete permanently','danger') :
          link(p.link,'View')+' '+button('trash:'+p.id,'Trash','danger')
      ]))) + nav(pages);
    handle(async (op,id) => {
      if (op === 'restore') await call(page + '/' + id,{ status:'draft' });
      if (op === 'purge' || op === 'trash') {
        if (!confirm(op === 'purge' ? 'Permanently delete this item?' : 'Move this item to the trash?')) return;
        await call(page + '/' + id + (op === 'purge' ? '?force=true':''),undefined,'DELETE');
      }
      await posts();
    });
  }
  let editorBundle, unmount;
  function loadEditor(){
    if (!editorBundle) editorBundle = new Promise((resolve,reject) => {
      const css=document.createElement('link');css.rel='stylesheet';css.href=admin+'editor.css';
      const script=document.createElement('script');script.src=admin+'editor.js';
      script.onload=()=>window.wprMount ? resolve(window.wprMount) : reject(new Error('Block editor failed to initialize.'));
      script.onerror=()=>reject(new Error('Block editor unavailable. The source editor is still usable.'));
      document.head.append(css,script);
    });
    return editorBundle;
  }
  function sourceMode(){
    unmount?.();unmount=undefined;
    const button=panel.querySelector('[data-action="visual"]');
    if (button) {
      button.textContent='Visual editor';button.setAttribute('aria-pressed','false');
      panel.querySelector('textarea[name="content"]').closest('label').hidden=false;
      panel.querySelector('.wpr-editor').hidden=true;
    }
  }
  async function visualMode(){
    if(unmount){sourceMode();return;}
    const button=panel.querySelector('[data-action="visual"]');
    const area=panel.querySelector('textarea[name="content"]');
    const container=panel.querySelector('.wpr-editor');
    button.disabled=true;
    try{
      const mount=await loadEditor();
      if(!button.isConnected) return;
      const report=err=>queueMicrotask(()=>{sourceMode();show('Visual editor stopped. Source remains available: '+err.message,true);});
      unmount=mount(container,area,report);
      area.closest('label').hidden=true;container.hidden=false;
      button.setAttribute('aria-pressed','true');button.textContent='Edit source';
    }finally{button.disabled=false;}
  }
  async function editor() {
    sourceMode();
    const type = params.get('post_type') === 'page' ? 'page' : 'post';
    const endpoint = type + 's';
    const id = Number(params.get('post')) || 0;
    const [p,categories,allTags,revisions,photos] = await Promise.all([
      id ? get(endpoint+'/'+id+'?context=edit') : {},
      type === 'post' ? get('categories?per_page=100') : [],
      type === 'post' ? get('tags?per_page=100') : [],
      id ? get(endpoint+'/'+id+'/revisions?per_page=20&_fields=id,date,title') : [],
      canPublish ? get('media?per_page=100&_fields=id,title') : []
    ]);
    const status = [['draft','Draft'],['pending','Pending review']];
    if (canPublish) status.push(['publish','Published'],['future','Scheduled'],['private','Private']);
    const checks = (key,label,list,chosen) => list.length ? `<fieldset><legend>${label}</legend>${list.map(t =>
      `<label class="check"><input type="checkbox" name="${key}" value="${t.id}" ${chosen.includes(t.id)?'checked':''}>${e(t.name)}</label>`).join('')}</fieldset>` : '';
    panel.innerHTML = `<form id="editor">${intro((id ? 'Edit ' : 'New ') + type, (id ? link(p.link,'Preview ↗') : '') + '<button>Save</button>')}
      <div class="editor-grid"><div class="card">
      ${input('title','Title',p.title?.raw,'text','maxlength="4096"')}
      <div class="actions">${button('visual','Visual editor')}<span>Gutenberg · WordPress 7.2</span></div>
      <div class="wpr-editor" hidden></div>
      ${textarea('content','Content · blocks, HTML or plain text',p.content?.raw,17)}
      ${textarea('excerpt','Excerpt',p.excerpt?.raw,3)}</div>
      <div class="card">${select('status','Visibility',status,p.status || 'draft')}
      ${input('slug','Permalink slug',p.slug)}
      ${input('date_gmt','Publish date (UTC)',p.date_gmt || '','datetime-local','step="1"')}
      ${select('comment_status','Comments',[['open','Open'],['closed','Closed']],p.comment_status || (type === 'page'?'closed':'open'))}
      ${type === 'page' ? input('parent','Parent page ID',p.parent || 0,'number','min="0"') + input('menu_order','Menu order',p.menu_order || 0,'number'):''}
      ${canPublish ? select('featured_media','Featured image',[[0,'None'],...photos.map(a=>[a.id,decode(a.title.rendered)])],p.featured_media || 0) : ''}
      ${checks('categories','Categories',categories,p.categories || [])}${checks('tags','Tags',allTags,p.tags || [])}
      ${id ? button('autosave','Save working copy') : ''}</div></div></form>
      ${revisions.length ? '<h2>Revisions</h2>'+table(['Title','Saved',''],revisions.map(v=>row([e(v.title.raw),e(shortDate(v.date)),button('restore:'+v.id,'Restore')]))) : ''}`;
    submit('#editor',async (d,form) => {
      if (id) d.version=p.version;
      for (const key of ['categories','tags']) {
        if (form.querySelector('input[name="'+key+'"]')) d[key]=new FormData(form).getAll(key).map(Number);
      }
      if (!d.date_gmt) delete d.date_gmt;
      else if (d.date_gmt.length === 16) d.date_gmt += ':00';
      const saved=(await call(endpoint+(id?'/'+id:''),d)).data;
      params.set('post',saved.id);
      history.replaceState({},'',editUrl(type,saved.id));
      await editor();
      show('Saved as '+saved.status+'.');
    });
    handle(async (op,rid) => {
      if(op==='visual') {await visualMode();return;}
      if(op==='restore'&&confirm('Restore this revision? Any unsaved edits will be discarded.')) {
        await call(endpoint+'/'+id+'/revisions/'+rid+'/restore',{});await editor();show('Revision restored.');
      } else if(op==='autosave'){
        await call(endpoint+'/'+id+'/autosaves',Object.fromEntries(new FormData(panel.querySelector('#editor'))));show('Working copy saved.');
      }
    });
  }
  async function media() {
    const { data, pages } = await call(url('media',{ context:'edit', page:params.get('paged') || 1, per_page:24 }));
    panel.innerHTML=intro('Media library')+
      `<form id="upload" class="card inline">${input('file','Select an image','','file','required accept="image/jpeg,image/png,image/gif,image/webp"')}${input('alt_text','Alternative text')}<button>Upload</button></form>
      <div class="photos">${data.map(m => `<article class="card"><img loading="lazy" src="${e(m.media_details.sizes.thumbnail?.source_url || m.source_url)}" alt="${e(m.alt_text)}"><h3>${e(m.title.raw)}</h3><p>${m.media_details.width} × ${m.media_details.height}</p>
      <div class="actions">${link(m.source_url,'View ↗')}${button('edit:'+m.id,'Alt text')}${button('delete:'+m.id,'Delete','danger')}</div></article>`).join('')}</div>`+nav(pages);
    submit('#upload',async d => {
      if(d.file.size>10*1024*1024) throw new Error('Maximum upload is 10 MiB.');
      const safe=d.file.name.replace(/[^a-zA-Z0-9_.-]+/g,'-');
      await call(url('media',{alt_text:d.alt_text,title:d.file.name}),d.file,'POST',{
        'Content-Type':d.file.type,'Content-Disposition':'attachment; filename="'+(safe.replace(/[^a-zA-Z0-9]/g,'')?safe:'image')+'"'
      });await media();show('Image uploaded.');
    });
    handle(async (op,id) => {
      if(op==='delete'&&confirm('Delete this image permanently?')) await call('media/'+id+'?force=true',undefined,'DELETE');
      if(op==='edit'){
        const value=prompt('Alternative text',data.find(m=>m.id===Number(id)).alt_text);
        if(value!==null) await call('media/'+id,{alt_text:value});
      }
      await media();
    });
  }
  async function taxonomy(){
    const { data, pages }=await call(url(page,{ per_page:30,page:params.get('paged') || 1 }));
    panel.innerHTML=intro(page==='tags'?'Tags':'Categories')+
      `<form class="card inline" id="new-term">${input('name','Name','','text','required')}${input('slug','Slug (optional)')}<button>Add term</button></form>`+
      table(['Name','Slug','Posts',''],data.map(t=>row([link(t.link,t.name),e(t.slug),t.count,button('edit:'+t.id,'Rename')+' '+button('delete:'+t.id,'Delete','danger')]))) + nav(pages);
    submit('#new-term',async d => {if(!d.slug) delete d.slug;await call(page,d);await taxonomy();});
    handle(async (op,id)=>{
      if(op==='delete'&&confirm('Delete this term? Posts will be retained.')) await call(page+'/'+id+'?force=true',undefined,'DELETE');
      if(op==='edit'){
        const name=prompt('Name',data.find(t=>t.id===Number(id)).name);
        if(name) await call(page+'/'+id,{name});
      }
      await taxonomy();
    });
  }
  async function comments(){
    const {data,pages}=await call(url('comments',{context:'edit',status:'all',page:params.get('paged')||1,per_page:20}));
    panel.innerHTML=intro('Comments')+table(['Author','Comment','Status','Moderation'],data.map(c=>row([
      e(c.author_name),e(c.content.raw),pill(c.status),button('approved:'+c.id,'Approve')+' '+button('hold:'+c.id,'Hold')+' '+button('spam:'+c.id,'Spam')+' '+button('trash:'+c.id,'Trash','danger')
    ])))+nav(pages);
    handle(async (status,id)=>{await call('comments/'+id,{status});await comments();});
  }
  const roles = ['subscriber','contributor','author','editor','administrator'].map(v=>[v,v]);
  async function users(){
    const {data,pages}=await call(url('users',{context:'edit',per_page:30,page:params.get('paged')||1}));
    panel.innerHTML = intro('Users')+
      table(['Name','Email','Role',''],data.map(u=>row([e(u.name),e(u.email),pill(u.roles[0]),button('role:'+u.id,'Change role')])))+
      nav(pages)+`<h2>Add user</h2><form id="new-user" class="card narrow">
      ${input('username','Username','','text','required') }${input('email','Email','','email','required')}
      ${input('password','Password','','password','required minlength="12" autocomplete="new-password"')}
      ${select('role','Role',roles,'subscriber')}<button>Add user</button></form>`;
    submit('#new-user',async d=>{await call('users',d);await users();show('Account created.');});
    handle(async (_,id)=>{
      const v=prompt('Role: '+roles.map(([key])=>key).join(', '),data.find(u=>u.id===Number(id)).roles[0]);
      if(v&&confirm('Change this user’s role and revoke their sessions?')){await call('users/'+id,{role:v});await users();}
    });
  }
  async function profile(){
    const [me,keys]=await Promise.all([get('users/me?context=edit'),get('users/me/application-passwords')]);
    panel.innerHTML = intro('My profile')+`<form id="profile" class="card narrow">${input('name','Display name',me.name,'text','required')}
      ${input('email','Email',me.email,'email','required') }${input('url','Website',me.url,'url')}
      ${textarea('description','Biography',me.description)} ${input('current_password','Current password (required for email or password changes)','','password','autocomplete="current-password"')}
      ${input('password','New password (optional)','','password','minlength="12" autocomplete="new-password"')}
      <button>Save changes</button></form>
      <h2>Application passwords</h2><p>Each password grants your current REST permissions. Use a different password per client.</p>
      <form class="inline card" id="new-key">${input('name','Application name','','text','required')}<button>Generate</button></form>
      <div id="one-time"></div>`+table(['Name','Created',''],keys.map(k=>row([e(k.name),e(shortDate(k.created)),button('revoke:'+k.uuid,'Revoke','danger')])));
    submit('#profile',async d=>{if(!d.password)delete d.password;await call('users/me',d);if(d.password)location.assign(root+'/wp-login.php');else show('Profile saved.');});
    submit('#new-key',async d=>{
      const key=(await call('users/me/application-passwords',d)).data;
      await profile();
      const area=panel.querySelector('#one-time');
      area.innerHTML='<p>Copy this password now. It is displayed only once.</p><input readonly aria-label="New application password">';
      area.querySelector('input').value=key.password;
      area.querySelector('input').select();
    });
    handle(async (_,uuid)=>{if(confirm('Revoke this application password?')){await call('users/me/application-passwords/'+uuid,undefined,'DELETE');await profile();}});
  }
  async function settings(){
    const s=await get('settings');
    panel.innerHTML=intro('Settings')+`<form id="settings" class="card narrow">
      ${input('title','Site title',s.title,'text','required')}${input('description','Tagline',s.description)}${input('email','Administration email',s.email,'email','required')}
      ${input('permalink_structure','Permalink format (blank for plain links)',s.permalink_structure)}
      ${input('posts_per_page','Posts per page',s.posts_per_page,'number','min="1" max="100" required')}
      ${select('show_on_front','Homepage',[['posts','Latest posts'],['page','A static page']],s.show_on_front)}
      ${input('page_on_front','Homepage ID (0 = none)',s.page_on_front,'number','min="0"')}
      ${input('page_for_posts','Posts page ID (0 = none)',s.page_for_posts,'number','min="0"')}
      ${select('default_comment_status','Comments on new posts',[['open','Open'],['closed','Closed']],s.default_comment_status)}
      ${select('comment_moderation','Comment moderation',[[true,'Require approval'],[false,'Publish immediately']],s.comment_moderation)}
      ${select('users_can_register','Subscriber registration',[[false,'Closed'],[true,'Open (no email verification)']],s.users_can_register)}
      ${select('blog_public','Search engines',[[true,'Allow indexing'],[false,'Discourage indexing']],s.blog_public)}
      <button>Save changes</button></form>`;
    submit('#settings',async d=>{await call('settings',d);show('Settings saved.');});
  }
  async function themes(){
    const items=await get('themes');
    panel.innerHTML=intro('Appearance',link(root+'/','Visit site ↗'))+`<div class="theme-grid">${items.map(t=>`<article class="card"><div class="theme-preview ${e(t.stylesheet)}">Aa</div><h2>${e(t.name.raw)}</h2><p>${e(t.description.raw)}</p><small>${e(t.author.raw)} · ${e(t.version)}</small>
       ${t.status==='active'?pill('Active'):button('activate:'+t.stylesheet,'Activate')}</article>`).join('')}</div>`;
    handle(async (_,id)=>{await call('settings',{theme:id});await themes();show('Appearance updated.');});
  }
  const views={dashboard,posts,pages:posts,editor,media,categories:taxonomy,tags:taxonomy,comments,users,profile,settings,themes};
  const view=views[page];
  if(!canWrite && ['posts','editor'].includes(page)||!canEdit&&['pages','categories','tags','comments'].includes(page)||!isAdmin&&['themes','users','settings'].includes(page)){
    panel.textContent='This page is not available to your account.';
  }else{
    view().catch(err=>{panel.textContent='';show(err.message,true);}).finally(()=>panel.setAttribute('aria-busy','false'));
  }
})();
