// Optional, explicitly user-operated recovery. No network, persistent browser
// storage, plaintext fallback or use of the login password/session as a key.
'use strict';
(() => {
  const magic='WPRD1';
  const offset=magic.length+16+12, limit=8*1024*1024;
  const bytes=text=>new TextEncoder().encode(text);
  const utf8=data=>new TextDecoder('utf-8',{fatal:true,ignoreBOM:true}).decode(data);
  const valid=(text,max)=>typeof text==='string'&&!/[\u0000\r\ud800-\udfff]/u.test(text)&&bytes(text).length<=max;
  const serial=(value,zero=false)=>Number.isSafeInteger(value)&&value>=(zero?0:1);
  function validNotes(value,available){
    if(!available)return value===null;
    if(!valid(value,65536))return false;
    const list=JSON.parse(value);
    const ids=new Set();
    if(!Array.isArray(list)||list.length>128)return false;
    for(const entry of list){
      if(!entry||typeof entry.id!=='string'||
         !/^[\da-f]{8}-[\da-f]{4}-4[\da-f]{3}-[89ab][\da-f]{3}-[\da-f]{12}$/i.test(entry.id)||
         ids.has(entry.id)||!valid(entry.content,65536))return false;
      ids.add(entry.id);
    }
    return value===JSON.stringify(list.map(({id,content})=>({id,content})));
  }
  function inspect(data,id,notes){
    if(!Array.isArray(data)||data.length!==5)return null;
    const [version,title,content,excerpt,footnotes]=data;
    if(!(id?serial(version):version===0)||!valid(title,4096)||title.includes('\n')||
       !valid(content,4*1024*1024)||!valid(excerpt,100000)||!validNotes(footnotes,notes))return null;
    return {version,title,content,excerpt,footnotes};
  }
  async function crypt(operation,phrase,context,header,data){
    // Fixed-cost, versioned envelope. Authentication also covers the editor
    // identity and target; a file cannot choose its own cost or destination.
    const root=await crypto.subtle.importKey('raw',bytes(phrase),'PBKDF2',false,['deriveKey']);
    const options={name:'PBKDF2',hash:'SHA-256',salt:header.slice(magic.length,-12),iterations:600000};
    const key=await crypto.subtle.deriveKey(options,root,{name:'AES-GCM',length:256},false,[operation]);
    return crypto.subtle[operation]({name:'AES-GCM',iv:header.slice(-12),tagLength:128,
      additionalData:context},key,data);
  }
  const escape=text=>text.replaceAll('&','&amp;').replaceAll('<','&lt;').replaceAll('>','&gt;');
  window.wprLocalCopy=({slot,lang,site,actor,endpoint,id,version,notes,snapshot,canRestore,restore})=>{
    const L=(english,japanese)=>lang==='ja'?japanese:english;
    if(!slot||!serial(actor)||!serial(id,true)||!(id?serial(version):version===0))return;
    slot.lang=lang==='ja'?'ja':'en';
    slot.hidden=false;
    if(!globalThis.crypto?.subtle||typeof crypto.getRandomValues!=='function'){
      slot.textContent=L('Local encrypted copies require Web Crypto on HTTPS or localhost.','暗号化した控えを利用するには HTTPS または localhost と Web Crypto が必要です。');
      return;
    }
    const summary=L('Encrypted local copy','暗号化した控えを端末に保存');
    const caution=L('Use a separate, unique passphrase of at least 12 characters. Keep it somewhere safe: it cannot be reset. Only title, body, supported footnotes and excerpt are copied. No publication settings, attachments or pending block inputs.','ログイン用とは異なる専用のパスフレーズを12文字以上で設定し、別の場所に保管してください。再発行はできません。タイトル・本文・対応する脚注・抜粋のみを保存します。公開設定、添付ファイル、挿入前の入力は含みません。');
    const note=L('Only open your own files on this site, with this account and the same item (or another new item of the same type if never saved). No file is sent for review.','このサイトで同じアカウント・同じ記事の自分のファイルだけを開いてください。新規の記事なら同じ種類の新規画面を使います。確認時にファイルは送信されません。');
    const secret='type="password" minlength="12" maxlength="256" autocomplete="new-password" spellcheck="false"';
    const action=(op,label)=>`<button type="button" class="outline" data-local-action="${op}">${label}</button>`;
    // All controls are unnamed and outside the server's edit form.
    slot.innerHTML=`<summary>${summary}</summary><p>${caution}</p>
      <label>${L('Local passphrase','保存・復元用パスフレーズ')}<input ${secret} data-local-key></label>
      <label>${L('Repeat for download only','保存時のみ再入力')}<input ${secret} data-local-verify></label>
      <div class="actions">${action('encrypt',L('Prepare encrypted download','暗号化して保存の準備'))}
      <a hidden download="private-draft.wprd" data-local-link>${L('Download encrypted copy','暗号化した控えをダウンロード')}</a></div>
      <p>${note}</p>
      <label>${L('Encrypted file (up to 8 MiB)','暗号化したファイル（8 MiB まで）')}<input type="file" accept=".wprd" data-local-file></label>
      <div class="actions">${action('review',L('Compare with editor','編集画面と比較'))}${action('clear',L('Clear local review','確認内容を消去'))}</div>
      <p data-local-status role="status" tabindex="-1"></p>
      <div data-local-report tabindex="-1"></div>`;
    const el=name=>slot.querySelector('[data-local-'+name+']');
    const file=el('file'),pass=el('key'),repeat=el('verify'),link=el('link'),report=el('report'),status=el('status');
    const context=bytes(JSON.stringify([magic,site,actor,endpoint,id,notes]));
    const current=()=>{
      const {title,content,excerpt,meta}=snapshot();
      return [version,title,content,excerpt,notes?meta?.footnotes:null];
    };
    const capture=()=>JSON.stringify(current());
    let generation=0, plan, href, busy=false;
    function forget(){
      plan=undefined;
      if(href)URL.revokeObjectURL(href);
      href=undefined;
      link.removeAttribute('href');
      link.hidden=true;
      report.textContent='';
      status.textContent='';
      generation++;
    }
    function clear(){
      forget();
      pass.value=repeat.value=file.value='';
    }
    const say=text=>{status.textContent=text;status.focus();};
    const changed=L('The editor or file changed. Review again.','編集内容またはファイルが変わりました。もう一度比較してください。');
    const invalid=L('Cannot open this copy. Check the passphrase, file, site, account and item.','この控えを開けません。パスフレーズ、ファイル、サイト、アカウント、対象記事を確認してください。');
    const blocked=L('Resolve the server working copy or conflict before restoring here. Download any unsaved changes first.','サーバーの作業コピーや競合を先に解消してください。未保存の変更があれば先にダウンロードしてください。');
    const badSize=L('The text or footnotes exceed the supported format or limits. Keep the source before leaving.','本文または脚注が対応形式か上限を超えています。画面を離れる前にソースを保管してください。');
    function compare(input,record,baseline){
      const now=JSON.parse(baseline);
      const groups=[
        ['title',L('Title','タイトル'),[now[1]],[record.title]],
        ['body',notes?L('Body and footnotes','本文と脚注'):L('Body','本文'),[now[2],now[4]],[record.content,record.footnotes]],
        ['excerpt',L('Excerpt','抜粋'),[now[3]],[record.excerpt]]
      ].filter(([, ,a,b])=>a.some((s,i)=>s!==b[i]));
      if(!groups.length){say(L('The editor already matches this copy.','現在の内容と同じです。'));return;}
      const mismatch=version!==record.version;
      const warning=mismatch?`<p><strong>${L('Different versions. Check for newer edits before replacing any text.','バージョンが異なります。新しい変更を上書きしないか確認してください。')}</strong></p>`:'';
      const raw=values=>values.filter(v=>v!==null).map(v=>`<pre>${escape(v)}</pre>`).join('');
      report.innerHTML=`<p>${L('Editor version','編集中のバージョン')} ${version} · ${L('File version','ファイルのバージョン')} ${record.version}</p>${warning}`+
        groups.map(([key,name,a,b])=>`<fieldset><legend>${name}</legend>
          <strong>${L('Current editor','編集中')}</strong>${raw(a)}
          <strong>${L('Local file','端末の控え')}</strong>${raw(b)}
          <label class="check"><input type="checkbox" data-local-use-${key}>${L('Use the local file for','控えから反映する項目：')} ${name}</label></fieldset>`).join('')+
        `<p>${L('Only checked fields will change. Automatic working copies pause until you explicitly save.','選択した項目だけを反映し、手動で保存するまで自動保存を停止します。')}</p>`+
        action('use',L('Load checked fields into editor','選択した項目を編集画面に反映'));
      plan={input,record,baseline,keys:groups.map(([key])=>key)};
      report.focus();
    }
    function use(){
      if(!plan||file.files[0]!==plan.input||capture()!==plan.baseline){forget();say(changed);return;}
      if(!canRestore()){say(blocked);return;}
      const chosen=plan.keys.filter(key=>el('use-'+key).checked);
      if(!chosen.length){say(L('Check at least one field.','反映する項目を選んでください。'));return;}
      if(!confirm(L('Replace the checked fields in this editor only? This will not save or publish.','選択した項目を編集画面で置き換えますか？ 保存・公開は行いません。')))return;
      const {record}=plan;
      const changes={};
      if(chosen.includes('title'))changes.title=record.title;
      if(chosen.includes('body')){changes.content=record.content;if(notes)changes.footnotes=record.footnotes;}
      if(chosen.includes('excerpt'))changes.excerpt=record.excerpt;
      restore(changes);
      clear();
      say(L('Loaded in source mode. Check the text and choose Save or Save working copy.','ソース編集に反映しました。確認後に「Save」または「Save working copy」を選んでください。'));
    }
    async function run(op){
      if(op==='clear'){clear();return;}
      if(busy||!slot.isConnected)return;
      if(op==='use'){use();return;}
      const saving=op==='encrypt';
      if(!saving&&op!=='review')return;
      forget();
      const ticket=generation,input=file.files[0],phrase=pass.value,verify=repeat.value;
      pass.value=repeat.value='';
      if(!valid(phrase,1024)||[...phrase.trim()].length<12||phrase.length>256||(saving&&phrase!==verify)){
        say(L('Use at least 12 characters. For download, enter the same passphrase twice.','12文字以上で入力してください。保存するときは確認欄にも同じ内容を入力します。'));return;
      }
      if(!saving&&!canRestore()){say(blocked);return;}
      if(!saving&&(!input||input.size<=offset+16||input.size>limit||!input.name.toLowerCase().endsWith('.wprd'))){say(invalid);return;}
      busy=true;
      slot.setAttribute('aria-busy','true');
      const active=()=>ticket===generation&&slot.isConnected;
      try{
        status.textContent=L('Working on this device…','この端末で処理中です…');
        const baseline=capture();
        if(saving){
          const data=bytes(baseline);
          if(!inspect(JSON.parse(baseline),id,notes)||offset+data.length+16>limit){say(badSize);return;}
          const header=crypto.getRandomValues(new Uint8Array(offset));
          header.set(bytes(magic));
          const cipher=await crypt('encrypt',phrase,context,header,data);
          if(!active())return;
          if(capture()!==baseline){say(changed);return;}
          href=URL.createObjectURL(new Blob([header,cipher],{type:'application/octet-stream'}));
          link.href=href;
          link.hidden=false;
          status.textContent=L('Prepared a snapshot. Download it now and verify the file before leaving.','現在の控えを準備しました。ダウンロードし、保存を確認してから画面を離れてください。');
          link.focus();
        }else{
          const data=new Uint8Array(await input.arrayBuffer());
          if(!active())return;
          if(data.length!==input.size||utf8(data.slice(0,magic.length))!==magic){say(invalid);return;}
          const plain=await crypt('decrypt',phrase,context,data.slice(0,offset),data.slice(offset));
          if(!active())return;
          const text=utf8(plain);
          const decoded=JSON.parse(text);
          const record=inspect(decoded,id,notes);
          if(!record||JSON.stringify(decoded)!==text){say(invalid);return;}
          if(file.files[0]!==input||capture()!==baseline){say(changed);return;}
          if(!canRestore()){say(blocked);return;}
          status.textContent='';
          compare(input,record,baseline);
        }
      }catch{
        if(active()){forget();say(saving?L('Could not prepare a copy. Keep your source.','控えを作成できません。ソースを保管してください。'):invalid);}
      }finally{busy=false;slot.setAttribute('aria-busy','false');}
    }
    file.addEventListener('change',forget);
    slot.addEventListener('toggle',()=>{if(!slot.open)clear();});
    slot.addEventListener('click',event=>{
      const control=event.target.closest('[data-local-action]');
      if(control)run(control.dataset.localAction).catch(()=>{forget();say(changed);});
    });
    return clear;
  };
})();
