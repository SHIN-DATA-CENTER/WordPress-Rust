/** A TypeScript-authored theme. Templates and styles are compiled into the package. */
export const theme = {
  apiVersion: 1,
  slug: 'fieldnotes',
  name: 'Fieldnotes',
  version: '1.2.0',
  author: 'WordPress-Rust',
  description: 'An airy journal in moss and ink, with a reading-width toggle.',
  patterns: [{
    slug: 'field-report', title: 'Field report',
    blocks: [
      { type: 'heading', level: 2, text: 'Observation' },
      { type: 'paragraph', text: 'Where did you find it? Describe the light, weather and surroundings.' },
      { type: 'separator' }
    ]
  }],
  templates: {
    index: `<div class="fieldnotes"><header class="field-mast"><div>{{siteLink}}</div><nav>{{navigation}}</nav></header>
      <div class="wpr-site-frame"><main id="content"><div class="field-label">THE JOURNAL · {{year}}</div>{{content}}</main>{{sidebar}}</div>{{footer}}</div>`,
    single: `<div class="fieldnotes"><header class="field-mast">{{siteLink}}<nav>{{navigation}}</nav></header>
      <div class="wpr-site-frame"><main id="content"><div class="field-label">FIELD NOTES · {{year}}</div>{{content}}</main>{{sidebar}}</div>{{footer}}</div>`
  },
  style: `
    body.fieldnotes { --paper:#f5f2e9; --ink:#243323; --accent:#3c603f; --rule:#c4cbb9 }
    .field-mast { display:flex;align-items:center;flex-wrap:wrap;gap:1rem;justify-content:space-between;
      margin:0 auto;padding:2.1rem 0;width:90%;max-width:77rem;border-bottom:3px double var(--ink) }
    .field-mast a {color:var(--ink);text-decoration:none}
    .field-mast nav {display:flex;gap:1.25rem}
    .field-label {margin-top:2.2rem;letter-spacing:.2em;font:600 .76rem var(--sans);color:var(--accent)}
    .fieldnotes .intro {padding-top:1.6rem}
    .fieldnotes .story h2 {font-style:italic}
    .fieldnotes .field-control {border:1px solid currentColor;color:var(--ink);background:transparent;padding:.38rem .8rem;font-size:.8rem}
    .fieldnotes.roomy .prose {max-width:none;line-height:1.92}
    .fieldnotes.roomy .single {max-width:60rem}
  `
} satisfies WprTheme;

export function mount(ctx: WprContext): void {
  const bar = ctx.root.querySelector('.field-mast');
  if (!bar || ctx.view !== 'single') return;
  const control = document.createElement('button');
  control.className = 'field-control';
  control.type = 'button';
  control.textContent = 'Wider reading';
  control.setAttribute('aria-pressed', 'false');
  control.addEventListener('click', () => {
    const roomy = ctx.root.classList.toggle('roomy');
    control.setAttribute('aria-pressed', String(roomy));
    control.textContent = roomy ? 'Standard width' : 'Wider reading';
  });
  bar.append(control);
}
