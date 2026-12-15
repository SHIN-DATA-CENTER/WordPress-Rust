# Native extensions v1: typed content, taxonomy and fields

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

## Registration contract

See [library.json](examples/library.json). The file is JSON, ≤128 KiB. It declares `api_version: 1`, `id`, `name`, `version` and one or more of:

- `post_types`: map of slug → label. The slug (≤20 ASCII characters) is also the public archive prefix and the REST base. A type is non-hierarchical, publicly queryable for published content, writable by editors and administrators. The normal draft, publishing, scheduled publication, trash, revision, media, comment, password and working-copy paths apply.
- `taxonomies`: map of slug (≤32 characters) → `{label, types, hierarchical}`. Choose at least one of `post`, `page` and the same manifest's custom types. The hierarchical flag defaults to false. Use term IDs in the corresponding post property and filter by `?genre=2` or `?genre_exclude=2`. This is not a full WP_Tax_Query implementation.
- `fields`: map of type → field key (≤64 characters) → `{label, type, public, display}`. Single scalar values only: `string` (≤65536 bytes), `integer`, `number`, `boolean`. Fields default to editor-only; `display: true` requires `public: true` and adds an escaped definition list after the article body. Editor-only means authorized editors of that specific post, including its author where allowed. These fields are **not a secret store**. Raw values are retained in WXR. Omit a key to retain its value, use JSON `null` to clear it. Unregistered keys are rejected. Multi-valued keys from imports are retained offline and not reinterpreted. Changes to registered fields or taxonomy assignments are not yet versioned along with text.

IDs and slugs must start with a lowercase ASCII letter, followed by lowercase ASCII letters, digits, `-` or `_`. Internal prefixes, reserved routes and query keys are not available. The registry rejects overlapping definitions (including inactive ones), route collisions with existing posts/pages or static permalink prefixes, private field display and unrecognized configuration properties. It supports at most 32 manifests, 48 custom routes, 128 fields and 1 MiB of registry data per site. There is no automatic update or removal operation. Back up and test a migration in a separate copy before changing a schema.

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
