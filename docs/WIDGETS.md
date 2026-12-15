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

## Assign a primary sidebar

- As a site administrator, open **Settings → Sidebar pattern ID** (一般設定 → サイドバーのパターン ID). Select one of the 100 latest published patterns or type an older published pattern's ID. Enter `0` to turn the sidebar off. The same setting is available on authenticated `GET`/`POST /wp-json/wp/v2/settings` as `sidebar_pattern`. Editors may edit patterns, but cannot change this site setting.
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
