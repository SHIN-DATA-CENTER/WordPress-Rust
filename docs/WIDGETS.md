# Stage classic widget areas as draft patterns

Use this **separate, optional** workflow on a disposable destination after content import. It uses a local UTF-8 MySQL/MariaDB dump (≤64 MiB) and the selected installation's administrator ID. It never connects to a source database, contacts a remote service, evaluates PHP, runs scripts, or publishes a draft. The ordinary [content importer](MYSQL-IMPORT.md) continues to ignore widget options.

1. Take a fresh native backup. Keep SQL files outside web roots. Select the intended `WP_DATA_DIR`, `WP_ORIGIN` and, on a network, `WP_SITE`. Use the destination administrator's **local** ID, not the old site's ID.
2. Preview. `--prefix` defaults to `wp_`. The input must be a regular file with no symlink or junction in its path.

```text
wordpress-rust import-widgets source.sql --author 1 --prefix wp_ --dry-run
```

3. Review sidebar keys, counts, unsupported rows and `plan_sha256`. Output deliberately omits widget text, titles, arbitrary plugin identifiers, URL fields and other raw settings. The digest binds this exact dump, prefix, destination URL and author ID; it is a change detector, not proof that the source is trustworthy. Omitting both mode flags also previews. Use the digest from the reviewed preview:

```text
wordpress-rust import-widgets source.sql --author 1 --prefix wp_ --apply REVIEWED_SHA256
```

4. Any skipped active widget blocks apply unless you explicitly append `--allow-partial` to accept **only** the supported widgets. Nothing is written if none are supported. One transaction stages a **draft** synced pattern per nonempty supported area. A receipt per area and resulting markup prevents overwrite or duplication on repeat. Receipts remain even if you later edit, publish, trash or delete the draft: `draft_id` records the original ID, not its current existence or status. Changed conversions create new drafts for review.
5. In **Patterns**, review the staged source and title, restore any missing elements manually, and publish only what you approve. Place references in posts or pages, e.g. `<!-- wp:block {"ref":12} /-->`. A draft reference renders nothing publicly. No automatic association with a theme's former sidebar, PHP registration hooks or arbitrary widget areas.


## Manage native block widgets

**Widgets** (`/wp-admin/widgets.php`, administrators only) manages a separate list of source widgets. New items start in **Inactive widgets**. Enter a standalone block or static fragment such as `<!-- wp:search {"label":"Search our notes"} /-->`, then save. To display it, edit the item, choose **Sidebar**, save and confirm the public change. Arrow controls reorder within an area; deactivation retains the content privately. The interface only offers permanent removal in the inactive list. Losing a version race leaves the edited source in the form: copy it before reloading to compare. English and Japanese labels follow the admin locale.

The same `{{sidebar}}` slot renders the optional published synced pattern **first**, followed by active widgets in order. Clearing `sidebar_pattern` now removes only that pattern. To hide everything, deactivate the widgets as well or omit the slot. Editing the widgets does not rewrite a pattern; `import-widgets` still creates only private pattern drafts. Each site's lists stay with its SQLite file across restarts and theme changes. Use a **native database backup** before destructive changes: neither WXR nor theme packages include this option.

### REST subset

[Widgets](https://developer.wordpress.org/rest-api/reference/widgets/), [Sidebars](https://developer.wordpress.org/rest-api/reference/sidebars/) and [Widget Types](https://developer.wordpress.org/rest-api/reference/widget-types/) reflect the corresponding pinned 7.2 controllers in `wp-includes/rest-api/endpoints`. This implementation supports the `block` type only. All endpoints below are under `/wp-json/wp/v2/` for administrators. Consult `OPTIONS` for methods and native arguments. Always include the **last observed** `wpr_version` on writes to reject stale data with 409. This optional native integer covers both lists together. Reads support `context=view|embed|edit` and `_fields`. Collections are bounded and unpaginated.

1. `GET sidebars` returns `sidebar-1` and `wp_inactive_widgets`, their ordered `widgets` IDs and shared version. `GET widget-types` or `GET widget-types/block` describes the type.
2. `POST widgets` with the following body creates a private item (example for an empty installation). The response includes the actual ID, `Location` and updated version.

```json
{"id_base":"block","sidebar":"wp_inactive_widgets","instance":{"raw":{"content":"<p>Weekly updates</p>"}},"wpr_version":0}
```

3. `GET widgets?context=edit&sidebar=wp_inactive_widgets` or `GET widgets/block-1?context=edit` returns source. View/embed omit raw instances. Inactive output is empty. `POST widgets/block-1` with `{"sidebar":"sidebar-1","wpr_version":1}` makes it visible; `instance.raw.content` updates text.
4. `POST sidebars/sidebar-1` with `{"widgets":["block-1"],"wpr_version":2}` sets the visible order. Omitted active records move to the inactive list. Moving records into or reordering the inactive list requires including all previously inactive IDs: omissions cannot implicitly publish or delete drafts. Duplicate and unknown IDs are rejected. A no-op preserves the version.
5. `DELETE widgets/block-1?wpr_version=2` deactivates. `DELETE widgets/block-1?force=true&wpr_version=3` permanently removes that record, even if active. Deleted IDs are not reused. Changes and version checks share one transaction.

The native instance format is **only** `{"raw":{"content":"…"}}`. Legacy form, hash and encoded instance data, widget previews backed by PHP, arbitrary extension callbacks, per-theme areas, named legacy areas, arbitrary nested queries, PHP and block bindings are not supported. Use standalone headings, paragraphs, lists, images, structural groups and basic controls such as site title, tagline, search, page list, categories, tag cloud, calendar, archives, latest posts and comments. Display uses the normal anonymous block renderer, including the site's supported shortcodes; markup can be normalized. Per site: 24 widgets, 96 parsed blocks, 32 KiB per source and 64 KiB total. An older extension already claiming any of the three REST roots takes precedence; the native widget UI and route group stay hidden rather than stealing its path. New installations reject conflicting extension roots.

Run `cargo test --locked --offline --test rest_widgets --test widget_sidebar --test widget_import` and `node --test tests/admin-widgets.test.mjs`. Coverage uses synthetic REST requests, public pages and simulated form controls, not a real browser or a live PHP server.

## Assign a primary sidebar

- As a site administrator, open **Settings → Sidebar pattern ID** (一般設定 → サイドバーのパターン ID). Select one of the 100 latest published patterns or type an older published pattern's ID. Enter `0` to turn off the pattern. Separately activated widgets will still appear. The same setting is available on authenticated `GET`/`POST /wp-json/wp/v2/settings` as `sidebar_pattern`. Editors may edit patterns, but cannot change this site setting.
- The site's selection persists across restarts and themes. It is **off by default**. Saving a selected pattern as non-public (including scheduling it for later) or deleting it clears the selection; republishing does not automatically re-enable it. Editing an already selected published pattern changes its public output. Review changes before saving.
- Paper, Midnight and both example packages (1.1.0+) opt in to `{{sidebar}}` on their default layouts. Older/custom layouts without a slot remain unchanged. In the Site editor, edit a **template** in slot mode and insert **+ sidebar** once, for example `<main id="content">{{content}}</main>{{sidebar}}`. It emits a labelled complementary region after the main content. The example themes group those two elements in a `div.wpr-site-frame` to place the area alongside the article on wide screens. Omit the slot to hide it for a particular view. No slot in header/footer parts, and no mixing with block template comments.
- This is a single synced area, **not** a complete legacy widget registration API. It renders using an anonymous visitor and the pattern as its source record, not the current article or a logged-in editor. Use self-contained controls and latest lists, not blocks that need a particular post, page state or account context. Hidden or missing pattern references do not expose content. Each local site selects its own pattern.
- The [classic converter](THEMES.md) maps a recognized argument-free [`get_sidebar()`](https://developer.wordpress.org/reference/functions/get_sidebar/) to the optional slot, with an explicit review notice. It does **not** load `sidebar.php`. Named calls, [`dynamic_sidebar()`](https://developer.wordpress.org/reference/functions/dynamic_sidebar/), runtime conditions and arbitrary registered areas are not translated or executed. Review the generated layout and activation separately.

Regression tests: `cargo test --locked --offline --test widget_sidebar --test widget_import --test themes --test site_editor` and `node --test tests/admin-locale.test.mjs`.

## Mapping and limits

The converter reads the [sidebar assignment map](https://developer.wordpress.org/reference/functions/wp_get_sidebars_widgets/) and [widget settings arrays](https://developer.wordpress.org/reference/classes/wp_widget/get_settings/) defined in the pinned 7.2 tree, keeping numeric order inside each area. Inactive and orphaned entries are counted separately. It accepts a closed scalar and array grammar only, with byte-counted UTF-8 strings, bounded integer/boolean/null values and no object hydration, reference resolution or arbitrary deserializer. Unsupported encodings are not guessed. The options projection retains only `sidebars_widgets` and the listed core settings. Non-widget tables, closed-over credentials and unrelated options are not copied.

| Legacy ID | Native output |
| --- | --- |
| `recent-posts`, `recent-comments` | Bounded [recent lists](BLOCK-EDITOR.md#recent-article-and-discussion-blocks); date switch for posts, compact comment links |
| `categories`, `archives` | Counts, hierarchy where available, list or dropdown |
| `calendar`, `search` | Current calendar and native local search form |
| `tag_cloud` | Category or post-tag cloud and optional counts |
| `pages` | Only `menu_order` with no exclusions |
| `text` | Literal, escaped text with line breaks, not HTML, tags, PHP or shortcodes |
| `block` | Only standalone self-contained native lists and controls listed above, with recognized primitive attributes and no object IDs |

Missing or malformed instances, unsupported block layouts, rich text, custom HTML, RSS, plugin widgets, media widgets and menu widgets are explicitly skipped. For menus use the [separate reviewed menu path](CLASSIC-MENUS.md). Original default title translations, wrappers, theme styling and filters are not recreated; supplied simple titles are retained as headings. Names use short ASCII identifiers; bounds include 64 sidebar map entries, 64 active references per area, 256 active references total, 256 KiB generated markup per area, 1 MiB per settings payload and 8 MiB retained settings in aggregate.

`cargo test --locked --offline --lib --test widget_import --test mysql --test plugin_inventory` covers scalar parsing, multibyte lengths, inert settings, mismatched digests, inactive entries, mixed compatibility, administrator selection, rollback, no-op replay and staged draft → explicit publish → public rendering in local fixtures. The command is not a general [Legacy Widget block](https://developer.wordpress.org/block-editor/how-to-guides/widgets/legacy-widget-block/) runtime.
