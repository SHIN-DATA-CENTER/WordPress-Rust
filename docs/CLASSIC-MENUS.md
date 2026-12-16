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

## Manage native classic menus

The Rust REST API has a separate, explicitly managed **classic** menu collection. Existing imported records do not appear as live menus. The block menu endpoint `/wp-json/wp/v2/navigation` still edits `wp_navigation` posts, including private review copies. Classic menu IDs are term IDs and classic item IDs are post IDs. They are **not** block navigation IDs.

If an older native extension already reserves any of `menus`, `menu-items` or `menu-locations`, even while inactive, its routes take precedence. The classic family and selector stay unavailable on that site. New manifests cannot claim those routes.

For an administrator with a valid REST session, under `/wp-json/wp/v2/`:

1. `POST menus` with `{"name":"Library","slug":"library"}`. Keep the new numeric `id`. Initially no location is selected.
2. `POST menu-items` with `{"menus":12,"type":"post_type","object":"page","object_id":35}`, substituting that menu ID and a public page ID. Keep the returned item ID.
3. `POST menu-items` with `{"menus":12,"title":"Map","url":"/map/","parent":41,"target":"_blank"}` using the parent **item** ID. A custom link needs a title and an HTTP(S), root-relative or fragment URL. No external lookup occurs. `taxonomy` targets need a visible taxonomy and a term ID; `post_type_archive` needs an active native post type. Entity links and fallback labels are resolved from current public records.
4. Review `GET menu-items?menus=12&context=edit&status=any&per_page=100`. Follow pagination. Publish intentionally: the default item status is `publish`; use `draft` to keep items out of the header. A draft, missing target or protected parent never promotes its children into the header.
5. Assign **one** primary location via `POST menus/12` with `{"locations":["primary"]}` or use **Settings → Header menu → Classic menu · Library**. Check `GET menu-locations/primary` and the public site. An active classic choice displaces the block choice and vice versa. To clear the classic assignment submit `{"locations":[]}` to that menu, or choose **Automatic page list**. No alternate theme locations are implied. A theme rendering its own navigation instead of the native header may not use this location.
6. For updates include the `wpr_version` obtained with `context=edit`. Editing an item increments its menu version. A stale token is rejected. `DELETE menu-items/41?force=true` removes a leaf; remove children first, then use `DELETE menus/12?force=true` only on an empty menu. This is permanent, not trash. Keep a backup. A relationship to any imported item blocks menu deletion.

The site's limit is 64 managed menus, 128 items per menu, 2,048 managed items total and 12 levels. Siblings use `menu_order` then ID. This subset does not translate custom walkers, CSS classes, XFN, PHP callbacks, multiple locations or automatic insertion of new pages. Nonempty unsupported item fields are rejected. Menu records keep `nav_menu` terms, `nav_menu_item` posts, relationships and conventional `_menu_item_*` metadata for WXR. Internal ownership markers, approval and location choices are not transferred: importing that export goes through the same private-review path as any other source.

See the pinned [menu](../wp-includes/rest-api/endpoints/class-wp-rest-menus-controller.php), [item](../wp-includes/rest-api/endpoints/class-wp-rest-menu-items-controller.php) and [location](../wp-includes/rest-api/endpoints/class-wp-rest-menu-locations-controller.php) controllers for the reference behavior. Run `cargo test --test rest_menus --test classic_menus --test menu_navigation` for the native path and private import boundary. The optional field `classic_primary` on `/settings` is Rust-specific.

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
