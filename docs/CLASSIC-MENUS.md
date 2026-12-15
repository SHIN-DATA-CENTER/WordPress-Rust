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
