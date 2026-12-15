# Gutenberg block editor and native rendering

The original [WordPress 7.2](https://github.com/WordPress/WordPress/tree/7.2) browser packages and React are loaded only when a signed-in contributor or higher chooses **Visual editor** on a post or page. The server is Rust, not a PHP proxy. `build.rs` bundles a fixed list of original JS and CSS from the checked-in distribution, resolves the optional math format module to a local resource and includes the block metadata JSON. No network download or PHP execution is part of that packaging step.

## Local exercise

1. Install an empty test site, start `serve`, log in as the test administrator and select **New post**.
2. Give it a title. Choose **Visual editor**, type a paragraph and use **+ Heading**, **+ List**, **+ Quote**, **+ Code** or **+ Rule**. Authors can also select a recent library image using **+ Image**. Click a block for the native formatting toolbar. **Edit source** shows the standard `<!-- wp:paragraph -->` style boundaries.
3. Choose Published in the local fixture, save, reopen, and check the preview. From an unsigned browser confirm that the published post renders, and that unpublished drafts do not.
4. For imported classic HTML or unsupported block types, use the source editor. The visual editor refuses these instead of replacing them with an empty document. Keep a backup: Gutenberg may normalize markup on subsequent edits.

## Scope

- The integration uses [BlockEditorProvider and BlockList](https://developer.wordpress.org/block-editor/reference-guides/packages/packages-block-editor/) and the official block library, not the entire wp-admin post editing application. It permits a subset of core blocks. The block canvas does not have core's complete settings, media picker, template editing, plugin integration, translations, or full undo and autosave UI.
- Editor CSP allows inline **styles** for React and positioning, not inline scripts or eval. The editor bundles need a contributor session. The editor fetch adapter permits only read requests below this site's REST root; the administration application saves via the normal authentication, role and nonce checks.
- The [block types endpoint](https://developer.wordpress.org/rest-api/reference/block-types/) exposes the bundled metadata at `/wp-json/wp/v2/block-types` and `.../block-types/core/paragraph`. Metadata is **not** a promise that every block has a native runtime. `is_dynamic` indicates a native dynamic handler, not an upstream PHP callback. The authenticated `block-renderer/core/{kind}` route accepts a POST JSON object with `attributes` and optional editable `post_id`, or simple GET attributes in bracket notation.
- Public pages, feeds and REST `content.rendered` sanitize the output. The native parser shares the theme importer's comment parser. Static markup is retained where the HTML allowlist permits it. Dynamic support includes reference patterns and navigation, site title/tagline, post fields, recent posts and comments, page/category/tag/archive lists, plus basic query, post-template and no-results layouts. Queries use published data only. Reference cycles, work, nesting and expanded size are bounded. Unsupported dynamic blocks with no stored HTML have no output. Unknown saved markup and malformed boundaries fall back to sanitized HTML; the original `content.raw` remains available in edit context.
- No PHP filters, arbitrary dynamic plugins, external RSS downloads, complete query pagination, style engine, all CSS classes, per-block attribute parity, or arbitrary shortcode handling. Published content should be visually checked before migration.

`cargo test --test blocks` covers the editor asset boundary, official metadata, preview endpoints, static fallback, nested collections, privacy and cycle handling. Manual Chrome verification used a disposable loopback site, Japanese paragraph, separator, save, mode switches, public rendering and logout.
