# Native Theme API v1

This independent API accepts **TypeScript or JavaScript theme source**. The public page is rendered first by Rust. A self-hosted browser ES module adds interactions after load. JavaScript disabled? Links, public posts, navigation, search and comment forms are rendered as HTML. Rust never evaluates a theme module, never invokes a compiler and never runs install hooks.

WordPress itself has [classic and block themes](https://developer.wordpress.org/themes/getting-started/what-is-a-theme/). Classic templates generally rely on PHP; [block themes](https://developer.wordpress.org/themes/core-concepts/theme-structure/) use block HTML, with style.css and templates/index.html as core files. Neither an arbitrary PHP theme nor every WordPress block or theme.json setting is natively equivalent to this contract.

[Migrate existing WordPress themes offline](THEME-CONVERSION.md), or create a new native theme as follows.

The [site editor](SITE-EDITOR.md) stores per-site templates, parts, typed global styles and their revision histories separately from the immutable package. Review any stored overrides when updating a theme in place. For existing WordPress themes, see [the local conversion CLI](THEME-CONVERSION.md).

## Try a verified example

The samples are committed prebuilt, so **Node, npm and PHP are not runtime requirements**. Run in the repository root after installing a test site. `wordpress-rust` below means the compiled executable, or `cargo run --locked --` followed by its arguments.

```text
wordpress-rust theme check themes/dist/fieldnotes.wpr.json
wordpress-rust theme install themes/dist/fieldnotes.wpr.json
wordpress-rust theme install themes/dist/afterhours.wpr.json
wordpress-rust theme list
wordpress-rust theme activate fieldnotes
wordpress-rust serve
```

Go to the front page, then a single post. **Fieldnotes** (TypeScript) adds a reading-width control to single posts. **After Hours** (plain JS) adds a print control. Switch installed themes from **Admin → Appearance** or `wordpress-rust theme activate afterhours`. Return to a known default with `wordpress-rust theme activate paper`; `midnight` is also built in. Activation persists in the site DB, separately for each WP_SITE.

- Replacing an installed package requires the explicit `theme install FILE --replace` flag. Keep source under version control. `theme rollback SLUG` swaps the last package with its previous stored revision; it does not switch away from another theme.
- Active settings are validated before they change. A missing or malformed active package falls back to Paper. The site only serves the currently active package's hashed CSS and JS paths; changing a theme invalidates old paths. For an already loaded page, reload after switching.
- A browser module error cannot undo arbitrary DOM changes already made by a script. The built-in runtime marks a failed mount; if scripts cause issues switch to Paper from the CLI or administration page, which never loads theme assets.

## Build a new theme

Use a recent supported Node.js version (tested with 26) on the development machine, not a web upload. The pinned package lock installs TypeScript 6.0.3; avoid unreviewed hooks. See [TypeScript compiler options](https://www.typescriptlang.org/docs/handbook/compiler-options.html).

```text
cd themes
npm ci --ignore-scripts --no-audit --no-fund
npm run build
npm test
node build.mjs examples/fieldnotes.ts dist/my-test.wpr.json
```

For converted WordPress themes, `npm run test:conversion` after a debug `cargo build --locked` checks TS and JS output from each bundled theme against the SDK and Rust package reader. See [conversion coverage and limits](THEME-CONVERSION.md). This separate integration test uses Node's temporary disposable directories (tested with Node 26).

Start with `themes/examples/fieldnotes.ts` or `themes/examples/afterhours.js`; choose a unique slug before installing. For a new entry file, export:

- A single `export const theme` object conforming to `themes/theme.d.ts`. Values are static object literals, strings or numbers only. Use TypeScript `satisfies WprTheme` or JavaScript JSDoc `@type {WprTheme}`.
- `export function mount(ctx: WprContext): void` or an asynchronous equivalent. The compiler checks both TS and JS, reads the definition as data, removes it from the generated browser script, and emits a JSON package. The current SDK expects one self-contained entry, not server-side imports or an npm application.
- The browser receives a frozen object with `apiVersion`, `root` (the body), `siteName`, `base`, `api` (wp/v2 URL), `view` and `theme`. The runtime signals successful initialization with a `wpr:mounted` event on the root. Do not rely on this for security or authorization.

### Rust server-rendered layout

`templates.index` is mandatory. Optional views: `front`, `archive`, `search`, `single`, `page`, `attachment`, `notFound`. Front/search fall back to archive, pages/attachments to single, then index. `notFound` uses index as a fallback and preserves HTTP 404. Templates are restricted structural HTML; no executable tags, inline event handlers, forms, styles, remote embeds or template code. Unknown structural elements and attributes may be stripped. Use a `main` element with `id="content"` for accessibility. The following text slots are substituted once; never put them in HTML attributes:

| Slot | Result |
|---|---|
| `{{content}}` | Required **exactly once**, the server-rendered list or article, including applicable forms |
| `{{header}}`, `{{footer}}` | Site override → package part → built-in chrome |
| `{{searchForm}}` | A native GET form (`s`) with a localized label, submitted to the current site's root |
| `{{loginOut}}` | Link to this site's [dedicated login or logout confirmation screen](BLOCK-EDITOR.md#search-and-loginout); never an inline password form |
| `{{siteLink}}`, `{{navigation}}` | Site home anchor and [selected menu list](CLASSIC-MENUS.md) (fallback: published page anchors). Place the navigation slot inside a `nav` landmark, not inside another `ul`. |
| `{{siteLogo}}`, `{{siteLogoImage}}` | [Site identity](OPERATIONS.md#site-logo-and-icon): home-linked logo or just its image; both empty if none |
| `{{siteTitle}}`, `{{siteDescription}}`, `{{pageTitle}}` | Escaped text |
| `{{year}}` | UTC year |

### Shared parts

Both TypeScript and JavaScript can provide `parts.header` and/or `parts.footer` alongside `templates`. No migration is needed for older v1 packages. Example properties inside a literal theme definition:

```ts
templates: { index: '{{header}}<main id="content">{{content}}</main>{{footer}}' },
parts: {
  header: '<header class="mast">{{siteLink}}<nav>{{navigation}}</nav></header>',
  footer: '<footer class="foot"><span>{{siteTitle}} · {{year}}</span>{{searchForm}}</footer>',
},
```

A part must have displayable text or a site slot. Package parts are leaves: no `main` region, `{{content}}`, `{{header}}` or `{{footer}}`. Each uses the same structural allowlist, 64 KiB and 48-slot bounds as a view. No arbitrary form HTML is accepted. A template must reference a part to show it. The [Site Editor](SITE-EDITOR.md) saves overrides by site and theme; reset returns to the currently active package part or native fallback.

This is real Rust-side template composition plus browser enhancement, **not** server-side JS rendering, a PHP interpreter or complete WordPress template hierarchy. CSS follows the base stylesheet, with a slug class on the public body. Keep styles scoped. The optional `assets` map holds base64-encoded PNG, JPEG, WebP or WOFF2 files under simple lowercase filenames such as `body-font.woff2`; use relative CSS URLs. Optional `notice` text travels with the bundle. The package limit is 1 MiB, with a 256 KiB stylesheet, 512 KiB script, 64 KiB per view and up to 48 slot references per view.

## Trust boundary

**Install only trusted, reviewed packages.** Browser JS has same-origin privileges and can act with a logged-in visitor's authority. The format check checks structure and bounded inputs, not the behavior of JS or CSS. Installation is local CLI only; the administrator REST control activates known packages and does not accept code. The renderer never reads arbitrary paths from a theme, evaluates PHP, executes npm commands, or fetches external theme files. The browser CSP restricts scripts, styles, and API connections to the same origin. Use isolated sites for different trust domains, not path-based tenants on one origin.

## Test evidence

`tests/theme_parts.rs` covers part resolution, editor override/reset, scoped search and legacy/child conversion. `tests/themes.rs` exercises actual CLI package checks, installation, persisted activation, admin REST changes, SSR, CSS/JS retrieval and MIME types, unknown-path rejection, version rollback and safe fallback. `themes/test/sdk.test.mjs` rebuilds both shipped examples, compares the generated packages, and exercises their client hooks using a minimal DOM double. This is not a screenshot or an audit of third-party code.
