/* Optional focused editing. No content goes to the network or a live DOM here. */
(() => {
  'use strict';
  const fail = () => { throw new Error('Ambiguous block boundaries. Use the source editor instead.'); };
  const stale = () => { throw new Error('The source changed. Open the block list again.'); };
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
        const item = {name, start, depth:stack.length, end:position, parent:stack.at(-1)};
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

  window.wprOutline = area => {
    const snapshot = area.value;
    const entries = outline(snapshot);
    if (!entries.length) throw new Error('No delimited blocks. Classic text remains in the source editor.');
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
    return {
      canMove:(index,step)=>!!swap(index,step),
      move(index,step){
        const pair=swap(index,step);
        if(!pair) throw new Error('These blocks cannot be moved together. Check their position and locks.');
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
      labels:entries.map(({name,depth},i) => (i+1)+'. '+('› '.repeat(depth))+name),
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
              throw new Error('Keep the nested block type and position, or edit the source.');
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
