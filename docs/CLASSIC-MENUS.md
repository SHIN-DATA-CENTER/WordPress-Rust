# Importing classic navigation menus

Use the normal [WXR](MIGRATION.md) or [offline SQL](MYSQL-IMPORT.md) importer.
No theme locations or templates are activated. No PHP, old walker, hooks,
custom fields as code, or network lookups are used.

```text
wordpress-rust import export.xml --dry-run
wordpress-rust import export.xml
```

For SQL use `import-mysql dump.sql --dry-run` and then `import-mysql dump.sql`,
with the same table prefix and source URL options on both runs. Test against a
new empty site and keep a verified backup. Include the menu, all its items,
and the target content and terms together. Register native custom types and
taxonomies before importing their menus.

## What is created

WordPress stores a classic menu as a `nav_menu` term connected to
`nav_menu_item` posts, not a single editable block document. The source
posts remain private, with their metadata, and count toward the ordinary
`created` and `unsupported_types_private` counters. The additional snapshot
is a **separate private `wp_navigation` post**. This does not change which
menu the site uses.

Each newly imported published, non-password-protected item must belong to
exactly one menu. The importer orders siblings by `menu_order` (source ID
breaks ties), follows `_menu_item_menu_item_parent` within that menu, and
writes nested `navigation-submenu` / `navigation-link` blocks. It uses the
source label, or the mapped post title or term name when that label is blank.

- Published, unprotected posts, pages, native custom posts, categories, tags
  and registered taxonomies resolve through the **same source's** ID map.
  A matching numeric ID alone never links an existing destination record.
  Registered custom post type archives are also supported.
- Custom destinations accept HTTP(S) without credentials, single-slash root
  paths or fragment links. The source home and exact recognized public links
  use local targets. Unmatched source paths retain the original absolute URL;
  check those before publishing. No URL is fetched during import.
- A classic `_blank` target is recorded as `opensInNewTab`. Review the
  result in the destination theme; this is not parity for custom walkers,
  classes, XFN metadata, old menu locations or plugin-specific behavior.

## Review before use

1. Inspect `classic_menus` (SQL: `content.classic_menus`) in the dry-run
   and actual reports. `created_private` is the number of extra snapshots,
   `converted_items` the number of links. Neither is counted twice as a
   source post. `source_urls_retained` counts unremapped same-origin custom
   URL candidates, including candidates ultimately dropped from the tree.
2. Check `nonpublic_items`, `invalid_items` (missing or ambiguous metadata,
   invalid URLs, unavailable or mismatched targets), `unreachable_items`
   (cycle, orphan, or rejected ancestor), `existing_menu_items` and
   `over_limit_items`. No child of a dropped parent is promoted to the root.
   The importer considers at most 128 menus per file; a menu over 256 eligible
   source items, 12 levels or 128 KiB of block markup is not partially saved.
   Labels are limited to 2,048 bytes and custom URLs to 4,096 bytes.
3. As editor or administrator, visit `/wp-admin/edit.php?post_type=wp_navigation`
   (or `GET /wp-json/wp/v2/navigation?status=private&context=edit`) and inspect
   all links, labels and child blocks. Edit and publish the chosen menu.
4. As administrator, select the published menu in **Settings → Header menu**.
   Verify navigation on the public site. Return to **Automatic page list**
   or select the previous menu to switch back.

Imports are append-only. A source URL plus menu slug identifies the snapshot.
A repeat does not regenerate, publish, replace a locally edited menu or
resurrect a deleted one. Later new items for that menu are kept as inert raw
records and counted in `existing_menu_items`. Rehearse a corrected complete
export in a fresh site if the initial file was incomplete or imported before
this converter was available. Dry-run rolls back both the snapshot and its
import marker. A subsequent WXR export retains the block menu and the
quarantined raw records separately.

References: pinned [7.2 converter](../wp-includes/class-wp-classic-to-block-menu-converter.php),
[menu item data](../wp-includes/nav-menu.php) and
[official converter reference](https://developer.wordpress.org/reference/classes/wp_classic_to_block_menu_converter/).
Run `cargo test --locked --test classic_menus` for synthetic import, replay,
review, publication, restart and CLI coverage.

## Render and edit the migrated hierarchy

In **Navigation**, use **Add link** for a single entry and **Group selected links** to wrap complete source entries in a nested submenu. For an unlinked group, leave its destination blank. To move an existing group, move the whole opening block, children and closing block together. Using the toolbox does not publish or select the menu. A custom link with **Open in a new tab** is emitted with `target="_blank"` and an opener-safe relationship.

For example, this uses a label-only group, an up-to-date page title and permalink, and a fragment:

```html
<!-- wp:navigation-submenu {"label":"Resources"} -->
<!-- wp:navigation-link {"kind":"post-type","type":"page","id":42} /-->
<!-- wp:navigation-link {"kind":"custom","label":"Contact","url":"#contact"} /-->
<!-- /wp:navigation-submenu -->
```

The global header and `core/navigation` blocks read the published tree, not a saved HTML preview. Object destinations are resolved by their current local ID and type on every read, including term slugs and native post type archives. A stored custom URL stays literal. An explicit label remains unchanged even after the referenced entry is renamed; omit the label to derive it from the target. Unpublished, password-protected, mismatched, missing and inactive native targets suppress their entire branch. No stale URL or private title is used as a fallback. Empty groups are hidden. The standalone page list in a menu expands to at most 20 visible pages in menu order.

Selection requires at least one usable destination. Stored menus over 128 KiB, unsupported blocks or stray HTML, trees over 12 levels or 256 entries and expansions over 1 MiB do not replace the automatic header. Invalid individual destinations are omitted. Nested lists use `details` and `summary` with a separate link for any parent destination, so activation does not depend on theme JavaScript. Inline references and nested links use the same rules with the article's additional work limit. Classic walker markup, XFN, overlays, and pixel matching are not reproduced.

Run `cargo test --locked --test menu_navigation --test classic_menus` and `node --test tests/admin-menus.test.mjs`. The former covers publication, restart, references, renamed and retired entities, private branches and limits; the latter exercises the shipped admin entry against a simulated form. References: [official Navigation guide](https://wordpress.org/documentation/article/navigation-block/) and the pinned [navigation](../wp-includes/blocks/navigation/block.json), [link](../wp-includes/blocks/navigation-link/block.json) and [submenu](../wp-includes/blocks/navigation-submenu/block.json) metadata.
