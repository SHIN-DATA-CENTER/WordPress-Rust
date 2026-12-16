# Gutenberg block editor and native rendering

The original [WordPress 7.2](https://github.com/WordPress/WordPress/tree/7.2) browser packages and React are loaded only when a signed-in contributor or higher chooses **Visual editor** on a post, page or synchronized pattern. The server is Rust, not a PHP proxy. `build.rs` bundles a fixed list of original JS and CSS from the checked-in distribution, resolves the optional math format module to a local resource and includes the block metadata JSON. No network download or PHP execution is part of that packaging step.

[Date blocks, archives and calendars](OPERATIONS.md#timezones-and-publication-dates) honor the site timezone. The editor displays the publishing timezone explicitly; scheduling is not tied to the browser’s local time.

[Author and article blocks](AUTHOR-BLOCKS.md) cover public bylines, local initials, previous/next links and approved discussion counts. [Bulk list edits](BULK-ADMIN.md) keep separately saved working copies intact.

## Editor language

The native post, page, pattern and menu form follows the signed-in user's language override, then the site language. With Japanese selected, the shell supplies the editor's own message catalog. Block-list commands, status and conflict feedback, revision comparison, visibility, working copies, insertion, media selection and supported footnote controls use the same locale. The bundled Gutenberg canvas stays marked as English; this does not ship upstream language packs, translate raw REST errors or change the text or metadata in your documents. A missing entry falls back to the English source.

`admin_locale` checks the HTTP catalog and switching back to English. `admin-shortcuts.test.mjs` checks native commands, literal labels, form values and cancellation in a simulated document. Real assistive-technology and browser evaluation is still required.

## Edit one part of a mixed document

Choose **Browse blocks** to list named blocks, including nested and unfamiliar ones, in source order. **Select in source** highlights that block's delimiters and content. **Edit this block visually** opens the supported, valid selection in isolation. You can update a paragraph next to an unsupported plugin block without asking Gutenberg to reserialize the plugin's content. Only the selected range changes. **Save** and working-copy recovery still apply to the whole document.

**List label** changes only the editor-facing `metadata.name` on a registered core block. Choose **Apply label** or press Enter in the field; clear it and apply to reset. These operations update the source buffer; they do not save or publish. Labels are single-line plain text (128 UTF-16 units). Editing an already named block does not round unknown JSON numbers or reserialize neighboring fields. The relevant raw attribute object must be unambiguous and at most 65,536 UTF-16 units. The editor conservatively disables rename in content-only and bound contexts, for unknown owners, and where pinned `supports.renaming` disallows it. Pattern bindings can use names as keys; edit those relationships deliberately in source, not via a list label. Reference: the pinned `BlockRenameModal` and `useBlockRename` in [block-editor.js](../wp-includes/js/dist/block-editor.js), and `serializeAttributes` in [blocks.js](../wp-includes/js/dist/blocks.js).

**Move up** and **Move down** swap two adjacent, recognized content siblings in the list. The selection follows the moved block. A move keeps each entire subtree together, preserves the whitespace between siblings and marks the form as edited. It does not publish or save. Save deliberately and review the public layout, especially when moving columns or buttons. You can also select a block and inspect it in source mode.

**Duplicate** inserts an exact copy immediately after the selected block and keeps its subtree together. **Remove** asks before removing the source range. Neither command automatically publishes or deliberately saves a post. They preserve surrounding whitespace and unknown siblings. **Undo list edit** restores the source and selection from the last label, move, duplicate, removal, insertion or type switch. It is a single buffer, not a revision store: unrelated changes, manual edits, switching posts and explicit saves can invalidate it. Normal autosave behavior still applies.

Count changes are narrower than moves. They require recognized content and unlocked containers throughout the selection. Named metadata, references, bindings, document IDs, raw anchors, unsupported children and insert-only templates all require source review. The final block among siblings cannot be removed through this control. The editor checks both the pinned parser and the 4 MiB UTF-8 source / 4,096-node limits before cloning. File, image and other attachment references are not cloned into separate media resources. The tests exercise confirmed and cancelled removals, stale undo, nested groups, ordered lists and eight additional HTTP save/restart drills with opaque neighbors.

**Insert before** / **Insert after** add one plain line (up to 2,048 UTF-16 units) as a paragraph or heading H1–H6. In a list, only a new list item can be inserted next to another item. Press Enter outside IME composition to insert after the selection. Pasted markup is escaped as text. Insertion is disabled for ambiguous selections, unknown or constrained contexts and identity, binding or template-lock conflicts. Clear or insert pending text before saving; otherwise the form asks before discarding that line. A pending line is not part of an autosaved draft.

**Switch type** changes only a plain saved paragraph or heading. It preserves the encoded text without decoding or re-escaping it. Rich inline markup, custom attributes, inconsistent heading levels and named or bound blocks require the visual or source editor instead. The save shapes are based on the pinned [core block library](../wp-includes/js/dist/block-library.js). The process test compares five inserted or transformed shapes in public HTML and REST using separate synthetic loopback copies. It does not certify browser validation or support all Gutenberg transforms.

**Edit text** replaces a single plain line in a paragraph, heading, list item,
code, preformatted or verse block. It also edits the label of a plain button
inside Buttons (no href or a simple site-local path), the summary of a Details
block with one plain paragraph, and an existing citation in a Quote with
one plain paragraph or a Pullquote with a simple text paragraph. For these
four shapes only the designated text changes; it never rewrites the link,
quoted text, or enclosed paragraph. The saved wrappers, block label,
delimiters, other blocks and surrounding whitespace stay intact. The input is text,
not HTML. The original line is decoded once for editing; unrecognized entities,
multiple lines, rich markup, complex attributes and locked or bound contexts
stay in the visual or source editor. Cancel and unchanged text leave the source
byte-for-byte intact. The same 2,048-unit limit and one-step outline undo apply.
Save explicitly to keep the edit.

Both positions must be unlocked. A move cannot cross a parent, classic HTML, a comment, an opaque sibling or a contextual template. The list handles content containers and fixed child pairs (columns, buttons, list items and gallery images); it is not a general drag-and-drop implementation. A move lock or inherited all/content-only template lock disables the operation. An insert-only lock still allows moves. This intentionally conservative UI follows the [block locking model](https://developer.wordpress.org/block-editor/how-to-guides/curating-the-editor-experience/block-locking/); source editing remains available to authorized writers. Locks are not access control.

The Node parser test uses 18 synthetic documents spanning all 115 names in the 7.2 distribution, including nested layouts, bindings, references, legacy blocks and a custom neighbor. It edits a control paragraph, then compares the unedited syntax trees with the pinned parser. The REST test saves and revises every document, reopens after a server restart and restores the original drafts verbatim. Neither proves that every block validates in Gutenberg, renders identically to WordPress or can be edited visually. The move UI is exercised with a simulated form, not a browser or assistive technology. Run `node --test tests/block-focus.test.mjs tests/admin-shortcuts.test.mjs` and `cargo test --test block_focus`.

The additional `node --test tests/outline-acceptance.mjs` check uses the same fixtures as 115 separate draft documents, one focused edit per core type. It changes 108 labels using the pinned registration flags; the seven non-renamable types (`block`, `freeform`, `missing`, `navigation`, `navigation-link`, `pattern` and `template-part`) use explicit source edits. The fixture uses a minimal registry backed by real `block.json`, the pinned 7.2 syntax parser, the actual outline operations, and an isolated loopback Rust server. Every edited document goes through autosave, deliberate save, anonymous denial, process restart, reopen/reparse and revision restoration. The test publishes **separate, temporary loopback clones**, never the working drafts, and checks public HTML and REST using 18 sets of shared document markers for all 115 edits, plus fifteen outline clones (five inserted/transformed and ten line replacements). It checks the named-marker and no-teaser boundaries, page two, native equations, menu disclosures, anonymous comment form placement and unknown block fallback. These are not 115 independent visual comparisons. The test does not execute a browser editor, visit media links, render every frontend state or compare to a live PHP server. Use Node ≥24.4 and a debug binary, or select another binary with `WPR_BIN`.

For nested edits keep the same block type and a single root. Use source mode to remove a selection, change its parent or edit an unsupported type. Reload the list after source edits. This workflow requires well-formed boundaries matching the pinned WordPress parser (maximum 4,096 blocks, 64 levels); it never repairs ambiguous input automatically. Source offsets refer to the textarea value after normal browser newline handling, not the bytes of an imported file.

### Review before publishing

**Browse blocks** requests the 115 core names and native-renderer flags from this site's authenticated REST catalog. It sends no draft text, attributes or private metadata for this check. A **Review** prefix and count flag names outside the current registry or active post-type extensions, unsupported components, missing ancestor context and an unavailable catalog. Select an entry for its explanation. This does not rewrite the source, save, contact a feed or execute code. A missing catalog does not prevent source editing.

This is a name and ancestry check, not a visual preview or guarantee. It cannot tell whether an individual combination of attributes, data, shortcodes, media or references can render. Some children use their parent renderer, saved HTML is filtered, and supported dynamic handlers may legitimately output nothing. In particular, an external RSS client, legacy PHP widgets, the editor's missing-block placeholder and theme template parts are not hydrated as article blocks. Use a preview and inspect stored source before publishing.

## Search and insert existing library images

While editing a post, page, supported custom type or synced pattern as an author with the relevant edit rights, open **Find library images**. Press **Search images** with no terms to browse all public images, twelve per page. The picker only uses the current site's [Media collection](https://developer.wordpress.org/rest-api/reference/media/), never an external image service. Search terms stay outside the post data. New file uploads remain on **Media**.

- **Insert image** adds an unlinked, full-size `core/image` at the end, with the current library alt text. It does not split a paragraph at the caret. Review the alt text before publishing.
- **Add to gallery** keeps up to 24 choices, including selections on other pages of results. Remove and re-add to change their order. **Insert gallery** requires two or more images; it uses `core/gallery` with nested `core/image` blocks. A changed original URL, a removed item or missing public media stops the insertion rather than adding an incomplete gallery.
- **Set featured image** is separate from inserting a block. On a post or page the selected ID stays in the side panel even outside the latest 100 pictures. An unrelated save preserves it; choose **None** to remove it. Synced patterns have no such field.
- Save the post to persist your changes. The gallery selection itself is temporary. Text-only working copies do not store a pending featured-image choice.

Source mode writes the pinned 7.2 [image](../wp-includes/blocks/image/block.json) and [gallery](../wp-includes/blocks/gallery/block.json) comment shapes. In visual mode the picker dispatches through the mounted editor instead of directly replacing its hidden source buffer. The Node tests use the upstream serialization parser and a simulated provider, not a real-browser visual comparison. This is not the complete WordPress media modal, crop UI, caption editor or reorder-by-drag interface.

## Saved equations

A [WordPress Math block](https://wordpress.org/documentation/article/math-block/) uses the formula inside its saved HTML, not a server-side TeX callback. In 7.2 the [block metadata](../wp-includes/blocks/math/block.json) locates the editable TeX annotation inside that MathML. Source and revisions keep it, even when the displayed equation is simplified.

Here is a standalone example for **Source**:

```html
<!-- wp:math -->
<div class="wp-block-math"><math display="block"><semantics><mfrac><mi>a</mi><mi>b</mi></mfrac><annotation encoding="application/x-tex">\frac{a}{b}</annotation></semantics></math></div>
<!-- /wp:math -->
```

On public pages, synced content and in REST, Rust reconstructs a subset of [presentation MathML](https://www.w3.org/TR/mathml-core/): text/number/operator tokens, rows, roots, fractions, over/under and sub/superscripts, and simple tables. Only a normal variant on an identifier is retained from element attributes. Output does not include source styles, custom markup, links or arbitrary annotations. The generated formula does not undergo shortcode or smiley replacement. This does **not** enable arbitrary MathML in HTML blocks.

The parser is limited to 64 KiB, 1,024 XML nodes, 32 presentation levels and 128 KiB reconstructed content per equation. Formulas with just a TeX annotation, or unsupported presentation with a recognized annotation, fall back to escaped TeX (also supports the older `latex` attribute). Otherwise regular sanitized inner HTML is the fallback and may show nothing. Review the saved source if a formula is missing. No server-side TeX evaluation, general inline-math processing, visual equation authoring, exact typography or browser rendering comparison is implied. See `tests/math_blocks.rs`.

## Core icons

In the post, page or pattern editor use **Choose an icon**. Search an English name, e.g. `arrow`, or a keyword like `email`. Leave it blank to see the whole public set. Add an accessible label for an informative icon, or leave it empty for decoration. Select an icon to append it to the source buffer. No save or publish is triggered by the picker. The icon preview loads only bundled public thumbnails from the current site. The picker does not trust SVG content from search results.

A pinned icon selected by name works in a post, synced pattern and the authenticated `block-renderer/core/icon` preview. In **Source** use e.g.:

```html
<!-- wp:icon {"icon":"core/arrow-down","ariaLabel":"Next section","rotation":90,"align":"center","style":{"dimensions":{"width":"32px"}}} /-->
```

Only the 91 public entries from the [7.2 manifest](../wp-includes/assets/icon-library-manifest.php) are compiled, with labels, keywords and the corresponding [WordPress SVG artwork](../wp-includes/images/icon-library/). The build checks a pinned digest of the manifest and selected SVGs. No PHP execution or runtime upload trust is involved. The [private editor catalog](REST.md#icon-library) is separate from arbitrary SVG input, which is not enabled.

Native output supports labels (decorative by default), left/center/right placement, horizontal and vertical flips, integer degrees and square widths from 1px to 512px. It uses SVG presentation attributes and a group transform instead of user CSS. Unknown and private names render nothing. The source stays editable. No custom SVG, remote library, full style engine/background/border support, localization of the stock labels or browser-tested Gutenberg picker is implied.

## Page Break and More

Migrated posts and pages can use classic `<!--nextpage-->`, `<!--more Read the rest-->` and `<!--noteaser-->` markers or the corresponding serialized [Page Break](https://wordpress.org/documentation/article/page-break-block/) and [More](https://wordpress.org/documentation/article/more-block/) blocks. In the source editor:

```html
<!-- wp:paragraph --><p>A short introduction.</p><!-- /wp:paragraph -->
<!-- wp:more {"customText":"Read the dispatch"} --><!--more Read the dispatch--><!-- /wp:more -->
<!-- wp:paragraph --><p>First section.</p><!-- /wp:paragraph -->
<!-- wp:nextpage --><!--nextpage--><!-- /wp:nextpage -->
<!-- wp:paragraph --><p>Second section.</p><!-- /wp:paragraph -->
```

- A supplied excerpt wins. Otherwise the generated summary uses the first page up to the first More marker, with the usual length limit. Archive links use the marker's plain-text label, if present, and a `#more-ID` fragment. `noTeaser` hides the lead from the full first page, not from the archive.
- The public singular route renders just the requested page with article navigation, independently of archive `paged` and Query Loop `query-N-page`. Page 2 uses `/story/2/`, a plain link like `/?p=123&page=2`, or `/page/2/` for a pretty static homepage. A real numeric child page keeps its URL; use `?page=2` for the parent's second page.
- A direct Page Break or More block inside a top-level `core/post-content` wrapper can now span sections: the public view removes only that outer delimiter pair before splitting. This follows the pinned [Page Break parent declaration](../wp-includes/blocks/nextpage/block.json). Optional editor labels on the wrapper and on each break are accepted. The raw source is untouched. This does not make a template's reference to the current post recursively display itself.
- Otherwise separate complete top-level sections. Breaking in the middle of an HTML element, shortcode or block tree can trigger the normal sanitized fallback. Up to 100 pages are linked; larger input stays together rather than dropping the remainder. No source rewrite occurs. The REST raw field, complete rendered representation and full feed are not split into separate requests. Password protection still guards the post as a whole.

Reference: [content boundaries](https://developer.wordpress.org/reference/functions/get_the_content/) and [page navigation](https://developer.wordpress.org/reference/functions/wp_link_pages/). Exercise these paths with `cargo test --test post_sections`.

## Page lists, categories and tag clouds

```html
<!-- wp:page-list {"parentPageID":12} /-->
<!-- wp:categories {"showHierarchy":true,"showPostCounts":true} /-->
<!-- wp:categories {"taxonomy":"genre","displayAsDropdown":true,"label":"Find books"} /-->
<!-- wp:tag-cloud {"numberOfTags":20,"showTagCounts":true} /-->
```

- **Page list** follows the pinned 7.2 `wp-includes/blocks/page-list.php` hierarchy and sibling sort (`menu_order`, title, then ID for ties). A positive `parentPageID` lists descendants only. With no parent, start at the top. Links honor the selected permalink format. Standalone content highlights the current page; navigation uses the existing expandable submenu controls. Only published, unprotected chains are eligible. A missing parent mapping during WXR import is disabled with `-1`, not expanded to the whole site. Work is bounded to 100 pages and 12 levels, not an unrestricted site map.
- **[Categories](https://developer.wordpress.org/reference/functions/wp_list_categories/)** lists the first 100 eligible terms by name. `showHierarchy` keeps empty ancestors of populated children. Counts are direct, not descendant totals. `showOnlyTopLevel` selects roots and `showEmpty` includes unused terms. Hierarchy is limited to 12 levels; terms without a visible parent in this selection are not moved to the root.
- **Selectors** use local GET forms, no JavaScript, an optional literal `label` and an accessible name even when `showLabel:false`. The fields are `category_name`, `tag`, or `taxonomy` plus `term` for a [registered taxonomy](EXTENSIONS.md). Use `?taxonomy=genre&term=epic` or add `&feed=rss2`; inactive or unknown taxonomies do not silently render categories. The selector does not infer or preselect a term from the surrounding archive.
- **[Tag cloud](https://developer.wordpress.org/reference/functions/wp_tag_cloud/)** takes 1–100 terms with the most directly assigned published posts and displays them alphabetically (default 45, taxonomy `post_tag`). `showTagCounts` adds direct counts. Sizes use a logarithmic scale with predeclared CSS classes, not arbitrary inline styles. Positive `pt` or `px` endpoints are rounded to the 8–32pt scale; other units fall back to 8pt and 22pt. This is not pixel-identical to PHP themes.
- `cargo test --test public_lists` exercises saved blocks, admin previews, public routes, registrations, visibility changes, import ID collisions and feeds. The runtime does not call PHP.

## Terms Query

A [Terms Query block](https://wordpress.org/documentation/article/terms-query-block/)
inside an article or a pattern renders one `core/term-template` card per category,
tag, or active registered taxonomy term. The surrounding post or Query Loop
row stays in scope. A template can contain a linked `core/term-name` (paragraph
or heading levels 1–6), `core/term-description` (plain text), and
`core/term-count` with round, square, curly, angle, or no brackets. Counts
refer to published articles, not drafts. Names link to local term archives.

The selection follows the [pinned 7.2 template](../wp-includes/blocks/term-template.php)
where applicable: `termQuery.taxonomy` defaults to `category`, `hideEmpty` to
true, `showNested` to false, and `perPage` to 10. Sort by name, ID, slug, count,
description or term group, ascending or descending. A non-empty `include`
preserves the chosen order (even children) and removes duplicates. WXR import
translates those IDs; an unresolved selection never expands to all terms.

Each query is bounded to 100 terms (also for an unlimited request) and the
existing block render budget. No nested Terms Query, archive inheritance,
pagination UI, PHP filters, exact block styling or remote term lookups. Empty
and unknown selections omit the query rather than inventing placeholders.
Run `cargo test --test terms_query` to exercise public rendering and an actual
export/import round trip with colliding IDs.

## Footnotes

In source view, put the caret after the text to annotate, then open
**Footnotes → Add footnote at caret**. It creates the reference and an
editable note, and appends a list block if absent. Use HTTPS or localhost
for browser UUID generation. Add references in reading order after existing
references and before the list. Existing notes appear as editable fields.
**Remove last footnote** only removes one matching standard reference after
confirmation; a custom or duplicated reference is left intact. The empty
list block can be reused. Preview, revision comparison, autosave and recovery
include these notes. Do not use the visual editor for custom footnote markup.

The native renderer recognizes `<!-- wp:footnotes /-->`, the 7.2 editor's
`<sup class="fn" data-fn="…"><a href="#…" id="…-link">1</a></sup>` reference,
and a [single string of post metadata](https://developer.wordpress.org/reference/functions/register_block_core_footnotes_post_meta/)
called `footnotes`. The editor uses version-4 UUIDs. A minimal REST write to
a post or page with a matching reference and list block looks like:

```json
{"meta":{"footnotes":"[{\"id\":\"f3cdf9e9-9c55-471f-98c5-582b74278be8\",\"content\":\"A <strong>source</strong>.\"}]"}}
```

Supply the current `version` when changing a saved item. Omit the key to
preserve existing notes. An explicit `null`, empty string or `"[]"` clears
them. At most 128 unique pairs and 64 KiB encoded per article are accepted.
Notes accept a conservative inline HTML subset in public output. They never
execute shortcodes. Only UUID-shaped footnote targets and return anchors
survive as IDs. The list appears once per article per block render. Public
REST metadata requires a real list block; only editors see the raw string.
Password-protected content stays locked. A field explicitly claimed by an
installed extension, including an inactive one, keeps the extension's own
visibility and does not become a core note list.

Ambiguous duplicate rows, other ID schemes, malformed metadata or extra fields
are retained by content import but omitted as core notes; reconcile the source
before editing this field. WXR carries the existing metadata, not revision
history. SQL import can also associate valid, unique revision metadata by its
source revision ID. Revision and autosave writes preserve the pair with the
article text; restoring a pre-upgrade snapshot without note data leaves
current notes intact. This follows the [revision metadata model](https://developer.wordpress.org/reference/functions/wp_save_revisioned_meta_fields/)
without claiming a complete visual footnote toolbar or automatic renumbering.
Run `cargo test --test footnotes` and
`node --test tests/admin-shortcuts.test.mjs`.

## Breadcrumbs and reading time

The singular content renderer supplies a [Breadcrumbs block](https://wordpress.org/documentation/article/breadcrumbs-block/)
with home/current visibility, front page opt-in, and a text separator (32
characters maximum, never CSS). Pages use their public ancestors; posts
include the configured posts page, then the first assigned category and its
ancestors, or a tag. Active custom types can use their own archive and
taxonomies. `prefersTaxonomy` selects registered terms on a page that has a
taxonomy. Draft, protected and missing parent page trails are omitted. This
is not an archive, search, paging or 404 template breadcrumb engine.

[Time to Read](https://wordpress.org/documentation/article/time-to-read-block/)
uses the [7.2 block source](../wp-includes/blocks/post-time-to-read.php):
`displayMode` is `time` or `words`; `averageReadingSpeed` defaults to 189 per
minute, and `displayAsRange` defaults to true. English counts words; this
runtime's Japanese setting counts non-space Unicode scalar values. This is
an estimate, not an accessibility or language comprehension score. HTML,
block comments, punctuation and entities follow the corresponding counting
mode. A split article counts its rendered source segment. Query Loop cards
load the full published unprotected body once per ID on demand, not a
4096-character excerpt; the per-render scan budget is 16 MiB. No external
language service or recursive shortcode expansion is used. Run
`cargo test --test article_context` for examples.

## Archives

```html
<!-- wp:archives {"type":"weekly","showPostCounts":true} /-->
<!-- wp:archives {"type":"monthly","displayAsDropdown":true,"showLabel":false} /-->
```

- [Archives](https://wordpress.org/documentation/article/archives-block/) lists site-local periods newest first: `yearly`, `monthly` (default), `weekly`, or `daily`. Limit: 120 nonempty periods. Counts reflect published posts, not pages, drafts or private entries. Dates and totals can include a public password-protected article; its body remains protected.
- [Post archives](https://developer.wordpress.org/reference/functions/wp_get_archives/) also accept `postbypost` (newest first) and `alpha` (SQLite case-insensitive title order, not a language collation). These are capped at 100 public, unprotected posts and do not show counts. Post links follow this site's permalink structure.
- `displayAsDropdown` emits an ordinary site-local GET form with a submit button, not an auto-redirect. `showLabel:false` visually hides just the heading and retains the accessible name. The selected field is a date, an article ID or a numeric week key, never a destination URL. Source HTML cannot inject a form. There is no inline script or external request.
- English and Japanese headings use the site's language. [Calendar archive URLs, week numbering and feed examples](OPERATIONS.md#timezones-and-publication-dates). `cargo test --test archives` exercises the authenticated block preview, article rendering, plain and pretty archive URLs, RSS/Atom, DST transitions and public visibility.

## Search and login/out

Article content, synced blocks and the authenticated block-renderer endpoint recognize two more dynamic blocks. The source editor preserves their original comments; this does not enable every visual block editor control.

```html
<!-- wp:search {"label":"Find a page","placeholder":"Title or keyword","query":{"post_type":"page"}} /-->
<!-- wp:loginout {"redirectToCurrent":true} /-->
```

- [Search](https://developer.wordpress.org/reference/functions/render_block_core_search/) sends `s` by GET to **this** site's home, including a subsite prefix. It supports plain-text label, placeholder and button text, a visually hidden label, a no-button option and an icon button. `query.post_type` may narrow results to a registered public type. Other parameters, remote actions, custom markup, overlay behavior and arbitrary CSS are not copied. User-authored forms are still stripped. A one-render placeholder lets only a server-built form survive final HTML filtering.
- [Login/out](https://developer.wordpress.org/reference/functions/render_block_core_loginout/) uses a local account link with Japanese or English text. Interactive sessions receive the logout confirmation link. Unlike PHP, `displayLoginAsForm` still links to the dedicated sign-in page. No passwords or logout nonces are put in article markup. In posts, `redirectToCurrent` returns to the enclosing published item (site-local ID, checked again at submission), not to an arbitrary URL or query string. Logging out still requires confirmation and the session nonce.
- [Theme slots](THEMES.md#shared-parts) `{{searchForm}}` and `{{loginOut}}` provide the basic forms of these controls without custom attributes or return targets. See `cargo test --test interactive_blocks` for publishing, rendering, search, sign-in/out and subsite cases.

## Paginated query loops

On a post or page, save this source to display two public posts at a time:

```html
<!-- wp:query {"queryId":7,"query":{"postType":"post","perPage":2,"orderBy":"date","order":"desc","inherit":false}} -->
<!-- wp:query-total {"displayType":"range-display"} /-->
<!-- wp:post-template --><!-- wp:post-title {"isLink":true} /--><!-- /wp:post-template -->
<!-- wp:query-no-results --><p>No posts found.</p><!-- /wp:query-no-results -->
<!-- wp:query-pagination {"paginationArrow":"arrow"} -->
<!-- wp:query-pagination-previous /--><!-- wp:query-pagination-numbers /--><!-- wp:query-pagination-next /-->
<!-- /wp:query-pagination --><!-- /wp:query -->
```

- Assign distinct nonnegative numeric `queryId` values to independent loops. The [7.2 page key](../wp-includes/blocks/query-pagination-next.php) is `query-7-page` here, or `query-page` without an ID. Links use the local permalink and keep only recognized page selections (up to 32, page numbers 1–1,000,000); other request data is not copied. Synced patterns can contain loops.
- Native controls render English/Japanese labels, arrows, numbered links with current-page indicators, totals, ranges and no-results branches. Navigation requests a full document; no enhanced JS pagination. Feeds and REST content always render the first page.
- `perPage` is limited to 1–20 and `offset` to 0–100,000. Supported fields include `pages`, selected orderings, search, sticky-only/excluded, author lists, current/excluded IDs, page parents, post formats and registered taxonomy include/exclude terms. Counts and results omit nonpublic and password-protected rows.
- In an independent post query, omitted or empty `sticky` promotes pinned posts on the first unfiltered page. `"ignore"` keeps normal ordering, `"only"` requires pinned posts, and `"exclude"` removes them. [Promotion](REST.md#sticky-post-order) keeps explicit exclusions, never adds password-protected rows and never expands beyond 20 rows. A positive offset or later page keeps ordinary order.
- `inherit:true` in this singular content path refers to the current public post. This is not a complete archive template context or a general WP_Query interpreter. The theme converter and site editor support a separate structural subset.

Run `cargo test --test query_loop` for request isolation, pagination, filtering, localization, synced references and WXR ID remapping.

### Article cards in lists and single-post layouts

For `core/post-excerpt`, a nonempty manual excerpt takes precedence; otherwise the text before the article's More divider is used. Word boundaries (or characters for Japanese), entity decoding, the 1–500 unit length range, visible ellipsis and optional inline or separate read-more link are handled natively. Lists can also display linked post titles, category/tag/registered term links with a prefix, separator and suffix, and localized read-more links. Link text is plain text. The target may be `_blank`; the HTML sanitizer controls relationships. The ordinary REST excerpt field and the Latest Posts excerpt use their own existing policies.

`core/post-featured-image` supports links and standard local thumbnail, medium, medium_large, large and full variants. Missing sizes fall back to the approved original. With `useFirstImageFromPost`, the first supported unbound Image block with a local ID can stand in for an unavailable feature. This does not scrape HTML, visit a remote URL or follow nested references. Every attachment must still pass public visibility checks, even in a preview. A protected loop row cannot supply fallback text or imagery. Expanded sources are read under a per-render 16 MiB budget. CSS dimensions, overlays, remote fallback images and arbitrary custom sizes are not reproduced.

`core/query-title` supports the `post-type` title in an article or a Query Loop, with a level, text alignment and an optional prefix. An article does not supply the global archive or search request used by the corresponding template titles in WordPress. Those titles remain empty in the singular renderer. These tests check HTML structure, privacy and persisted source, not pixel parity. Run `cargo test --test article_cards --test query_loop --test latest_blocks`.

## Keyboard save

With focus inside the editor form, **Ctrl+S** (Windows/Linux) or **Command+S** (macOS) runs the regular **Save** action, not **Save working copy**. This updates an already published item immediately. If you changed visibility, the publication date or password protection, the shortcut instead focuses **Save** for explicit review. An untouched form, held key or save already in progress does not submit again. Shortcuts do not override composition or keys handled by a block.

Run `node --test tests/admin-shortcuts.test.mjs` for dependency-free checks of the admin script with simulated form events and REST responses. To check in a browser, edit a draft and use the shortcut, then select Published and use it again: the Save button should receive focus without publishing.

## Previewing unsaved text

**Preview text ↗** opens a separate tab for the current title, content, excerpt, supported footnotes and selected template. It works before the first save and for saved posts, pages and active public content types. **View saved ↗** opens the stored item, which may differ. The preview uses the active layout, Rust block renderer and local styles. Existing categories, featured media, byline and other metadata stay as stored; unsaved changes to those fields, passwords, visibility and publication time are never included. The posts-index page is an archive, so previewing its page text is refused. Patterns and navigation use their own editors.

Unlike [the upstream draft/autosave workflow](https://developer.wordpress.org/reference/functions/post_preview/), this native preview does not create, overwrite, publish or restore a working copy. The form submits `POST /wp-admin/post-preview.php` with the editor session nonce, `post_type`, `id` and `version` (both zero on a new item) and the text fields. An optional `footnotes` JSON string overrides only the preview note list when the post type advertises `wpr_footnotes`. There is no shareable preview URL. A stale version returns 409. Save your local text elsewhere before reloading a conflict. A signed-in editor may pass `page` to test a later page break; public navigation links point at saved content, not this transient view.

The response disallows caching, scripts, connections, external images, form actions and indexing. Theme JavaScript and interactive forms are intentionally unavailable. Use an isolated test site with synthetic data to verify trusted browser behavior separately. Close the preview tab when finished; unsaved text can still be visible on your own screen.

## Recovery, revisions and concurrent tabs

Save a draft once to start server-backed working copies. The editor checks for changes to the title, content and excerpt every 30 seconds; **Save working copy** triggers the same operation now. It does not submit passwords, visibility, media, taxonomy, or schedule changes, and does not publish. If a copy is already present, recover it into the editor or discard it explicitly before the next save. Recovery is not publication. Select **Compare** to inspect the raw revision beside your editor, or **Restore** to apply it immediately (including to a published article).

The [revisions and autosaves endpoints](https://developer.wordpress.org/rest-api/reference/post-revisions/) scope working copies to the current user. Each user has at most one per item. This API adds optional optimistic checks: pass the current post `version` and your `autosave_id` (zero for no copy) on autosave and article writes. A conflict returns 409; save a separate local copy of your text before reloading. On a successful post save with those checks, the matching working copy is deleted in the same transaction. Other people's drafts are untouched. Legacy clients omitting `autosave_id` do not delete the copy on save.

### Encrypted local copy

Use **Encrypted local copy** below the form to take an explicit snapshot of editor text, including before the first save or after a connection error. This is an extra native recovery path, not WordPress browser storage. Once the editor is open, preparing, comparing and applying a file uses no network. Normal server autosaves may continue independently until you apply a copy.

1. Use a unique passphrase (12–256 characters, not your site login). Repeat it, prepare the copy, then follow **Download encrypted copy**. The file is `private-draft.wprd`. Verify the download and keep the passphrase separately; there is no reset. **Only** title, body, supported footnotes and excerpt are copied. Finish any unsent block input first. Settings, access passwords, schedules, referenced media and metadata are not backed up. Do not use this as a site backup.
2. Reopen the same site address, account, content type and item. For a first draft with no ID, use a new item of the same type. Resolve any existing server working copy; if the server reported a conflict, first download the current text and reload. Enter the passphrase once, choose your own file, then **Compare with editor**. Checking a file is local and never renders its HTML. Clear or close the panel to dismiss sensitive previews and invalidate any prepared download link.
3. Compare each changed field. Newer text may exist even if the versions match. Body and footnotes travel together. Nothing is selected by default. Check only the groups to replace and confirm. The reviewed data stays in the source editor. Automatic working copies and keyboard save pause until you explicitly choose **Save working copy** (if available) or **Save**. Check publication status and other fields first. The normal server permissions, version and working-copy checks still apply.

No automatic disk writes, browser database, plaintext alternative or cloud storage. A private file is still sensitive: weak passphrases, shared devices, active scripts with editor access or lost passphrases can compromise recovery. This does not prove who authored a file. Use only trusted code and files. File limit 8 MiB; standard UTF-8 limits on fields and footnotes also apply. Keep the original source if a copy is refused. Requires a secure Web Crypto context (HTTPS or trusted localhost). [Web Crypto](https://www.w3.org/TR/webcrypto/) envelope `WPRD1`: fresh 16-byte salt and 12-byte IV, PBKDF2-HMAC-SHA256 with 600,000 iterations, non-extractable AES-256-GCM key, 128-bit tag. Authenticated context includes format, origin and site path, account ID, collection, item ID (0 for new), and whether editable notes are supported. The data format is not a WordPress interchange format.

The synthetic checks run the shipped scripts with Web Crypto, simulated controls and a disposable loopback Rust service. They are **not** a browser, accessibility or password-manager compatibility assessment. An integration must separately check device download prompts, locale, keyboard and mobile behavior.

## Site-local RSS blocks

The [WordPress RSS block](https://wordpress.org/documentation/article/rss-block/) can point at an article feed served by this site. For example:

```html
<!-- wp:rss {"feedURL":"/category/trail/feed/","displayDate":true,"displayAuthor":true,"displayExcerpt":true,"excerptLength":18,"itemsToShow":5} /-->
```

Use a root-relative path (including the site's `/sites/<name>` prefix on a network), or its exact canonical absolute URL. RSS, Atom and RDF article feeds use the same anonymous query, page boundaries and public links as the native feed endpoint. This includes categories, tags, dates, authors, search and public registered types supported there. Neither a personal session nor a post password grants access. The block reads bounded post previews, **not** recursively rendered feed bodies. Excerpts are approximate for very long entries. List/grid, 2–6 columns, dates, author names, 1–20 items, 1–500 excerpt words (characters in Japanese), and new-tab links are supported. The site link policy controls `rel`.

No outbound requests, browser fetches, WordPress.org services or background jobs are added. External URLs (including an old archive hostname), comments feeds, non-feed URLs and empty results display no items. Update migrated URLs after reviewing the destination. **Browse blocks** flags RSS for review. Each render considers up to eight RSS blocks in source order, including invalid sources. Check `tests/rss_block.rs` against `tests/syndication.rs`; this does not reproduce PHP's remote feed reader or caching.

## Recent article and discussion blocks

[Latest Posts](https://wordpress.org/documentation/article/latest-posts-block/) uses the site's public post list, category IDs, `selectedAuthor`, order and `postsToShow` (1–100). Choose `displayAuthor`, `displayPostDate`, `displayFeaturedImage` and `displayPostContent` individually. In source mode:

```html
<!-- wp:latest-posts {"postsToShow":4,"displayAuthor":true,"displayPostDate":true,"displayPostContent":true,"excerptLength":25,"displayFeaturedImage":true,"featuredImageSizeSlug":"medium","addLinkToFeaturedImage":true,"layout":{"type":"grid","columnCount":2}} /-->
<!-- wp:latest-comments {"commentsToShow":3,"displayContent":"excerpt","displayDate":true,"displayAvatar":false} /-->
```

- The list supports `layout.type`/`columnCount` and older `postLayout`/`columns` grids (1–6). Responsive breakpoints are fixed by the built-in CSS, not arbitrary inline styles. The image uses an existing public thumbnail, medium, medium_large, large or full variant. If unavailable, it falls back to the original. Width/height are upper bounds retaining the rendition's aspect ratio. Use `featuredImageAlign` of `left`, `center` or `right`.
- `displayPostContentRadio` defaults to `excerpt`. Explicit excerpts take priority. Automatic plain-text excerpts use the first section before a More/page break, 1–500 words (characters for Japanese). List projections are bounded to 4,096 content characters and 2,048 excerpt characters. `full_post` renders the actual article through the native block renderer, not the short preview. It does not re-expand the current article or another full article within a row. Work, nesting and total output budgets continue to apply.
- [Latest Comments](https://wordpress.org/documentation/article/latest-comments-block/) supports `displayContent` of `none`, `excerpt` (default; 20 words or Japanese characters), or `full` (sanitized markup; shortcodes remain literal). Historic `displayExcerpt` takes priority when present. Up to 100 approved discussion items appear with localized dates, article permalinks and optional public author links. Avatars use local initials, never remote lookups. Unapproved comments, plugin-specific notes, nonpublic and password-protected content stay out of both lists. No address hashes or email fields are rendered.
- The editor's native preview endpoint, public pages and stored source all follow these policies. WXR import maps selected categories/authors and never turns an unmapped selection into an unrestricted list. Run `cargo test --test latest_blocks --test post_access` using isolated data.

## Article discussion blocks

Use these blocks in a post or page's own content, including ordinary Groups. For example:

```html
<!-- wp:comments {"tagName":"section"} -->
<!-- wp:comments-title {"level":3,"showPostTitle":false} /-->
<!-- wp:comment-template /-->
<!-- wp:comments-pagination /-->
<!-- wp:post-comments-form /-->
<!-- /wp:comments -->
```

- The native [thread and paging rules](COMMENT-THREADS.md) still apply. Only approved on-page comments enter the list; the localized title counts all eligible approved comments, hides with a count of zero, and supports `level` 1–6, `textAlign`, `showPostTitle` and `showCommentsCount`. The title is also available as a text-only block preview for public unprotected posts.
- Component order within a Comments container or as individual blocks is honored. Missing list, previous/next navigation or form parts use the trailing native fallback. Repeated parts render once, even across a More marker. The group supports `div`, `section` and `aside`; an empty group renders all native parts. Within it, recognized layout wrappers are explored up to eight levels and sixteen components. Arbitrary inner HTML, custom individual-comment templates and numeric pagination layouts are **not** interpreted. Comment rows use the native author, timestamp, body and permitted reply links, not PHP walkers.
- Only the public singular response can place an interactive discussion. Nested Query Loop and synced-pattern references never place another post's form. Editor HTML, REST rendered content, feed items, preview fragments and administrative block rendering never receive the native reply form, login state or its nonce through these blocks. Saved content and WXR source remain unchanged. A migrated theme template outside the post body continues to use its existing native article layout.
- References: [Comments](https://developer.wordpress.org/reference/functions/render_block_core_comments/), [Comments Title](https://developer.wordpress.org/reference/functions/render_block_core_comments_title/) and [Post Comments Form](https://developer.wordpress.org/reference/functions/render_block_core_post_comments_form/). Run `cargo test --test comment_blocks`.

## Playlists and social links

The pinned [Playlist](../wp-includes/blocks/playlist/block.json) and [Playlist Track](../wp-includes/blocks/playlist-track/block.json) shapes can be edited in source mode. A track requires `src` pointing at an original, public, unprotected local audio or video attachment. When an ID is supplied it must match the file. Content migration remaps known source track IDs and URLs, including local artwork. Stale, missing, mismatched, private and external media are omitted rather than substituted. Keep the source and original uploads together during migration; URLs are not downloaded.

Native controls work without JavaScript. Up to 64 tracks can share a list. Stored order, title, artist, duration, caption, artwork and list visibility are supported. The compact variant uses a disclosure so the controls remain reachable. A small self-hosted script pauses other tracks in the same list and can advance to the next visible track after a user starts playback. Playback depends on browser support; no waveform, album view, remote streaming or upstream Interactivity API.

Social links use their stored HTTP(S) destinations as anchors and always show accessible text. A label wins over the service name. The group’s `openInNewTab` is respected; arbitrary HTML, original service icons, plugin-provided services, custom rel values and upstream colors are not executed or reproduced. The public sanitizer still applies. The native social group requires server handling to pass the parent context; its dynamic metadata describes this implementation.

## Tabs

The pinned 7.2 `core/tabs` group reads saved `core/tab-list` button text and `core/tab-panels` → `core/tab-panel` bodies. Source labels (when the list is empty), the active index, nested content, and a short list label work. Missing or extra children and incompatible label counts keep the ordinary sanitized source. At most 32 panels per group. The generated markup is also useful without browser scripts: each panel is a native disclosure, and the selected one opens initially.

Only public layouts that use the group request the same-origin enhancement `/assets/public-tabs.js`. It preserves the rendered panel nodes, adds tablist/tabpanel associations and roving focus, supports Left/Right including RTL, Home/End and native button activation. No inline scripts, raw HTML attributes or third-party interactivity callbacks are executed. Text labels do not preserve formatting. No general Interactivity API, URL hash routing, arbitrary saved anchors, or visual tab rearranging is implied. Run `cargo test --test public_tabs` and `node --test tests/public-tabs.test.mjs` (the actual reference parser plus a DOM fixture, not a device or assistive-technology run).

## Accordion and Details

The [Accordion block](https://wordpress.org/documentation/article/accordion-block/) is supported in saved source. Each valid item renders as a native HTML `details` element with a `summary` and the panel's nested blocks. Keyboard controls work without client scripts. A heading's displayed text comes from the saved toggle title; its level defaults to 3 and respects the group or heading setting (1–6). `openByDefault` is applied on first render. With `autoclose`, same-group items share an HTML `name`, so browsers supporting [exclusive disclosures](https://html.spec.whatwg.org/multipage/interactive-elements.html#the-details-element) close the previous item; only the first default-open item starts expanded.

Standard Gutenberg Details markup retains `open`. The [theme converter](THEME-CONVERSION.md) can map simple, independent FAQ questions and single-paragraph answers into editable Details blocks. The native renderer does not reproduce custom toggle icons, animation, heading inline styles, arbitrary synchronized names, upstream image priority or every Interactivity API directive. Unsupported groups (including more than 32 items or malformed headings) retain sanitized saved content instead of dropping the panel. In the full accordion case edit the structured source, not the isolated visual subset.

Run `cargo test --test accordion --test theme_starters`.

## Patterns and navigation

Editors and administrators can use **Patterns** to publish a synchronized block (`wp_block`). On a post or page choose it in **Synced pattern** and press **Insert**. The source will reference the pattern ID; updates to its published content appear wherever it is referenced. Unsupported dynamic references remain in source mode.

### Synced or independent

In **Patterns**, choose **Pattern behavior**. A **Synced** pattern or one using **Synced with overrides** is inserted by reference. **Unsynced** patterns are offered separately in the **Unsynced pattern** chooser. Inserting a copy appends the current raw blocks to the unsaved editor source. Later source edits, a switch between modes or deletion do not change that copy. Previously inserted references remain references. The editor rechecks publication and mode before insertion. Up to 100 recently published local patterns are offered here.

For the [WordPress 7.2 block controller](../wp-includes/rest-api/endpoints/class-wp-rest-blocks-controller.php) convention, read `wp_pattern_sync_status` at the top level of `/wp-json/wp/v2/blocks`. Post `{"meta":{"wp_pattern_sync_status":"unsynced"}}` or use `"partial"` for synchronized overrides. Set the metadata value to JSON null to return to ordinary synchronization (an empty string on read). Only editors and administrators have access. WXR and SQL preserve the field as post metadata. Unknown or duplicate imported values remain untouched, return a null status with `wpr_pattern_sync_unavailable` in edit context, and keep that pattern out of both choosers. Working copies and revision restores do not replace this setting. The native response retains its own rendered fields; this is not an identical copy of every upstream controller property.

### Exchange standalone pattern JSON

The [core pattern manager](https://wordpress.org/documentation/article/site-editor-patterns/) and the [bundled WordPress 7.2 exporter](../wp-includes/js/dist/list-reusable-blocks.js) use an object with `__file: "wp_block"`, `title`, serialized Gutenberg `content` and `syncStatus`. The last field may be omitted for synchronized patterns. This port preserves `""`, `"unsynced"` and `"partial"`. The bundled legacy JS importer only sets metadata for `"unsynced"`; do not count on it to restore partial status.

Under **Patterns**, editors and administrators can choose a local file, **Review file**, inspect the escaped source and digest, then **Create draft**. Review never publishes. Use **Export JSON** on an unprotected published or draft row to download only those four fields at the listed version, not post IDs, database metadata or user records. A file can contain private text and external links. Keep it outside any public directory.

The equivalent offline CLI uses the selected `WP_DATA_DIR`, `WP_ORIGIN` and optional `WP_SITE`. For example:

```sh
wordpress-rust pattern export 35 ./new-pattern.json
wordpress-rust pattern import ./new-pattern.json --author 1 --dry-run
wordpress-rust pattern import ./new-pattern.json --author 1 --apply PLAN_SHA256
```

Choose an existing administrator ID. Review the exact file locally before substituting the digest. The digest covers its bytes, destination origin with site path and local author. New output only; no overwrite. Reimport of the same normalized fields on this site returns the earlier item, never updates or republishes it, and refuses to resurrect a trashed or deleted draft.

Use UTF-8 JSON, up to 1 MiB including pretty-printed export, with nonempty names and serialized blocks. No PHP, uploads, assets, application passwords or remote downloads. Standalone exchange rejects linked patterns, navigations, template parts and ID references recognized by the block/shortcode remapper. Use WXR or SQL migration for relationships. Review links, shortcode text and custom blocks: this is not a complete portability audit, URL rewrite or a plugin importer. For an interactive session with a REST nonce, POST `blocks/wpr-pattern-import` with `{"json":"..."}` and then the same string plus `"apply":"PLAN_SHA256"`. GET `blocks/ID/wpr-pattern-export?version=N` under `/wp-json/wp/v2/` for export.

### Starter patterns

In a post or page, select a **Starter pattern** and choose **Insert copy**. This appends an independent copy of the blocks to the unsaved editor source. Edit the query count or styling there, preview, then save. These Query Loop blocks use source mode, not the visual editor. Unlike a synced pattern, editing one copy does not affect existing copies.

The local [block patterns](https://developer.wordpress.org/rest-api/reference/block-patterns/) and [categories](https://developer.wordpress.org/rest-api/reference/block-pattern-categories/) collections at `/wp-json/wp/v2/block-patterns/patterns` and `/wp-json/wp/v2/block-patterns/categories` are read-only for contributors or higher. View, edit, embed, `_fields`, OPTIONS and discovery describe six local query layouts: standard, image left, small, grid, large title and offset. They are the exact block strings from [the original distribution](../wp-includes/block-patterns/), with localized picker titles. At build time only the fixed files and single-quoted plain literals are accepted. No PHP interpreter, remote pattern directory or network registration is used.

Imported pages may retain a named reference such as `<!-- wp:pattern {"slug":"core/query-standard-posts"} /-->`. Known names resolve through the same local registry and the native Query Loop. Unknown references render nothing and stay in the saved source for review. The insertion menu deliberately makes a copy instead of a reference. Runtime HTML still uses the normal sanitization and public visibility rules: layouts and inline styles can differ from WordPress. Navigation overlays, third-party patterns, the remote pattern directory and dynamic PHP callbacks are not included here.

The active TS or JS theme can add [text and reviewed local image starters](THEMES.md#local-starter-patterns) to the same menu. Fieldnotes includes **Field report**; After Hours includes **Late notes**. Inserting a copy preserves the blocks through a theme switch. A named reference, for example `<!-- wp:pattern {"slug":"fieldnotes/field-report"} /-->`, instead shows the current theme's version when available. Switching themes does not rewrite the saved source.

Run `cargo test --test pattern_catalog --test theme_starters` and `node --test tests/admin-shortcuts.test.mjs`.

### Per-instance pattern text and assets

Named blocks in a published synced pattern can use [pattern overrides](https://developer.wordpress.org/reference/functions/_block_bindings_pattern_overrides_get_value/). To test, publish this as a **pattern** in source mode:

```html
<!-- wp:heading {"metadata":{"name":"Hero","bindings":{"__default":{"source":"core/pattern-overrides"}}}} --><h2>Shared heading</h2><!-- /wp:heading -->
<!-- wp:button {"metadata":{"name":"Go","bindings":{"text":{"source":"core/pattern-overrides"},"url":{"source":"core/post-data","args":{"field":"link"}}}}} --><div class="wp-block-button"><a class="wp-block-button__link" href="/saved/">Read more</a></div><!-- /wp:button -->
```

Use the pattern's own ID in place of `12`. Insert this in a **post or page**, in source mode:

```html
<!-- wp:block {"ref":12,"content":{"Hero":{"content":"Kyoto in June"},"Go":{"text":"Open Kyoto"}}} /-->
<!-- wp:block {"ref":12,"content":{"Hero":{"content":"Tokyo in July"}}} /-->
```

The heading and action belong to each placement. The URL binds to the enclosing post, not the pattern. Editing the fallback in the shared pattern still updates every placement without a replacement. The native renderer accepts the old `overrides` and `content[name].values` layouts without mutating stored source. View the result in REST `content.rendered` or on the page. The regular picker inserts a basic reference; it does not offer a visual overrides panel.

Native fields: paragraph, heading and list-item `content`; image `id`, `url`, `title`, `alt` and `caption`; button `text`, `url` and `linkTarget`; post-date `datetime`; inline custom navigation link/submenu `url`. An explicit field binding takes precedence over `__default`, even if it cannot be resolved. Object-backed or separately stored menu items keep their own targets. No extra PHP hooks, rich text execution, arbitrary icon markup or `rel` changes. [Field and image policies](EXTENSIONS.md) also apply here.

Only plain strings (and integer image IDs) are used. Limits per placement: 128 names up to 256 bytes each, 64 KiB per field and 256 KiB of collected values. Oversized fields are ignored; an oversized map is ignored as a unit. New references and query-row post content do not inherit an outer placement. Draft, protected and recursive references are not rendered. WXR and SQL import rewrite recognized URLs inside placement fields and map the pattern reference itself. Keep image IDs source-relative on imported placements: these must resolve to a published imported image belonging to the same source. Review any unresolved links, and review manually after multiple site-to-site moves because IDs in custom metadata are not globally rewritten.

Run `cargo test --test pattern_overrides --test bundle` for rendering, editor previews, scoping and migration checks.

### Navigation

Use **Navigation** to build a `wp_navigation` record. Add Home, published pages and custom links. For a submenu, enter its label and optional destination, select whole entries in the source field, then choose **Group selected links**. These controls only update the unsaved source. Review, save and publish, then have an administrator select the header menu under **Settings**. Up to 100 published entries are shown in the picker; use REST or source markup to address others. This is not a drag-and-drop Site Editor or a legacy PHP menu API.

Published records can appear in a header, a theme's `{{navigation}}` slot or a post's `<!-- wp:navigation {"ref":123} /-->` block. The renderer also accepts inline home links, link/submenu trees and page lists. The themed slot supplies the list, not its surrounding navigation landmark. Unknown, unavailable or empty header menus revert to the automatic list of up to eight public top-level pages. Unavailable explicit block references produce no inline menu.

Nested links use semantic lists and native keyboard/touch disclosures. A parent destination is separate from the disclosure button; a label-only parent has no invented home link. `submenuVisibility:"always"` on a navigation block renders its children expanded. The default is disclosure even for saved hover configurations. No WordPress JavaScript overlay, hover animation or arbitrary HTML labels/styles are executed. See [menu migration and rendering](CLASSIC-MENUS.md).

A top-level `<!-- wp:navigation-overlay-close {"displayMode":"both","text":"Close menu"} /-->` among navigation items now produces a single native **Open menu / Close menu** disclosure rather than dropping the whole menu. The close control accepts `icon`, `text` or `both` with a short plain-text name, never a URL. Duplicate or nested controls invalidate the menu. An explicit `overlayMenu:"always"` requests this disclosure without needing a control; `"never"` uses the bare list. This is not a viewport-sensitive overlay: without either request the default remains an ordinary list. The source editor preserves the original attributes. Covered by `tests/menu_navigation.rs`; browser and screen reader behavior still need review.

## Local exercise

1. Install an empty test site, start `serve`, log in as the test administrator and select **New post**.
2. Give it a title. Choose **Visual editor**, type a paragraph and use **+ Heading**, **+ List**, **+ Quote**, **+ Code** or **+ Rule**. Authors can also select a recent library image using **+ Image**. Click a block for the native formatting toolbar. **Edit source** shows the standard `<!-- wp:paragraph -->` style boundaries.
3. Choose Published in the local fixture, save, reopen, and check the preview. From an unsigned browser confirm that the published post renders, and that unpublished drafts do not.
4. For imported classic HTML or unsupported block types, use the source editor. The visual editor refuses these instead of replacing them with an empty document. Keep a backup: Gutenberg may normalize markup on subsequent edits.

## Scope

- The integration uses [BlockEditorProvider and BlockList](https://developer.wordpress.org/block-editor/reference-guides/packages/packages-block-editor/) and the official block library, not the entire wp-admin post editing application. It permits a subset of core blocks. The block canvas does not have core's complete settings, media picker, template editing, plugin integration, translations, or full undo and autosave UI.
- Editor CSP allows inline **styles** for React and positioning, not inline scripts or eval. The editor bundles need a contributor session. The editor fetch adapter permits only read requests below this site's REST root; the administration application saves via the normal authentication, role and nonce checks.
- The [block types endpoint](https://developer.wordpress.org/rest-api/reference/block-types/) exposes the bundled metadata at `/wp-json/wp/v2/block-types` and `.../block-types/core/paragraph`. Metadata is **not** a promise that every block has a native runtime. `is_dynamic` indicates a native dynamic handler, not an upstream PHP callback. The authenticated `block-renderer/core/{kind}` route accepts a POST JSON object with `attributes` and optional editable `post_id`, or simple GET attributes in bracket notation.
- Public pages, feeds and REST `content.rendered` sanitize the output. The native parser shares the theme importer's comment parser. Static markup is retained where the HTML allowlist permits it. Dynamic support includes reference patterns and navigation, site title/tagline, post fields, recent posts and comments, page/category/tag/archive lists, plus query, post-template, pagination, total and no-results layouts. Queries use published data only. Reference cycles, work, nesting and expanded size are bounded. Unsupported dynamic blocks with no stored HTML have no output. Unknown saved markup and malformed boundaries fall back to sanitized HTML; the original `content.raw` remains available in edit context.
- No PHP filters, arbitrary dynamic plugins, external RSS downloads, enhanced client-side pagination, style engine, all CSS classes, per-block attribute parity, or arbitrary shortcode handling. Published content should be visually checked before migration.

`cargo test --test blocks` covers the editor asset boundary, official metadata, preview endpoints, static fallback, nested collections, privacy and cycle handling. Manual Chrome verification used a disposable loopback site, Japanese paragraph, separator, save, mode switches, public rendering and logout.
