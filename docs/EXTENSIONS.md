# Native extensions v1: content, fields, taxonomies, blocks and shortcodes

This is a compatibility layer for the data contracts of [custom content types](https://developer.wordpress.org/rest-api/extending-the-rest-api/adding-rest-api-support-for-custom-content-types/), [registered meta](https://developer.wordpress.org/reference/functions/register_meta/), [post meta bindings](https://developer.wordpress.org/block-editor/reference-guides/block-api/block-bindings/) and selected [plugin management](https://developer.wordpress.org/rest-api/reference/plugins/) operations. It is **not** a runtime for PHP, a plugin ZIP installer, or a drop-in replacement for the hooks of arbitrary plugins.

## Try the bundled library

In a new test site (set `WP_DATA_DIR` and, for a subsite, `WP_SITE`), run from the checkout:

```text
wordpress-rust plugin install docs/examples/library.json
wordpress-rust plugin list
wordpress-rust plugin activate library
wordpress-rust serve
```

1. Log in as administrator or editor. Open **Genres** and create a term. **Books → Add new** opens the editor. Give the book a title and excerpt, enter an ISBN and year, select the genre and publish.
2. Open **View archive**, the single book and the genre link. The year and ISBN appear below the body. The score is editor-only. The configured recommendation flag is visible through REST but is not automatically printed.
3. Open `/wp-json/wp/v2/types/book`, `/wp-json/wp/v2/book?_embed=1` and `/wp-json/wp/v2/genre`. The native routes also support `/book/`, `/book/{slug}/`, `/book/feed/`, `/book/feed/atom/`, `/genre/{slug}/`, `/?post_type=book`, search and sitemap.
4. Under **Plugins**, deactivate **Library**. This removes the active routes, menu entries and registered fields, but does not delete the underlying posts, terms or metadata. Re-activate there, or use `wordpress-rust plugin activate library`. The reverse operation is `wordpress-rust plugin deactivate library`.

Administrators may list installed manifests with `GET /wp-json/wp/v2/plugins` and change `{"status":"active"}` or `{"status":"inactive"}` with `POST /wp-json/wp/v2/plugins/library`. Only a local operator can install a new manifest. Each site stores its own registry and records in SQLite. Review each manifest **before** activation: activating a type can expose published records and activating a public field can expose matching existing post metadata. Deactivation does not scrub data already copied into other content, logs or exports.

## Author a declarative plugin in TypeScript or JavaScript

JSON installation remains supported and needs no Node runtime. If you prefer types or JavaScript syntax, the [TypeScript sample](../themes/examples/library.plugin.ts) builds the same data as `docs/examples/library.json`. The [JavaScript sample](../themes/examples/notes.plugin.js) defines a standalone `[article_note label="Dispatch"]` shortcode. From the repository root, with Node 24.4+ and the pinned SDK dependency installed:

```text
cd themes
npm ci --ignore-scripts
node build-plugin.mjs examples/library.plugin.ts library.wpr-plugin.json
node build-plugin.mjs examples/notes.plugin.js notes.wpr-plugin.json
npm test
cd ..
wordpress-rust plugin install themes/library.wpr-plugin.json
wordpress-rust plugin list
wordpress-rust plugin activate library
```

Use a new output path in an existing directory. If you installed the JSON example above, do **not** install another copy. Review each generated manifest and back up your target site before installation. For local end-to-end tests, first `cargo build --locked` at the root, then `npm run test:conversion` in `themes`.

A file contains only `export const plugin = { ... };`. Use literals; no imports, functions, hooks, dynamic keys or extra statements. See the [type contract](../themes/plugin.d.ts). The compiler reads a local AST and type-checks canonical **data**, never imports the entry, and refuses to overwrite an existing output. It does not emit or execute a JavaScript bundle; unlike a browser theme, a plugin cannot install a client-side script. Rust validates registry rules, field visibility and collisions at installation. A type check alone does not prove installability or behavioral equivalence with a PHP plugin.

## Registration contract

See [library.json](examples/library.json). The file is JSON, ≤128 KiB. It declares `api_version: 1`, `id`, `name`, `version` and one or more of:

- `post_types`: map of slug → label. The slug (≤20 ASCII characters) is also the public archive prefix and the REST base. A type is non-hierarchical, publicly queryable for published content, writable by editors and administrators. The normal draft, publishing, scheduled publication, trash, revision, media, comment, password and working-copy paths apply.
- `taxonomies`: map of slug (≤32 characters) → `{label, types, hierarchical}`. Choose at least one of `post`, `page` and the same manifest's custom types. The hierarchical flag defaults to false. Use term IDs in the corresponding post property and filter by `?genre=2` or `?genre_exclude=2`. This is not a full WP_Tax_Query implementation.
- `blocks`: map of namespaced block name → [fixed dynamic text rule](#native-dynamic-blocks).
- `shortcodes`: map of standalone tag → [text replacement rule](#standalone-shortcodes). Calls only the fixed native renderer, not plugin callbacks.
- `fields`: map of type → field key (≤64 characters) → `{label, type, public, display}`. Single scalar values only: `string` (≤65536 bytes), `integer`, `number`, `boolean`. Fields default to editor-only; `display: true` requires `public: true` and adds an escaped definition list after the article body. Editor-only means authorized editors of that specific post, including its author where allowed. These fields are **not a secret store**. Raw values are retained in WXR. Omit a key to retain its value, use JSON `null` to clear it. Unregistered keys are rejected. Multi-valued keys from imports are retained offline and not reinterpreted. Changes to registered fields or taxonomy assignments are not yet versioned along with text.

IDs and slugs must start with a lowercase ASCII letter, followed by lowercase ASCII letters, digits, `-` or `_`. Internal prefixes, reserved routes and query keys are not available. The registry rejects overlapping definitions (including inactive ones), route collisions with existing posts/pages or static permalink prefixes, private field display and unrecognized configuration properties. It supports at most 32 manifests, 48 custom routes, 128 fields, 64 block types, 64 shortcode tags and 1 MiB of registry data per site. [Manual, reviewed replacements](#review-a-plugin-update) preserve the storage contract. There is no automatic update or removal. Back up and test in a separate copy before changing a schema.

## Review a plugin update

Use the local CLI with the intended `WP_DATA_DIR` and, for a subsite, `WP_SITE`. First inspect history and a proposal. Only a trusted, **local** declarative package is accepted. These commands neither fetch third-party updates nor run package code. Keep a separate verified backup; the built-in history is only one revision deep.

```text
wordpress-rust plugin history library
wordpress-rust plugin update library ./library-v2.wpr-plugin.json
wordpress-rust plugin update library ./library-v2.wpr-plugin.json --apply PLAN_SHA256
wordpress-rust plugin rollback library
wordpress-rust plugin rollback library --apply ROLLBACK_PLAN_SHA256
```

- Omit `--apply` (or use `--dry-run`) to print the proposed `from` and `to` declarations, current activation state and `plan_sha256`. Check the site, fields, block and shortcode behavior, especially changes to public output. Replace each uppercase placeholder above with the corresponding **plan** hash, not an individual revision hash. Files are decoded once; the hash covers normalized declarations, not whitespace or key order. A digest checks the reviewed content, not authorship. No post values are returned.
- Replace keeps the current activation state, including for inactive plugins. IDs, content-type slugs, taxonomy names, type bindings in order, hierarchy, field names, scalar types and publication/display flags must match. The version string is a label, not a trusted ordering. Labels and text-only block/shortcode declarations may change. No records, permissions, or field values are converted. A change to the storage or visibility contract needs a separate data migration, not this command.
- Applying a changed definition atomically retains the old manifest in that site's private options. A no-op leaves the history slot alone. A rollback swaps the previous and installed definitions; preview again to reverse it. Both operations re-check current registry contents, activation state, the previous revision and conflicts, including inactive registrations. If another extension now owns a released shortcode, resolve that conflict separately. Never edit the options directly. History travels with the native database backup, not a WXR export.
- `cargo test --locked --test plugin_releases` exercises reviewed replacement, source/registry changes, a restart, preserved public output and private data, rollback/redo, schema rejection and conflicting registrations.

## Native dynamic blocks

A [dynamic block](https://developer.wordpress.org/block-editor/getting-started/fundamentals/static-dynamic-rendering/) can keep just its attributes or save static HTML as a fallback. The bundled `library` TypeScript example declares `library/book-number` for Books and `library/source` for Posts. The plain JavaScript example declares `notes/article-label` for Posts. Build and activate the manifest above. In the native editor's source mode choose **Extension block → Insert block** (rechecks the registration before changing the draft, never saves automatically). For explicit attributes or a saved fallback, use raw source:

```html
<!-- wp:library/book-number {"label":"Shelf"} /-->
<!-- wp:library/book-number --><p>See printed catalogue.</p><!-- /wp:library/book-number -->
```

With ISBN `ABC` the first renders as `<div class="wp-block-library-book-number">Shelf: ABC</div>` and the second shows `ISBN: ABC`. When the registration is inactive or data is missing, the self-closing block produces nothing and the second keeps its saved paragraph. Reactivating can restore dynamic rendering without changing the stored source or a WXR export. This does **not** load a PHP callback, a third-party editor script or arbitrary block JavaScript.

- The registration name must be `plugin-id/block-slug`. Use lowercase ASCII letters, digits and single internal hyphens, beginning with a letter. Core and internal namespaces are reserved. Declare `title`, `post_type`, `template` and optional `attributes` (string defaults only). See [the sample](examples/library.json). Text rules and per-value limits below apply: `{{title}}`, `{{attr:label}}` and a same-manifest public `{{meta:key}}`. No direct database queries, HTML, callbacks, assets or expressions. Defaults apply to omitted attributes only. Unknown or non-string attributes, mismatched types and nested child blocks keep the saved fallback. The shared renderer budget includes dynamic blocks, queries and references.
- In a Query Loop the binding resolves against the current row. Access to the record and its public fields is checked at render time. Rendered values are escaped; replacement text is not re-evaluated as shortcodes.
- Contributors and above can inspect `GET /wp-json/wp/v2/block-types`, `.../block-types/library` and `.../block-types/library/book-number`. The per-type `wpr_blocks` list is only included for editors of that content type. Preview via `POST .../block-renderer/library/book-number` with `{"post_id":12,"attributes":{"label":"Shelf"}}` using an **existing editable** Book ID; GET with `post_id=12&attributes%5Blabel%5D=Shelf` also works. Preview does not post changes. Missing required values and incompatible attributes are explicit errors here, not fallback HTML.
- Before importing a WXR or SQL export, use [`plugin-inventory ... --check-blocks MANIFEST.json`](PLUGIN-INVENTORY.md#check-a-block-contract) to measure namespaced block coverage without installing anything.
- These are native source-mode controls, not a full Gutenberg visual third-party block editor. Existing block names work only when the local author supplies an equivalent, compatible definition and migrates the associated public fields. Review a copy in isolation, never activate imported executable plugins.

## Standalone shortcodes

An administrator can install a reviewed data definition for an existing shortcode spelling, **without** loading the old plugin. For example, the bundled Library manifest uses:

```json
{
  "shortcodes": {
    "book_isbn": {
      "post_type": "book",
      "attributes": { "label": "ISBN" },
      "template": "{{attr:label}}: {{meta:isbn}}"
    }
  }
}
```

For a published `book` with `isbn` set to `001-002`, `[book_isbn]` renders **ISBN: 001-002**. `[book_isbn LABEL='品番' /]` renders **品番: 001-002**. `[[book_isbn]]` keeps literal examples intact. The raw editor source and WXR retain the original shortcode. The same manifest must be independently reviewed, installed and activated on each destination. When porting a tag, verify its values and output against the reference site; matching a spelling alone does not reproduce plugin logic.

- An extension may target `post`, `page` or its own declared type. Use a lower-case ASCII tag or attribute identifier (letters, digits and underscores; start with a letter, ≤40 bytes). Core media and embed tags, internal prefixes and duplicate registrations are reserved. Only standalone forms are mapped. Paired tags in one text node remain literal. No nested shortcode language, callbacks, positional parameters or automatic lookup by ID.
- `template` is plain text, not HTML or code. Use `{{title}}`, `{{attr:label}}` with a declared default or `{{meta:isbn}}` for a single **public**, typed meta value from the same definition and record. No private keys, dynamic field names, cross-site reads or functions. Missing, incompatible or duplicate meta rows, unsupported attributes and inactive registrations leave the original source visible as sanitized text. Never author secrets in shortcodes.
- Matched tags are replaced with an escaped `span.wpr-shortcode.wpr-shortcode-TAG`. The renderer does not rescan interpolated text as shortcodes. It skips well-formed code samples, comments and HTML tags; a Query Loop uses its current row. The general sanitizer and normal publication and password checks still apply.
- Limits: 64 matching calls per rendered article, 12 named attributes and 12 placeholders per rule, 256 bytes per attribute, 1,024 bytes per template, 8 KiB per substituted value, 16 KiB per replacement. Excess calls and unsupported values are left as text. This is intentionally not WordPress's complete [Shortcode API](https://developer.wordpress.org/apis/shortcode/) or arbitrary [registered handlers](https://developer.wordpress.org/reference/functions/add_shortcode/). See [pinned core](../wp-includes/shortcodes.php) and `cargo test --locked --offline --test extension_shortcodes --test extensions`.

### Native block bindings

A binding reads a field in the **current post**, including individual Query Loop rows. In source mode:

```html
<!-- wp:paragraph {"metadata":{"bindings":{"content":{"source":"core/post-meta","args":{"key":"year"}}}}} -->
<p>Edition not specified</p>
<!-- /wp:paragraph -->
<!-- wp:button {"metadata":{"bindings":{"url":{"source":"core/post-data","args":{"field":"link"}}}}} -->
<div class="wp-block-button"><a class="wp-block-button__link" href="/">Read this entry</a></div>
<!-- /wp:button -->
```

- [Supported sources](https://developer.wordpress.org/block-editor/reference-guides/block-api/block-bindings/): `core/post-meta` only for one explicitly registered **public** scalar `args.key`; `core/post-data` for `args.field` = `date`, `modified` or `link` (legacy `args.key` accepted). An unchanged or earlier modification timestamp produces no modified date. The stored raw block is untouched. Missing values preserve the sanitized saved fallback. Bound text is escaped and cannot run shortcodes.
- [Attribute subset](https://developer.wordpress.org/reference/functions/get_block_bindings_supported_attributes/): paragraph, heading and list-item `content`; post-date `datetime`; button `text`, `url` and `linkTarget` for anchors; image `id`, `url`, `alt`, `title` and `caption`. A valid bound image ID takes precedence over a URL. IDs select only public local images. On imported entries, metadata image IDs refer to the **original source** and must have a matching import map. Unresolved IDs cannot silently select a same-numbered, unrelated local item; use a URL instead for a new local target on an imported post.
- Navigation link/submenu URL bindings use the block's own ID. `core/post-data` links require a published, unprotected target and `core/term-data` links require a registered taxonomy. These IDs participate in WXR remapping. Other term contexts, arbitrary source callbacks, icon data and PHP filters are not implemented.
- `core/pattern-overrides` supports named [synced pattern instances](BLOCK-EDITOR.md#per-instance-pattern-text-and-assets) with explicit field bindings and `__default`. Overrides are scoped to one placement and do not confer access to hidden metadata.
- Image and button projection keeps plain text and selected attributes from **one** saved fragment up to 64 KiB; nested blocks or multiple anchors/images keep their saved fallback. Styles and rich text are not replicated. Standard sanitizer link policy applies rather than user-defined `rel`; only `_blank` requests a new tab. Remote media URLs must use HTTPS. No server-side URL fetching or executable plugin code. Always review third-party images before publishing.
- `cargo test --test block_bindings --test extensions` checks REST and public rendering, typed fields, local images, date formatting, query rows, navigation, visibility changes and migration ID collisions.

### Moving existing data

Install and activate the **reviewed** manifest on a disposable destination **before** running WXR or SQL-dump import if you intend to preserve an existing public type. Dry-run, inspect the import report and verify the resulting public fields. An unrecognized type is imported as private; later activation does not republish it. WXR round-trips custom terms, post records and metadata, not registration code or the native registry. The CLI does not contact a plugin directory, run build commands or evaluate PHP/JavaScript.

`cargo test --test extensions` verifies CLI registration, permissions, persistent activation, REST schemas, filtering and embeds, public pages/feeds, typed fields, native bindings, protected content, WXR round-trip and deactivation against disposable sites.
