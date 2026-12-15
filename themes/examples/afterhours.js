/** @type {WprTheme} */
export const theme = {
  apiVersion: 1,
  slug: 'afterhours',
  name: 'After Hours',
  version: '1.2.0',
  author: 'WordPress-Rust',
  description: 'A nocturnal magazine with a one-click print layout.',
  patterns: [{
    slug: 'late-notes', title: 'Late notes',
    blocks: [
      { type: 'heading', level: 2, text: 'After dark' },
      { type: 'paragraph', text: 'A short dispatch from the city after sundown.' },
      { type: 'separator' }
    ]
  }],
  templates: {
    index: `<div class="night"><div class="night-strip">AFTER HOURS · {{year}}</div>{{header}}<div class="wpr-site-frame"><main id="content">{{content}}</main>{{sidebar}}</div>{{footer}}</div>`,
    single: `<div class="night"><div class="night-strip">LONG READ · {{year}}</div>{{header}}<div class="wpr-site-frame"><main id="content">{{content}}</main>{{sidebar}}</div>{{footer}}</div>`
  },
  style: `
    body.afterhours {color-scheme:dark;--paper:#17172a;--ink:#fff6e7;--accent:#ffb979;--muted:#cdc3e1;--surface:#25243e;--rule:#4e4c69;--tint:#3f3854;--accent-text:#1d1c30}
    .night-strip {text-align:center;letter-spacing:.25em;font:700 .72rem var(--sans);background:#ffb979;color:#17172a;padding:.7rem}
    .night .intro h1,.night .story h2 {font-family:var(--sans);font-weight:750;letter-spacing:-.05em}
    .night .story h2 a:hover {color:var(--accent)}
    .night-print {font-size:.85rem;padding:.35rem .7rem}
    @media print { .night-print,.night-strip,.night .foot,.night .comments,.night .reply {display:none} }
  `
};

/** @param {WprContext} ctx */
export function mount(ctx) {
  const nav=ctx.root.querySelector('.mast nav');
  if(!nav) return;
  const print=document.createElement('button');
  print.type='button';
  print.className='night-print';
  print.textContent='Print';
  print.addEventListener('click',()=>window.print());
  nav.append(print);
}
