# Site editor and stored WordPress designs

**Site editor** (`/wp-admin/site-editor.php`) is an administrator-only, source-oriented editor. It is not the upstream full visual editor. It edits per-site, per-theme customizations in SQLite. Neither the installed TypeScript/JavaScript package nor the upstream WordPress files change. Switching themes selects a different set of customizations; switching back restores them. Back up before editing and review the public result on a test site.

## Templates and parts

1. Choose **Front page**, **Single post**, **Header**, **Footer**, or another template.
2. Edit the source. **Check layout** validates and shows the normalized structural markup without saving or running code. This is not a pixel preview.
3. **Save changes** takes effect immediately. Use **View site** to review public content. **Reset to theme** removes only the selected customization. A revision can restore a previous value. Up to 12 previous edits per item are retained; optimistic version checks prevent stale saves.

Each full layout must contain exactly one `{{content}}`. A part must contain none. Supported [native theme slots](THEMES.md) in a template include `{{header}}`, `{{footer}}`, `{{navigation}}`, `{{searchForm}}`, `{{loginOut}}`, `{{siteTitle}}`, `{{siteDescription}}`, `{{siteLink}}`, `{{siteLogo}}`, `{{siteLogoImage}}`, `{{pageTitle}}` and `{{year}}`. Reset uses the active package's optional `parts.header`/`parts.footer` before falling back to built-in chrome. Header or footer slots **inside a saved editor override** resolve to the built-in fragments, never to recursive user edits. A package that does not reference a header or footer will not automatically use that part. Structural HTML is sanitized. Scripts, style tags, arbitrary forms, PHP, arbitrary CSS and slots inside tag attributes are not part of the language. 64 KiB per layout.

```html
{{header}}<main id="content"><p>Newsroom</p>{{content}}</main>{{footer}}
```

A limited block source is also accepted, **instead of** native slots:

```html
<!-- wp:template-part {"slug":"header"} /-->
<!-- wp:group --><main id="content">
<!-- wp:heading --><h2>Newsroom</h2><!-- /wp:heading -->
<!-- wp:query /--></main><!-- /wp:group -->
<!-- wp:template-part {"slug":"footer"} /-->
```

Block mode supports structural groups/columns and basic saved text, lists, separators, quotes, spacers and details; site title, [site logo](OPERATIONS.md#site-logo-and-icon) with optional home link, tagline, a basic login/out link, a self-closing search block without a custom query (native labels and site-scoped target), [typed query titles and an escaped term description](THEMES.md#archive-and-search-headings), default navigation, header/footer references, a single self-closing query or post-content placeholder. The placeholder means the complete Rust-rendered list/article, not a second WP_Query or a naked PHP content filter. Unknown dynamic blocks and complex queries require manual review or the [offline theme converter](THEME-CONVERSION.md). Block-specific styling and saved inline attributes are not fully preserved.

The template picker has 16 choices plus the two shared parts. **Privacy policy** (`privacy-policy`) is used only for the designated unprotected page. A posts index or a more specific front-page layout still wins. **Front page** is the site root, **Posts page** is the blog index, and **All singular content** is the shared fallback for posts and pages. Category, tag, taxonomy, author and date archives can have different layouts. An explicit site override takes priority over its corresponding package layout, but not over more specific templates. See [the full fallback table](THEMES.md#template-hierarchy), including the older package behavior. A themed missing page keeps HTTP 404; REST errors remain JSON.

### Private working copies

On a template or part, **Save private copy** keeps a validated working draft without changing the public layout, active package or revision history. **Load private copy** retrieves your own saved source for review; it is not automatic. **Discard private copy** deletes only that working copy after confirmation, not the editor text. If another tab replaces it, refresh rather than overwrite it. A later published change or a different installed package revision marks it stale. Compare it to the current layout before loading, review the candidate, then explicitly save a new private copy to rebase. Publishing the reviewed source consumes the matching draft and saves the layout in a single transaction.

One working copy per administrator, theme and template key is kept as private user metadata in that site's database. Other editors cannot access the route, and another administrator cannot select the owner's working copy through it. The server operator and anyone with a database backup can still read the source. A role change can make a retained working copy inaccessible. This is not encryption, real-time collaborative editing, a timed browser autosave, conflict merging or a private copy of global styles. Interrupted and invalid drafts that cannot pass the template compiler are **not saved**. Keep your original until a save is acknowledged.

## Global styles

The form writes a constrained subset of theme.json-style values. Use six-digit hex colors for background, text and link text, and pixel sizes for type (12–32), content (320–1800) and wide containers (480–2400). Content width must not exceed wide width. Blank fields revert to theme defaults. Rust generates the styles at `/assets/site-style.css` under the site's path. Theme selectors can still affect appearance. There is no remote asset fetch, arbitrary CSS parser or inline JavaScript. Global style revisions and resets are independent of template revisions.

## Importing saved edits

A theme directory and a site's saved overrides are two different sources. Convert and install the trusted theme package first if needed. The [WXR](MIGRATION.md) and [offline SQL](MYSQL-IMPORT.md) importers store `wp_template`, `wp_template_part` and `wp_global_styles` records privately; `design_records_private` is a subset of `unsupported_types_private`. The native registry is never activated from a dump.

Go to **Site editor → Imported designs**. Review the source theme, target and normalized output. Compatible entries require a separate explicit action for each target. Only an originally published, unprotected record can be applied. Other records, unsupported template identifiers, unsupported blocks and styles outside the typed subset stay private. This includes older imports lacking the new source markers; for those, re-run the import on a fresh test site or manually prepare the source. Applying one override does not publish or modify the source record. Review before applying, especially if the destination theme differs. A private SQLite backup includes overrides and history; WXR is not a complete native design backup.

## Transfer design

To copy **published customizations** between two native sites, open **Site editor → Migration → Transfer design** as an administrator. Download the active theme's overrides, review the file locally, then select it at the destination. Inspect every replacement, incoming source and normalized result. Only **Publish reviewed changes** writes the proposed changes. Use the same trusted build of the same theme on both sites. For a built-in theme, use matching server versions too: the built-in marker identifies the v1 contract, not a hash of the server.

- The UTF-8 `.wpr-design.json` contains the active theme slug, revision, and saved template, part and global style **sources**. It is not a full theme package, backup or [WordPress export ZIP](https://developer.wordpress.org/reference/classes/wp_rest_edit_site_export_controller/). It contains no package JS/CSS, editor drafts, revision history, site records, usernames, navigation menus, widgets or media. Saved markup may itself contain names, comments, links or site-specific text, including text not visible in the rendered page. Inspect it before sharing. URLs and content references are **not** remapped. Keep licensing notices and attribution with any transferred source.
- Downloading does not change either site. Only entries present in the file change at the destination: missing entries do **not** reset existing overrides. Included global styles replace that customization together, not individual colors. Private working copies are retained and may become stale. Take a backup for full rollback; individual changes use the normal revision history. Reset newly added overrides to return to the package defaults. Identical imports make no new revisions.
- Native REST: admin-only `GET /wp-json/wp/v2/site-design-imports/transfer` returns the exact UTF-8 `file` string, `file_sha256`, `count`, `theme` and `revision`. Save the string verbatim rather than the response object. To review, POST `{"source":"…exact file contents…"}` to the same path on the destination. Inspect `entries` (action, version, previous, source, normalized), `changes` and file digest. POST the same source plus body property `"apply":"<plan_sha256>"` **only after review**. The optimistic digest covers the file bytes, theme build, operator, target database and URL, and previous values/versions of the included keys. It is not a signature or permission grant. A changed input or stale review requires a new review. All included changes commit together.
- Limit 3 MiB, 1–18 unique keys for import, 64 KiB each, v1 only. No attachments, archives, remote resources, code execution or automatic activation. Transfer validates the exact saved source using the regular editor and the narrow native style subset. Empty exports cannot be published.
- `cargo test --test design_transfer` and `node --test tests/admin-design.test.mjs` exercise independent disposable sites, permissions, rollback, preview/apply and a simulated file picker. They are not a browser fidelity test.

### Download a block theme ZIP

**Site editor → Migration → Transfer design → Download block theme ZIP** is a one-way projection, not the native JSON above and **not a backup**. The same action is available to site administrators at `GET /wp-json/wp-block-editor/v1/export` using the normal REST credentials. HEAD returns matching attachment headers and no body; OPTIONS is metadata. Do not request JSON field selection, embedding, JSONP or envelopes for a binary response.

- The archive uses the prefix `wpr-<active-slug>/`. It includes `style.css` with a generated theme header, `theme.json` v3 with validated native global style overrides, 16 resolved standard templates, two parts, attribution and a review manifest. It never reads files from a supplied path. No ZIP upload, unpacking, PHP, shell hooks or remote calls.
- Inspect `NOTICE.txt`, the visible text and `wpr-export.json` before sharing. The report names dropped slots, pagination and result totals moved inside the inherited query, materialized fallbacks and counts of omitted package features. A damaged active package, template or style blocks the whole export. Files are static UTF-8, stored with CRC32, at most 1 MiB per entry and 4 MiB total. The source theme notice is retained where provided.
- The exported views use core block markers for the site identity, navigation, login, search, archive headings, lists, pagination and singular content. Freeform structural HTML is not a full Gutenberg layout. List cards use linked titles and excerpts. The current reading mode decides the front-page template; recheck it on the target site. The receiving site supplies all actual posts, users, menu items, site identity and media.
- Excludes theme scripts, package CSS, fonts, images, sidebars, custom template assignments, starter patterns, protected editor copies, revisions and all plugin behavior. Rebuild these deliberately. This is not a visual match, an upstream installation test or a way to run a PHP theme.
- `cargo test --test rest_theme_export` covers authority, transport, live-state selection, switching, invalid data and custom attribution. After `cargo build --locked`, run `node --test tests/theme-export-acceptance.test.mjs tests/admin-design.test.mjs` on Node 24.4+ to independently validate ZIP records, CRCs and block shape using the shipped 7.2 JS parser and to simulate browser download behavior. No browser session or user account is used.

## API and tests

The names follow the WordPress [templates](https://developer.wordpress.org/rest-api/reference/wp_templates/), [template parts](https://developer.wordpress.org/rest-api/reference/wp_template_parts/) and [global styles](https://developer.wordpress.org/rest-api/reference/wp_global_styles/) resources. This is a subset, not a schema-identical implementation.

- `GET /wp-json/wp/v2/templates` or `template-parts`. Item IDs are `{active-theme}//{slug}`. Update the item with `POST` containing `content` and its current `version`, or use `/preview` to check only. Reset via `DELETE ?force=true&version=N`. Only the fixed built-in views and header/footer parts are supported.
- `GET /wp-json/wp/v2/global-styles/themes/{active-theme}` returns a native numeric ID. Send an object of `styles` or `settings` plus `version` to `global-styles/{id}`. Use JSON null for an individual property or `reset:true` for the whole override.
- Append `/revisions` to list prior versions, `/revisions/{revision}` to inspect one, or `/revisions/{revision}/restore` to restore one with a POST containing the current version. Deleting a single **template or part** revision requires `DELETE .../revisions/{revision}?force=true`. It removes that historical value permanently, not the current layout. Style history remains read-only except for explicit restore.
- Templates and parts: `GET .../autosaves` and `GET .../autosaves/{id}` read the operator's working copy. `POST .../autosaves` accepts `content`, the published `version`, `autosave_id` (zero for none) and optional `wpr_theme_revision` copied from the active item. Changed source gets a fresh ID, unchanged saves return the existing one. `wpr_stale` marks an outdated base. Only after reviewing the current version can `wpr_rebase:true` and the current guards replace a stale copy. Publish with the same guards and matching `autosave_id` on the item, not on the autosaves path. Legacy writes without a copy ID retain private drafts. `DELETE .../autosaves/{id}?force=true` discards the operator's private source (native extension).
- Route discovery and boundaries: [REST notes](REST.md#site-design-discovery). Use `cargo test --test design_working --test site_editor` plus `node --test tests/admin-design.test.mjs` for the isolated Rust HTTP and simulated form tests. There is no actual browser or visual layout test in these checks.
- `GET /wp-json/wp/v2/site-design-imports` is a native review queue. GET one ID to see a normalized preview. POST that item's `target_theme`, `target`, `source_digest` and `version` only after review. These tokens bind the update to the reviewed source and destination.
- `cargo test --test site_editor` exercises permission checks, template validation, theme isolation, revision conflicts, stylesheet generation, reboot persistence, public HTTP rendering and a synthetic offline SQL migration.
