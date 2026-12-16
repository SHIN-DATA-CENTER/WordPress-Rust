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

## Review a package without a site

```text
wordpress-rust theme review themes/dist/fieldnotes.wpr.json
wordpress-rust theme install themes/dist/fieldnotes.wpr.json --expect-revision REVIEWED_SHA256
wordpress-rust theme activate fieldnotes --expect-revision REVIEWED_SHA256
```

Replace `REVIEWED_SHA256` with the 64-digit **revision** in the review JSON. The first command works before installing a site. It inventories template and part names, assignable templates, generated Gutenberg starter content, placeholder counts, asset formats and sizes, and SHA-256 digests of browser JS, CSS, notices and assets. No hook runs; the source does not need to be trusted to execute. Use a direct, regular local path without symlinks or `..` for review and revision-checked installation.

The revision identifies this build's **normalized package** (including CSS, JS and bundled file contents), not the raw file bytes. JSON spacing alone won't change it. It is neither a signature nor an approval of what the code does. Before activating, review the actual browser script and stylesheet from a trusted source and check placeholder destinations. If you rebuild, review the exact output you intend to install.

Both optional guards reject a different revision before changing installed data or the active selection. Installation does not activate a new theme. **Replacing the active theme immediately updates its live package**, so test separately first. Replacing still requires `--replace` even when passing a digest. Built-in Paper and Midnight have no package revision; switch back with `theme activate paper`.

## Review and restore a previous build

Under **Appearance → Review versions**, a site administrator with an interactive session can compare the two installed builds without running a theme module. The cards show version labels, full package and JS/CSS hashes, template/part/asset counts and placeholder links. Compare those hashes with the trusted source review. The browser cannot install or upload a package. Selecting a custom theme pins its reviewed revision; changing the selected theme in another window forces a refresh.

**Restore previous build** asks for confirmation. It swaps the two packages in this site only. Restoring an active package updates the live site immediately; restoring an inactive one does not activate it. The swap requires both exact revisions and the active/inactive state shown at review time. Repeating an old request cannot toggle the builds back. The previous package is not an audit log or a backup: the next distinct replacement overwrites it, while reinstalling identical bytes preserves it. Use a separate backup before a cutover. This does not restore edited templates, settings or articles.

```text
wordpress-rust theme history fieldnotes
wordpress-rust theme rollback fieldnotes --expect-revision CURRENT_SHA256 --restore-revision PREVIOUS_SHA256
```

Read `current.revision` and `previous.revision` from the history JSON. These digests cover the bytes stored by the installing build, the same identity used in active asset URLs. The additional `normalized_revision` identifies the package as normalized by the currently running build and can differ after a format upgrade. The CLI guard compares both stored revisions, regardless of activation state. Legacy `theme rollback SLUG` remains a local recovery path if the installed package is malformed and the saved one is valid; verify the backup first. Invalid backups cannot be restored. Built-in themes have neither package nor history.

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

- A single `export const theme` object conforming to `themes/theme.d.ts`. Values are static object literals, arrays, booleans, strings or numbers only. Use TypeScript `satisfies WprTheme` or JavaScript JSDoc `@type {WprTheme}`.
- `export function mount(ctx: WprContext): void` or an asynchronous equivalent. The compiler checks both TS and JS, reads the definition as data, removes it from the generated browser script, and emits a JSON package. The current SDK expects one self-contained entry, not server-side imports or an npm application.
- The browser receives a frozen object with `apiVersion`, `root` (the body), `siteName`, `base`, `api` (wp/v2 URL), `view` and `theme`. The runtime signals successful initialization with a `wpr:mounted` event on the root. Do not rely on this for security or authorization.

### Rust server-rendered layout

### Template hierarchy

`templates.index` is mandatory. For new TypeScript or JavaScript themes, set `hierarchy: 'wordpress'` in the v1 theme definition. The built-in themes and new conversions use these rules. The optional views are listed below, highest priority first; for each name, a [saved site override](SITE-EDITOR.md) precedes the package's layout of that name. An override at a *less* specific name does not replace a more specific layout.

| Request | Templates checked |
|---|---|
| Latest posts on the front page | `front` → `home` → `index` |
| Static front page | `front` → `page` → `singular` → `index` |
| Separate page selected for posts | `home` → `index` |
| Article, including registered public post types | `single` → `singular` → `index` |
| Designated privacy page | `privacyPolicy` → `page` → `singular` → `index` |
| Other page | `page` → `singular` → `index` |
| Media attachment | `attachment` → `single` → `singular` → `index` |
| Category, tag, custom taxonomy, author or date archive | `category`, `tag`, `taxonomy`, `author` or `date` → `archive` → `index` |
| General post-type archive | `archive` → `index` |
| Search | `search` → `index` |
| Missing URL | `notFound` → `index` (preserves HTTP 404) |

The browser's `ctx.view` is the requested view, not the final fallback name. For example, the static front page resolves the `front` view even when it renders `page`. `singular` is a shared fallback rather than a new URL. The editor and converter use WordPress slugs `front-page`, `privacy-policy` and `404` for `front`, `privacyPolicy` and `notFound`. When no `privacyPolicy` layout is declared by the package, the policy page still supplies `page` to older browser scripts. The remaining names are identical in all three interfaces.

Packages without `hierarchy` retain legacy v1 fallbacks: a posts front page and search may use `archive` before `index`; a static front page uses the page hierarchy, and pages may use `single` before `index`. Old browser modules continue to see the familiar `archive` context on a separate posts page and specialized archives, and `page` on a static front page. Set the new property to opt in. No runtime plugin hooks, slug/ID-specific layouts, filename probing, or MIME-specific attachment views are implied. Compare the [WordPress handbook](https://developer.wordpress.org/themes/templates/template-hierarchy/) with the [7.2 template loader](https://github.com/WordPress/WordPress/blob/7.2/wp-includes/template-loader.php).

### Post and page template choices

Optional `customTemplates` let authors select a layout in the post/page editor's **Template** field. Unlike global Site Editor changes, this choice belongs to a single piece of content. For example, add this property alongside `templates` in a TypeScript or JavaScript definition:

```ts
customTemplates: [
  {
    name: 'wide-canvas', title: 'Wide canvas', postTypes: ['page'],
    layout: '{{header}}<main id="content" class="wide">{{content}}</main>{{footer}}',
    hideTitle: true
  },
  {
    name: 'dispatch', title: 'Dispatch', postTypes: ['post', 'page'],
    layout: '<main id="content">{{siteLink}}<p>Dispatch · {{year}}</p>{{content}}</main>'
  }
],
```

- Register up to 32 unique lower-case identifiers (ASCII letters, digits, hyphens and underscores, alphanumeric first, up to 100 bytes). Built-in template names and `default` are reserved, except the name `404` for a `missingPage` body. Use 1–16 supported post-type names per choice, such as `page`, `post` or a registered public type. The server validates every layout just like a normal page template. `hideTitle` hides the native article heading visually but keeps a semantic heading.
- An optional `body` on a page-only layout (`postTypes: ['page']`) intentionally **replaces** the displayed page body. The editor marks these choices. Stored page text and REST/export source are not overwritten. The regular password gate, page URL and visibility rules apply first. Generated layouts do not append the article's normal media, meta and discussion sections.
  - `body: { type: 'recentPosts', count: 3 }` shows 1–20 latest public, unprotected posts, newest first, with local dates and linked titles. No arbitrary filters, query callbacks or per-item HTML.
  - `body: { type: 'contributors' }` lists at most 100 author-capable accounts with published, unprotected ordinary posts. Sorted by public post count, with display name, a short bio and author archive link; no avatars, emails or remote profiles.
  - `body: { type: 'missingPage' }` renders the native missing-page message and home link. Add `{{searchForm}}` to the layout for a local search. Assigning this design to a real page does not turn its HTTP 200 into a 404.
- The saved selection overrides the theme's ordinary single/page views. In WordPress hierarchy mode the actual `front` template still wins on a static front page. For an unprotected page assigned by ID in `page_for_privacy_policy`, the dedicated `privacyPolicy` layout follows any applicable `front` layout and precedes the per-page choice. A page named `privacy-policy` alone is not enough. An existing `customTemplates` entry of that name stays a separate per-page choice. A blog index always uses the posts hierarchy. A locked article keeps the normal access form. An active selection is identified by `data-post-template` on the body and `ctx.postTemplate` in the browser hook. An unavailable assignment falls back to normal rendering without deleting its saved value.
- The callable REST interface uses the existing post/page `template` field. An empty string or `default` resets the choice. When the requester can edit this post type, `GET /wp-json/wp/v2/types/{type}` includes a native `wpr_templates` list of `{name,title}`, never the layout markup. New assignments must exist for that type on the active theme. Editing an unrelated field preserves an unavailable imported name.
- The WXR importer and exporter carry [`_wp_page_template`](https://developer.wordpress.org/reference/functions/get_page_template_slug/). An imported classic ID such as `page-templates/full-width.php` is an opaque lookup key only. The server never opens the named file. Install the converted theme to make a matching choice active; switching away and back is reversible.
- This is a package-level list for single items, not runtime PHP, an independent per-item block editor, a query builder or an arbitrary template upload.

### Listing totals and page links

A complete template can include one `{{queryTotal}}` (result count) **or** `{{queryRange}}` (visible positions and total) and one of:

- `{{queryPagination}}`: previous, page numbers and next.
- `{{queryButtons}}`: previous and next only.
- `{{queryNumbers}}`: numbers only.

Append `:arrow`, `:chevron`, `:arrow-icons` or `:chevron-icons` to either of the first two, e.g. `{{queryButtons:arrow}}`. Icon-only controls retain accessible labels. With no matching pager slot the ordinary links remain. A pager is empty for a single page. A custom total removes the numeric badge from the default heading. Neither a singular request nor a header/footer part provides a listing query.

```html
{{header}}<main id="content">{{searchTitle}}{{queryRange}}{{content}}{{queryPagination:chevron-icons}}</main>{{footer}}
```

Equivalent standalone editor markup: a self-closing [query total](../wp-includes/blocks/query-total.php), the native content placeholder, then a [pagination group](../wp-includes/blocks/query-pagination/block.json) of empty controls in one of the orders above. Example:

```html
<!-- wp:query-total {"displayType":"range-display"} /-->
<!-- wp:query /-->
<!-- wp:query-pagination {"paginationArrow":"arrow"} -->
<!-- wp:query-pagination-previous /-->
<!-- wp:query-pagination-numbers /-->
<!-- wp:query-pagination-next /-->
<!-- /wp:query-pagination -->
```

The display uses the site's posts-per-page setting and actual result set. Native public pages use `paged`, not an inner loop's `query-ID-page`. Only the effective search/type, archive or assigned page are carried into the generated links. No AJAX, PHP filters, custom control labels, arbitrary offsets, independent archive query or inherited CSS engine.

### Archive and search headings

In a **complete** native layout, use `{{archiveTitle}}` for category, tag, author, date, custom taxonomy or post type listings, or `{{archiveName}}` to omit the prefix. Use `{{searchTitle}}` to include the search term, or `{{searchHeading}}` to omit it. The heading defaults to H1; append a level, for example `{{archiveName:2}}`. One heading per context. A matching title replaces the default listing intro and its count. A non-matching title outputs nothing; the native intro remains on other listings. `{{archiveDescription}}` renders the current term description once as escaped text. It is empty for author, date, search and other non-term archives.

```html
{{header}}<main id="content">{{archiveTitle}}{{searchHeading}}{{archiveDescription}}{{content}}</main>{{footer}}
```

These are trusted structural choices, not string interpolation into attributes. The site editor and offline converter map self-closing [core/query-title](https://developer.wordpress.org/block-editor/reference-guides/core-blocks/#query-title) with `type:archive` or `type:search`, `level`, `showPrefix` and `showSearchTerm`, plus a standalone `core/term-description`. Unsupported title types require review. The title is bound to the actual public request, not a private query, post body or nested loop. Hiding a term in this heading does not remove the request URL, HTML document title or query results. This is not an implementation of PHP filters, every localized archive label, custom date formatting, rich term markup or visual block styles. A pre-existing package must be converted again to gain the new slots. Verify with `cargo test --test archive_headings --test template_hierarchy --test term_archives`.

### Template slots

Templates are restricted structural HTML; no executable tags, inline event handlers, forms, styles, remote embeds or template code. Unknown structural elements and attributes may be stripped. Use a `main` element with `id="content"` for accessibility. The following text slots are substituted once; never put them in HTML attributes:

| Slot | Result |
|---|---|
| `{{content}}` | Required **exactly once**, the server-rendered list or article, including applicable forms |
| `{{header}}`, `{{footer}}` | Site override → package part → built-in chrome |
| `{{sidebar}}` | Optional, once in a full layout only. Emits the [site-selected published pattern](WIDGETS.md#assign-a-primary-sidebar) followed by [active block widgets](WIDGETS.md#manage-native-block-widgets) in a localized `aside` or nothing. Use a shared `div.wpr-site-frame` around `main` and this slot for native responsive columns. |
| `{{searchForm}}` | A native GET form (`s`) with a localized label, submitted to the current site's root |
| `{{privacyPolicyLink}}` | Named public [privacy-policy page](OPERATIONS.md#privacy-policy-page), or empty. Also in the native footer. |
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

## Local starter patterns

Add optional `patterns` to the exported theme object in either TypeScript or JavaScript. See [Fieldnotes](../themes/examples/fieldnotes.ts) or [After Hours](../themes/examples/afterhours.js). For example:

```ts
patterns: [{
  slug: 'brief',
  title: 'Brief',
  blocks: [
    { type: 'heading', level: 2, text: 'What changed?' },
    { type: 'paragraph', text: 'Summarize the change in one sentence.' },
    { type: 'details', summary: 'How do I participate?', text: 'Use the contact form.', open: true },
    { type: 'button', text: 'Contact', href: '/contact/' },
    { type: 'search', label: 'Search', showLabel: false, placeholder: 'Find a story', ariaLabel: 'Stories' },
    { type: 'separator' }
  ]
}]
```

Only the active package contributes to the editor’s **Starter pattern** menu and authenticated block-patterns REST collection. Selecting **Insert copy** creates ordinary editable Gutenberg source, independent of that package. A named `wp:pattern` reference to `theme-slug/brief` resolves dynamically and becomes empty while the theme is inactive. No network directory or PHP registration hooks are consulted.

- Use distinct single-segment slugs following the theme slug rules. The `core` namespace is reserved. Up to 24 patterns, 1–32 blocks each, with at least one text-bearing block or image. The combined generated block markup must fit 96 KiB and the package still has its usual size limit.
- Titles (180 UTF-8 bytes), heading text (512 bytes; level 1–6), details summaries (512 bytes), and paragraph or details body text (2,048 bytes) are plain nonempty text. No control characters, angle/square brackets, or double-brace placeholders. Arbitrary HTML, bindings, dynamic data, callbacks and shortcodes are not accepted. The Rust renderer handles escaping and block serialization.
- A standalone `link` has `text` and `href`. A `button` has `text` and an optional `href`. Labels are plain text (512 bytes); destinations are origin-relative paths or fragments (512 bytes maximum, letters, digits, `-`, `_`, `.`, `~`, path separators and one optional fragment). No query strings, external origins or path traversal. On a subsite, include the site prefix in a path. A missing button destination or `#` is only a placeholder; replace it before publishing.
- A `search` entry produces a [core Search marker](../wp-includes/blocks/search/block.json), not saved form HTML. Optional `label`, `placeholder`, `buttonText` and `ariaLabel` are plain text up to 160 Unicode scalars each. `showLabel: false` leaves an accessible label. Use `tagName: 'search'` for a semantic landmark or the default `'form'` for the classic search role. A submit icon (`buttonUseIcon: true`) and hiding the submit button (`buttonPosition: 'no-button'`) are mutually exclusive. The renderer always sends `s` to the current site's root by GET. No arbitrary action, query fields, callbacks or markup are accepted.
- Each `details` entry becomes a standard Gutenberg Details block with an editable paragraph. The optional boolean `open` sets the initial state; it defaults to collapsed. There is no JavaScript dependency.
- [Offline conversion](THEME-CONVERSION.md) can opt into extracting a limited text subset and, separately, the local images described below. Review the report before using a converted package.

### Reviewed starter images

A TS or JS block can also declare `{ type: 'image', file: 'assets/images/view.webp', sha256: '…', alt: 'North shore' }`. Supply the full 64-digit lowercase SHA-256 of the original file. Alt text is plain text up to 512 UTF-8 bytes; use an empty string only for a decorative image. File names are single ASCII components under `assets/images/`, with JPEG, PNG, WebP or GIF content matching the extension. A package can reference up to 32 source files (10 MiB each, 32 MiB combined). They are not bundled, read at request time, or published on installation.

1. Review the files and usage rights before import. `theme review FILE` includes every source name, digest and alt value. For unresolved image-bearing patterns `content` is null, never a partial body.
2. On a local copy of the site, install the reviewed package. Set `WP_SITE` to the intended subsite if needed. Run `theme images SLUG SOURCE --author ADMIN_ID --dry-run` where SOURCE is the theme root. The CLI reads only regular files from this local inventory. It tests the real decoder and subsize pipeline in a transaction and rolls back. No external service is contacted.
3. Inspect `site`, `theme`, `revision`, `author`, `visibility`, `images`, and `new_attachments`. Only if those originals may be published, use `theme images SLUG SOURCE --author ADMIN_ID --apply PLAN_SHA256`. This publishes ordinary **public** Media Library attachments, even if the package is not active. It does not activate the package. The operator must have site filesystem and database access; the ID identifies the local administrator who will own those attachments, not a login credential.
4. The editor and named references show the whole starter only when every binding is public. Switching themes, rolling back or uninstalling a theme does not unpublish files or rewrite inserted post content. Manage those separately in Media. Same-slug identical inputs reuse attachments; hidden, replaced or deleted files are never recreated by replaying a plan. A deliberate removal requires manual review of the attachment or a revised source. Each occurrence keeps its own alt text. Images are re-encoded as in a regular upload; no guarantee of metadata or animation preservation.

## Trust boundary

**Install only trusted, reviewed packages.** Browser JS has same-origin privileges and can act with a logged-in visitor's authority. The format check checks structure and bounded inputs, not the behavior of JS or CSS. Installation is local CLI only; the administrator REST control activates known packages and does not accept code. The renderer never reads arbitrary paths from a theme, evaluates PHP, executes npm commands, or fetches external theme files. The browser CSP restricts scripts, styles, and API connections to the same origin. Use isolated sites for different trust domains, not path-based tenants on one origin.

## Test evidence

`tests/theme_parts.rs` covers part resolution, editor override/reset, scoped search and legacy/child conversion. `tests/themes.rs` exercises actual CLI package checks, installation, persisted activation, admin REST changes, SSR, CSS/JS retrieval and MIME types, unknown-path rejection, version rollback and safe fallback. `themes/test/sdk.test.mjs` rebuilds both shipped examples, compares the generated packages, and exercises their client hooks using a minimal DOM double. This is not a screenshot or an audit of third-party code.
