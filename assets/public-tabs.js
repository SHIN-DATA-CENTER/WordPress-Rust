// Progressive enhancement only. Before this module runs every panel is a
// readable native disclosure. Never parse saved text as HTML or code.
'use strict';
(() => {
  let sequence = 0;
  function enhance(group) {
    const [label, ...parts] = group.children;
    if (!label?.classList.contains('wpr-tab-label') || !parts.length || parts.length > 32) return;
    const items = [];
    for (const part of parts) {
      const [summary, body] = part.children;
      if (part.tagName !== 'DETAILS' || !part.classList.contains('wpr-tab-panel') ||
          part.children.length !== 2 || summary.tagName !== 'SUMMARY' ||
          !body.classList.contains('wpr-tab-body') || !summary.textContent.trim()) return;
      items.push({ body, label:summary.textContent, open:part.open });
    }
    const list = document.createElement('div');
    list.className = 'wp-block-tab-list';
    list.setAttribute('role', 'tablist');
    list.setAttribute('aria-label', label.textContent);
    const choose = (index, move) => {
      items.forEach(({button,body}, i) => {
        const active = i === index;
        button.setAttribute('aria-selected', String(active));
        button.tabIndex = active ? 0 : -1;
        body.hidden = !active;
      });
      if (move) items[index].button.focus();
    };
    items.forEach((item, i) => {
      const { body } = item;
      const button = document.createElement('button');
      let key;
      do {
        key = 'wpr-tab-' + (++sequence);
      } while (document.getElementById(key) || document.getElementById(key + '-content'));
      button.id = key;
      button.type = 'button';
      button.textContent = item.label;
      button.setAttribute('role', 'tab');
      button.setAttribute('aria-controls', key + '-content');
      button.addEventListener('click', () => choose(i, true));
      button.addEventListener('keydown', event => {
        if (event.altKey || event.metaKey || event.ctrlKey || event.isComposing) return;
        let next = i;
        const direction = group.closest('[dir]')?.dir === 'rtl' ? -1 : 1;
        switch (event.key) {
          case 'ArrowRight': next += direction; break;
          case 'ArrowLeft': next -= direction; break;
          case 'Home': next = 0; break;
          case 'End': next = items.length - 1; break;
          default: return;
        }
        event.preventDefault();
        choose((next + items.length) % items.length, true);
      });
      list.append(button);
      item.button = button;
      body.id = key + '-content';
      body.tabIndex = 0;
      body.setAttribute('role', 'tabpanel');
      body.setAttribute('aria-labelledby', key);
    });
    const active = items.findIndex(item => item.open);
    choose(active === -1 ? 0 : active, false);
    group.replaceChildren(list, ...items.map(item => item.body));
  }
  for (const group of document.querySelectorAll('div.wp-block-tabs.wpr-tabs')) {
    enhance(group);
  }
})();
