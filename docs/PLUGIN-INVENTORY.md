# Plugin data inventory (offline, read-only)

Before [WXR](MIGRATION.md) or [MySQL](MYSQL-IMPORT.md) migration, estimate what **data** needs a separate plan. This is not an import, a PHP runtime, or proof a plugin will work. It runs before site initialization, does not open a site database, execute SQL/PHP, expand serialized objects, fetch URLs, or register fields. Only aggregate counts are printed as JSON (`wordpress-rust/plugin-inventory-v1`), not source names, values, IDs, or paths.

```text
wordpress-rust plugin-inventory wxr content.xml
wordpress-rust plugin-inventory mysql site.sql --prefix wp_
```

Use a restricted local copy, never a live connection. The entire UTF-8 file (up to 64 MiB) is read into memory; protect it like a backup. No linked paths. For SQL, use the same dump format and prefix as the importer, including a posts table with IDs. Account credentials, content (unless block comparison is requested) and option values are **not projected into inventory rows**, even when SQL columns are reordered. WXR 1.2 cannot reveal tables or site options: `mysql: null` means *unavailable*, not absent.

## Check a block contract

Append `--check-blocks` and a single local [declarative manifest](EXTENSIONS.md#native-dynamic-blocks) to compare stored WordPress block markup before converting a site:

```text
wordpress-rust plugin-inventory wxr content.xml --check-blocks docs/examples/library.json
wordpress-rust plugin-inventory mysql site.sql --prefix lab_ --check-blocks docs/examples/library.json
```

This opt-in comparison reads `content:encoded` or `post_content` in memory, compiles only the proposed text definitions in isolation and adds a `blocks` object to the JSON. No site database or active registry is touched. Empty content counts as inspected. Items larger than 1 MiB and items rejected by the bounded parser are counted separately, not scored. Source data and names never appear in the output.

The six disjoint categories sum to `namespaced_instances` (non-core, slash-delimited block names). In priority order: `unregistered`, `nested_children`, `unsupported_attributes`, `needs_runtime_context` (including Query Loops and reusable templates), `different_post_type` and `structural_candidates`. The last category means that the name, static content type and string attributes fit the proposed rule. It does **not** verify required metadata, authorization, import eligibility, or equivalent runtime behavior. For instance, two occurrences in a Query Loop count as two, not the number of rows they might render. `has_saved_fallback` independently counts blocks with a direct nonblank saved fragment; it does not guarantee visible or safe markup. Shortcodes, resolved references and core blocks are not scored. Review a dry-run import and actual rendered examples before switching.

## Reading the result

- `posts` counts source items, including types that may be skipped or made private. `acf_definition_posts` counts `acf-field` and `acf-field-group`; `woo_product_posts` counts products and variations, `woo_order_posts` legacy orders and refunds. These are hints, not evidence a plugin is installed.
- Each of `postmeta`, `termmeta`, `commentmeta` counts source rows. The disjoint buckets are filtered keys (empty, `_edit_lock`, `_wpr_*`), ACF-like references and their matching values, Woo-like keys (`_wc_*`, `_woocommerce_*` and a few price, SKU and stock keys on products), `_yoast_wpseo_*`, a small known-core set and unclassified rows. Unclassified does not mean lost or safe to publish. Other metrics overlap.
- `acf_string_candidates` counts same-owner, one-to-one `_name` → `field_…` references paired with `name` on a post or page, fitting the native field ID and string bounds. Treat as **private text for review only**; never coerce numbers, booleans, IDs, leading zeroes or infer the original [ACF type](https://www.advancedcustomfields.com/resources/update_field/). Missing or ambiguous matches, duplicates, unsupported owners, oversized values and structured-looking values require manual review. `structured_looking_rows` uses prefix hints for serialized and JSON-like values; these can misclassify plain text. No data is converted.
- SQL `excluded_options` counts names outside the import allowlist; the plugin-like subset checks `acf_`, `woocommerce_`, `wc_`, `wpseo`, and `yoast_` prefixes. `ignored_inserts` counts **statements**, not rows, including other table prefixes. `usermeta_inserts` and `woo_hpos_inserts` are subsets for this prefix. [WooCommerce HPOS](https://developer.woocommerce.com/docs/features/orders/high-performance-order-storage/) may hold authoritative order records in four separate tables. They are not migrated; never infer order completeness from legacy posts.
- SQL `postmeta_without_importable_owner` flags missing post IDs, revisions and transient post types/statuses whose metadata is not routed through normal post import. No comprehensive orphan, ID, access, relationship, or importability checks are implied by these counts.

Run the normal importer's `--dry-run` against a disposable, empty destination as a separate step. Ordinary post, comment and term metadata for newly imported owners can survive as inert strings, including duplicates. Existing owners, internal keys, rewritten media references and XML normalization have special rules. Arbitrary embedded IDs are **not** remapped. Keep the original export and separately reconcile plugin tables, settings, user metadata and plugin-specific behavior before cutover. Synthetic coverage: `cargo test --locked --test plugin_inventory`.
