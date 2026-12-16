/* Optional focused editing. No content goes to the network or a live DOM here. */
(() => {
  'use strict';
  const listError=message=>Object.assign(new Error(message),{editorMessage:true});
  const fail = () => { throw listError('Ambiguous block boundaries. Use the source editor instead.'); };
  const stale = () => { throw listError('The source changed. Open the block list again.'); };
  // Reorder complete, recognized content siblings only. Do not transplant a
  // child out of its parent, cross raw markup, or reserialize either subtree.
  const content = new Set(('paragraph heading quote pullquote list code preformatted verse separator spacer details table '+
    'group columns buttons image gallery cover media-text audio video file embed').split(' ').map(name=>'core/'+name));
  const parentTypes = new Set(['core/group','core/column','core/quote','core/details','core/cover','core/media-text']);
  const fixed = new Map([['core/columns','core/column'],['core/buttons','core/button'],
    ['core/list','core/list-item'],['core/gallery','core/image']]);
  const allowed = entry => {
    const parent = entry.parent;
    const type = fixed.get(parent?.name);
    if (type ? entry.name !== type : !content.has(entry.name) || (parent && !parentTypes.has(parent.name))) return false;
    const lock = entry.attrs.lock;
    if (lock !== undefined && (!lock || Array.isArray(lock) || typeof lock !== 'object' ||
        (Object.hasOwn(lock,'move') && lock.move !== false))) return false;
    for(let p=parent;p;p=p.parent){
      const mode=p.attrs.templateLock;
      if (mode !== undefined && mode !== false && mode !== 'insert') return false;
      // Contextual containers may attach meaning to a particular child position.
      if(!parentTypes.has(p.name) && !fixed.has(p.name)) return false;
    }
    return true;
  };
  // The block parser has already validated this object. Track only direct
  // property offsets so changes to metadata.name never stringify neighboring
  // JSON (including third-party values with more precision than JS numbers).
  const members = raw => {
    if (!raw.startsWith('{') || !raw.endsWith('}')) fail();
    const entries = new Map();
    let start=1, colon=-1, depth=0, quoted=false;
    for (let i=1;i<raw.length;i++){
      const ch=raw[i];
      if (quoted) {
        if (ch==='\\') i++;
        else if (ch==='"') quoted=false;
      } else if (ch==='"') quoted=true;
      else if (ch==='[' || ch==='{') depth++;
      else if (depth && (ch===']' || ch==='}')) depth--;
      else if (!depth && ch===':') colon=i;
      else if (!depth && (ch===',' || ch==='}')){
        if (colon===-1) {
          if (start!==1 || raw.slice(start,i).trim()) fail();
          break;
        }
        const key=JSON.parse(raw.slice(start,colon));
        if (entries.has(key)) fail();
        const value=raw.slice(colon+1,i).trim();
        entries.set(key,{start,end:i,value,offset:raw.indexOf(value,colon+1)});
        start=i+1;colon=-1;
      }
    }
    if (quoted || depth) fail();
    return entries;
  };
  function replaceKey(raw,fields,key,value) {
    const p=fields.get(key);
    if (p && value!==null) return raw.slice(0,p.offset)+value+raw.slice(p.offset+p.value.length);
    if (p) return p.start===1 && fields.size>1 ? '{'+raw.slice(p.end+1)
      : raw.slice(0,p.start===1?1:p.start-1)+raw.slice(p.end);
    if (value===null) return raw;
    return raw.slice(0,-1)+(fields.size?',':'')+JSON.stringify(key)+':'+value+'}';
  }
  const encodedLabel = value => JSON.stringify(value)
    .replaceAll('\\\\','\\u005c').replaceAll('--','\\u002d\\u002d')
    .replaceAll('<','\\u003c').replaceAll('>','\\u003e').replaceAll('&','\\u0026')
    .replaceAll('\\"','\\u0022');
  function labelOf(item) {
    const label=item.attrs.metadata?.name;
    return typeof label==='string' ? label : '';
  }
  function renamable(item) {
    const blocks=window.wp.blocks;
    if (!item.name.startsWith('core/') || !blocks?.getBlockType?.(item.name) ||
        !blocks.getBlockSupport?.(item.name,'renaming',true)) return false;
    // Override binds and content-only templates use names as identities.
    // Source mode retains the ability to review and change the whole document.
    for(let p=item;p;p=p.parent){
      if (!p.name.startsWith('core/') || !blocks.getBlockType(p.name) ||
          p.attrs.templateLock==='contentOnly' || p.attrs.metadata?.bindings !== undefined) return false;
    }
    const metadata=item.attrs.metadata;
    if (metadata!==undefined && (!metadata || Array.isArray(metadata) || typeof metadata!=='object' ||
        (Object.hasOwn(metadata,'name') && typeof metadata.name!=='string'))) return false;
    if (item.raw.length>65536 || labelOf(item).length>128) return false;
    try {
      const fields=members(item.raw || '{}');
      if(fields.has('metadata')) members(fields.get('metadata').value);
      return true;
    } catch { return false; }
  }
  function relabel(source,item,value){
    if (!renamable(item)) throw listError('This block cannot be renamed here. Review its source and bindings.');
    if (typeof value!=='string' || /[\u0000-\u001f\u007f-\u009f]/u.test(value) ||
        value.length>128 || /[\ud800-\udfff]/u.test(value)) {
      throw listError('Choose a short name of up to 128 characters on one line.');
    }
    const label=value.trim();
    if (label===labelOf(item)) return source;
    const raw=item.raw||'{}';
    const fields=members(raw);
    const existing=fields.get('metadata')?.value||'{}';
    const edited=replaceKey(existing,members(existing),'name',label?encodedLabel(label):null);
    const next=replaceKey(raw,fields,'metadata',members(edited).size?edited:null);
    let from=item.at,to=from+item.raw.length;
    const empty=!members(next).size;
    if(empty && source[to]===' ')to++;
    return source.slice(0,from)+(empty?'':next+(item.raw?'':' '))+source.slice(to);
  }
  // Changing the block count has stricter rules than a move. Never clone
  // per-document identities, duplicate named fields, remove the last child
  // of a constrained container, or silently bypass an ancestor lock.
  const resizable = entry => {
    const parent=entry.parent;
    const child=fixed.get(parent?.name);
    if (child ? entry.name!==child : !content.has(entry.name)||(parent&&!parentTypes.has(parent.name)))return false;
    if ((!entry.name.startsWith('core/')) || !window.wp.blocks?.getBlockType?.(entry.name))return false;
    if (entry.raw.length>65536 || entry.attrs.anchor!==undefined || entry.attrs.ref!==undefined ||
        ['id','identifier','uniqueId','clientId','blockId'].some(key=>Object.hasOwn(entry.attrs,key)) ||
        entry.attrs.metadata!==undefined || entry.attrs.templateLock!==undefined && entry.attrs.templateLock!==false)return false;
    const locks=entry.attrs.lock;
    if(locks!==undefined && (!locks||typeof locks!=='object'||Array.isArray(locks)||
        Object.keys(locks).some(k=>!['remove','move'].includes(k)||locks[k]!==false)))return false;
    try{
      const keys=members(entry.raw||'{}');
      if(keys.has('lock'))members(keys.get('lock').value);
    }catch{return false;}
    return true;
  };
  const safeContainer = parent => {
    for(let p=parent;p;p=p.parent){
      if(!parentTypes.has(p.name)&&!fixed.has(p.name))return false;
      if(!resizable(p))return false;
    }
    return true;
  };
  // Treat saved text as text, never as a fragment to load into the DOM.
  // Decode a single layer and decline ambiguous references rather than
  // turning an unknown entity into literal characters on the next edit.
  const validLine=value=>typeof value==='string'&&value.length<=2048&&!!value.trim()&&
    !/[\u0000-\u001f\u007f-\u009f\u2028\u2029\ud800-\udfff]/u.test(value);
  const encodeLine=text=>{
    if(!validLine(text))throw listError('Enter one line of plain text, up to 2048 characters.');
    return text.replaceAll('&','&amp;').replaceAll('<','&lt;').replaceAll('>','&gt;');
  };
  const entities=new Map([['amp','&'],['lt','<'],['gt','>'],['quot','"'],['apos',"'"],['nbsp','\u00a0']]);
  const decodeLine=html=>{
    if(/[<>]/.test(html))return null;
    let ambiguous=false;
    const value=html.replace(/&(?:(amp|lt|gt|quot|apos|nbsp|#[0-9]{1,7}|#[xX][a-fA-F0-9]{1,6});|(?=[#a-zA-Z]))/g,(_,key)=>{
      if(!key){ambiguous=true;return '';}
      if(entities.has(key))return entities.get(key);
      const point=Number(key.slice(1).replace(/^[xX]/,'0x'));
      if(point>0x10ffff||point>=0xd800&&point<=0xdfff||point===0){ambiguous=true;return '';}
      return String.fromCodePoint(point);
    });
    return !ambiguous&&validLine(value)?value:null;
  };
  const lineShapes=new Map([
    ['core/paragraph',['<p>','</p>']],
    ['core/list-item',['<li>','</li>']],
    ['core/code',['<pre class="wp-block-code"><code>','</code></pre>']],
    ['core/verse',['<pre class="wp-block-verse">','</pre>']],
    ['core/preformatted',['<pre class="wp-block-preformatted">','</pre>']]
  ]);
  // Only the designated text node is editable. Match pinned block wrappers
  // literally, not an arbitrary tag. Capture immutable prefix, then one line.
  const slotShapes=new Map([
    ['core/button',/^(<div class="wp-block-button"><a class="wp-block-button__link wp-element-button"(?: href="\/(?:[A-Za-z0-9][A-Za-z0-9._/-]{0,1023})?")?>)([^<>]+)<\/a><\/div>$/u],
    ['core/details',/^(<details class="wp-block-details"><summary>)([^<>]+)<\/summary>\s*<!-- wp:paragraph -->\s*<p>[^<>]*<\/p>\s*<!-- \/wp:paragraph -->\s*<\/details>$/u],
    ['core/quote',/^(<blockquote class="wp-block-quote">\s*<!-- wp:paragraph -->\s*<p>[^<>]*<\/p>\s*<!-- \/wp:paragraph -->\s*<cite>)([^<>]+)<\/cite><\/blockquote>$/u],
    ['core/pullquote',/^(<figure class="wp-block-pullquote"><blockquote><p>[^<>]*<\/p><cite>)([^<>]+)<\/cite><\/blockquote><\/figure>$/u]
  ]);
  function outline(source) {
    if (source.length > 4 * 1024 * 1024) fail();
    const entries = [], stack = [];
    let position = 0;
    while (position < source.length) {
      const start = source.indexOf('<!--',position);
      if (start === -1) break;
      const stop = source.indexOf('-->',start+4);
      if (stop === -1) fail();
      const body = source.slice(start+4,stop);
      position = stop+3;
      if (body.includes('<!--')) fail();
      if (!/^\s*\/?wp:/i.test(body)) continue;
      const match = /^[ \t\f\r\n]+(\/?)wp:([a-z][a-z0-9_-]*(?:\/[a-z][a-z0-9_-]*)?)[ \t\f\r\n]+/.exec(body);
      if (!match || match[2].length > 256) fail();
      const name = match[2].includes('/') ? match[2] : 'core/'+match[2];
      const single = body.endsWith('/');
      const attrs = body.slice(match[0].length, single ? -1 : undefined).trim();
      if (match[1]) {
        const item = stack.pop();
        if (!item || item.name !== name || single || attrs) fail();
        item.end = position;
      } else {
        if (attrs) {
          try { if (!attrs.startsWith('{') || !JSON.parse(attrs)) fail(); }
          catch { fail(); }
        }
        if (entries.length >= 4096 || stack.length >= 64) fail();
        const at=start+4+(attrs ? body.indexOf(attrs,match[0].length) : match[0].length);
        const item = {name, start, depth:stack.length, end:position, parent:stack.at(-1), raw:attrs, at};
        entries.push(item);
        if (!single) stack.push(item);
      }
    }
    if (stack.length) fail();
    // Deliberately narrower than recovery parsing. Every offset must have a
    // matching name and depth in the pinned parser before enabling a splice.
    let count = 0;
    const compare = (nodes,depth) => {
      for (const node of nodes) {
        if (!node.blockName) continue;
        const entry = entries[count++];
        if (!entry || entry.name !== node.blockName || depth !== entry.depth || !node.attrs) fail();
        entry.attrs=node.attrs;
        compare(node.innerBlocks,depth+1);
      }
    };
    compare(window.wp.blockSerializationDefaultParser.parse(source),0);
    if (count !== entries.length) fail();
    return entries;
  }

  // Check names and structural prerequisites only. No draft content or
  // attribute values are sent to a renderer to produce these hints.
  const contextFor=new Map([
    ['accordion',['accordion-item','accordion-heading','accordion-panel']],
    ['tabs',['tab-list','tab-panels','tab-panel']],
    ['navigation',['navigation-overlay-close']],
    ['comment-template',['comment-author-name','comment-date','comment-content','comment-reply-link']],
    ['comments-pagination',['comments-pagination-previous','comments-pagination-numbers','comments-pagination-next']],
    ['terms-query',['term-template','term-name','term-description','term-count']],
    ['query',['post-template','query-no-results','query-pagination','query-pagination-previous','query-pagination-next','query-pagination-numbers','query-total']]
  ].flatMap(([parent,names])=>names.map(name=>['core/'+name,'core/'+parent])));
  const unavailableHere=new Set(['core/legacy-widget','core/widget-group','core/missing',
    'core/template-part','core/page-list-item','core/comment-edit-link']);
  function review(entries,catalog,extensions){
    const byName=new Map();
    if(Array.isArray(catalog))for(const item of catalog){
      if(typeof item?.name==='string'&&item.name.startsWith('core/')&&typeof item.is_dynamic==='boolean'){
        byName.set(item.name,item.is_dynamic);
      }
    }
    const ready=byName.size===115&&catalog.length===115;
    const registered=new Set(extensions.map(item=>item.name));
    return entries.map(({name,parent})=>{
      if(!name.startsWith('core/'))return registered.has(name)?'extension':'unknown';
      if(!ready)return 'unavailable';
      if(!byName.has(name))return 'unknown';
      if(unavailableHere.has(name))return 'unsupported';
      if(name==='core/rss')return 'feed';
      const needed=contextFor.get(name);
      if(needed){
        for(let owner=parent;owner;owner=owner.parent){
          if(owner.name===needed)return 'context';
        }
        return 'orphan';
      }
      return byName.get(name)?'native':'saved';
    });
  }

  window.wprOutline = area => {
    const snapshot = area.value;
    const entries = outline(snapshot);
    if (!entries.length) throw listError('No delimited blocks. Classic text remains in the source editor.');
    function region(index) {
      if (area.value !== snapshot) stale();
      const item = entries[index];
      if (!Number.isInteger(index) || !item) fail();
      return item;
    }
    function swap(index,step){
      const from=region(index);
      if((step!==-1 && step!==1) || !allowed(from)) return null;
      const siblings=entries.filter(e=>e.parent===from.parent);
      const to=siblings[siblings.indexOf(from)+step];
      if(!to || !allowed(to)) return null;
      const [a,b]=step===1 ? [from,to] : [to,from];
      const gap=snapshot.slice(a.end,b.start);
      if(!/^[ \n\r\f\t]*$/.test(gap)) return null;
      return {a,b,gap};
    }
    let bytes;
    function splicePlan(index,insert){
      const from=region(index);
      if(!safeContainer(from.parent))return null;
      let end=index+1;
      while(end<entries.length&&entries[end].start<from.end)end++;
      const group=entries.slice(index,end);
      const raw=snapshot.slice(from.start,from.end);
      if(/[\s<](?:id|name|for|headers|aria-labelledby|aria-describedby|aria-controls|aria-owns)\s*=/i.test(raw)||
          /(?:["']#|\bdata-footnote|\bwp:more\b|<!--\s*nextpage\b)/i.test(raw)||
          group.some(item=>!resizable(item)))return null;
      if(insert){
        if(entries.length+group.length>4096 ||
          group.some(item=>!window.wp.blocks.getBlockSupport?.(item.name,'multiple',true)))return null;
        const encoder=new TextEncoder();
        bytes??=encoder.encode(snapshot).length;
        if(bytes+encoder.encode(raw).length>4*1024*1024)return null;
        return {from,end,raw,selection:end};
      }
      const siblings=entries.filter(item=>item.parent===from.parent);
      const at=siblings.indexOf(from);
      if(siblings.length<2)return null;
      return {from,end,raw,selection:at+1<siblings.length?index:entries.indexOf(siblings[at-1])};
    }
    function resize(index,insert){
      const plan=splicePlan(index,insert);
      if(!plan)throw listError('This block count is protected. Check locks, identities, size and structure.');
      const {from,end,raw,selection}=plan;
      const next=snapshot.slice(0,insert?from.end:from.start)+(insert?raw:'')+snapshot.slice(from.end);
      const expected=insert
        ? [...entries.slice(0,end),...entries.slice(index)]
        : [...entries.slice(0,index),...entries.slice(end)];
      const after=outline(next);
      if(expected.length!==after.length||expected.some((item,i)=>item.name!==after[i].name||
          item.raw!==after[i].raw||item.depth!==after[i].depth))fail();
      area.value=next;
      area.dispatchEvent(new Event('input',{bubbles:true}));
      return selection;
    }
    // The plain-text path never evaluates or reparses an HTML fragment in a
    // live DOM. The heading class and level follow the bundled save shape.
    function textTypes(index){
      const from=region(index);
      if(!safeContainer(from.parent)||!resizable(from))return [];
      const available=kind=>window.wp.blocks.getBlockType('core/'+kind)&&
        window.wp.blocks.getBlockSupport?.('core/'+kind,'multiple',true);
      const fixedChild=fixed.get(from.parent?.name);
      if (fixedChild)return fixedChild==='core/list-item'&&available('list-item')?['list-item']:[];
      return [...(available('paragraph')?['paragraph']:[]),
        ...(available('heading')?['h1','h2','h3','h4','h5','h6']:[])];
    }
    function plain(index){
      const from=region(index);
      if(!textTypes(index).length||from.end-from.start>65536)return null;
      const heading=from.name==='core/heading';
      if(!heading&&from.name!=='core/paragraph')return null;
      if(Object.keys(from.attrs).some(key=>!heading||key!=='level'))return null;
      const level=Object.hasOwn(from.attrs,'level')?from.attrs.level:2;
      if(!Number.isInteger(level)||level<1||level>6)return null;
      const raw=snapshot.slice(from.start,from.end);
      const body=raw.slice(raw.indexOf('-->')+3,raw.lastIndexOf('<!--'));
      const match=/^(\s*)<(p|h[1-6])( class="wp-block-heading")?>([^<>]+)<\/\2>(\s*)$/u.exec(body);
      if(!match||match[2]!== (heading?'h'+level:'p') || (!heading&&match[3]) || !match[4].trim())return null;
      return {kind:heading?match[2]:'paragraph',before:match[1],html:match[4],after:match[5]};
    }
    // Replace only one recognized text node. The raw delimiters,
    // optional editor-only label, surrounding whitespace and siblings stay put.
    function line(index){
      const item=region(index);
      if(item.end-item.start>65536||!safeContainer(item.parent))return null;
      const heading=item.name==='core/heading';
      const slot=slotShapes.get(item.name);
      if(!heading&&!slot&&!lineShapes.has(item.name))return null;
      const {metadata,...attrs}=item.attrs;
      if(!resizable({...item,attrs})||
        Object.keys(attrs).some(key=>!heading||key!=='level'))return null;
      if(metadata!==undefined){
        if(!metadata||typeof metadata.name!=='string'||Object.keys(metadata).length!==1)return null;
        try{members(members(item.raw).get('metadata').value);}catch{return null;}
      }
      const raw=snapshot.slice(item.start,item.end);
      const begin=raw.indexOf('-->')+3,end=raw.lastIndexOf('<!--');
      if(end<=begin)return null;
      const body=raw.slice(begin,end).trim();
      let wrappers=lineShapes.get(item.name);
      if(slot){
        const match=slot.exec(body);
        if(!match)return null;
        wrappers=[match[1],body.slice(match[1].length+match[2].length)];
      }
      if(heading){
        const level=Object.hasOwn(attrs,'level')?attrs.level:2;
        if(!Number.isInteger(level)||level<1||level>6)return null;
        const tag='h'+level;
        wrappers=[body.startsWith('<'+tag+'>')?'<'+tag+'>':'<'+tag+' class="wp-block-heading">','</'+tag+'>'];
      }
      const [open,close]=wrappers;
      if(!body.startsWith(open)||!body.endsWith(close))return null;
      const html=body.slice(open.length,-close.length);
      const value=decodeLine(html);
      if(value===null)return null;
      const start=item.start+raw.indexOf(body,begin)+open.length;
      return {start,end:start+html.length,value};
    }
    function replaceLine(index,text){
      const current=line(index);
      if(!current)throw listError('Only a single plain line can be edited here.');
      if(current.value===text)return index;
      const next=snapshot.slice(0,current.start)+encodeLine(text)+snapshot.slice(current.end);
      if(new TextEncoder().encode(next).length>4*1024*1024)fail();
      const rows=outline(next);
      if(rows.length!==entries.length||rows.some((row,i)=>row.name!==entries[i].name||
          row.depth!==entries[i].depth||row.raw!==entries[i].raw))fail();
      area.value=next;
      area.dispatchEvent(new Event('input',{bubbles:true}));
      return index;
    }
    function editText(index,position,type,text){
      const from=region(index),transform=position==='transform';
      if(!textTypes(index).includes(type))throw listError('That block is unavailable in this position.');
      let html,before='',after='';
      if(transform){
        const existing=plain(index);
        if(!existing||existing.kind===type)throw listError('Only simple text can switch to a different paragraph or heading style.');
        ({html,before,after}=existing);
      }else{
        if(position!=='before'&&position!=='after')fail();
        if(entries.length>=4096)fail();
        html=encodeLine(text);
        before=after='\n';
      }
      const name=type==='paragraph'||type==='list-item'?type:'heading';
      const tag=name==='paragraph'?'p':name==='list-item'?'li':type;
      const attrs=name==='heading'&&tag!=='h2'?'{"level":'+tag[1]+'}':'';
      const classes=name==='heading'?' class="wp-block-heading"':'';
      const raw='<!-- wp:'+name+(attrs?' '+attrs:'')+' -->'+before+'<'+tag+classes+'>'+html+'</'+tag+'>'+after+'<!-- /wp:'+name+' -->';
      const at=position==='after'?from.end:from.start;
      const next=snapshot.slice(0,at)+raw+snapshot.slice(transform?from.end:at);
      if(new TextEncoder().encode(next).length>4*1024*1024)fail();
      const rows=outline(next);
      const selected=rows.findIndex(row=>row.start===at);
      if(selected<0||rows[selected].depth!==from.depth||rows[selected].name!=='core/'+name||
          rows[selected].raw!==attrs||rows.length!==entries.length+(transform?0:1))fail();
      const other=rows.filter((_,i)=>i!==selected);
      const previous=entries.filter((_,i)=>!transform||i!==index);
      if(other.some((row,i)=>row.depth!==previous[i].depth||row.name!==previous[i].name||row.raw!==previous[i].raw))fail();
      area.value=next;
      area.dispatchEvent(new Event('input',{bubbles:true}));
      return selected;
    }
    return {
      textTypes,
      readLine:index=>line(index)?.value??null,
      replaceLine,
      canInsert:index=>entries.length<4096&&textTypes(index).length>0,
      canTransform(index,type){
        const existing=plain(index);
        return !!existing&&existing.kind!==type&&textTypes(index).includes(type);
      },
      insertText(index,position,type,text){
        if(position==='transform')fail();
        return editText(index,position,type,text);
      },
      transform:(index,type)=>editText(index,'transform',type),
      canDuplicate:index=>!!splicePlan(index,true),
      canRemove:index=>!!splicePlan(index,false),
      duplicate:index=>resize(index,true),
      remove:index=>resize(index,false),
      canMove:(index,step)=>!!swap(index,step),
      move(index,step){
        const pair=swap(index,step);
        if(!pair) throw listError('These blocks cannot be moved together. Check their position and locks.');
        const {a,b,gap}=pair;
        const left=snapshot.slice(a.start,a.end),right=snapshot.slice(b.start,b.end);
        const next=snapshot.slice(0,a.start)+right+gap+left+snapshot.slice(b.end);
        const offset=step===1 ? a.start+right.length+gap.length : a.start;
        const after=outline(next);
        const moved=after.findIndex(entry=>entry.start===offset);
        if(after.length!==entries.length || moved===-1 || after[moved].name!==entries[index].name ||
            after[moved].depth!==entries[index].depth) fail();
        if(next!==snapshot){
          area.value=next;
          area.dispatchEvent(new Event('input',{bubbles:true}));
        }
        return moved;
      },
      labels:entries.map((item,i) => {
        const title=labelOf(item);
        return (i+1)+'. '+('› '.repeat(item.depth))+(title?title.slice(0,128)+' · ':'')+item.name;
      }),
      review(catalog,extensions=[]){
        if(area.value!==snapshot)stale();
        return review(entries,catalog,extensions);
      },
      label:index=>labelOf(region(index)),
      canRename:index=>renamable(region(index)),
      rename(index,value) {
        const item=region(index);
        const next=relabel(snapshot,item,value);
        if(next===snapshot)return false;
        const after=outline(next);
        if(after.length!==entries.length || after.some((other,i)=>other.name!==entries[i].name ||
          other.depth!==entries[i].depth || labelOf(other)!==(i===index?value.trim():labelOf(entries[i])))) fail();
        area.value=next;
        area.dispatchEvent(new Event('input',{bubbles:true}));
        return true;
      },
      select(index) {
        const {start,end} = region(index);
        area.focus();
        area.setSelectionRange(start,end);
      },
      focus(index) {
        const {name,start,end,depth} = region(index);
        const before = snapshot.slice(0,start), after = snapshot.slice(end);
        const outside = entries.filter(item => item.start < start || item.end > end).length;
        let expected = snapshot;
        return {
          name, nested:depth > 0,
          read() {
            if (area.value !== expected) stale();
            return expected.slice(before.length,expected.length-after.length);
          },
          commit(next) {
            if (area.value !== expected) stale();
            const parts = outline(next);
            if (!parts.length || parts[0].start !== 0 || parts.length + outside > 4096 ||
                parts.some(item => item.depth + depth >= 64)) fail();
            const roots = parts.filter(item=>item.depth===0);
            if (roots.at(-1).end !== next.length) fail();
            if (depth && (roots.length !== 1 || roots[0].name !== name)) {
              throw listError('Keep the nested block type and position, or edit the source.');
            }
            const candidate = before + next + after;
            if (candidate === expected) return;
            if (candidate.length > 4 * 1024 * 1024) fail();
            area.value = candidate;
            expected = area.value;
            area.dispatchEvent(new Event('input',{bubbles:true}));
          }
        };
      }
    };
  };
})();
