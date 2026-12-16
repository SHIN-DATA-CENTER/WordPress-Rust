# Native REST client notes

This Rust implementation targets the [WordPress REST API](https://developer.wordpress.org/rest-api/) and the controllers in the pinned 7.2 snapshot. It does not proxy requests to a PHP server. Start with a disposable installation and the [authentication guide](OPERATIONS.md#http-and-rest). Credentials, passwords and nonces belong in private headers or forms, not URLs.

[Controller probes](REST-CONTROLLERS.md) track one selected read per pinned endpoint controller file, including explicit gaps. They do not establish full method, schema, permission or PHP parity.

## Root and namespace indexes

The [pinned 7.2 REST server](../wp-includes/rest-api/class-wp-rest-server.php) defines entry points at `/wp-json/`, `/wp-json/wp/v2`, `/wp-json/wp-block-editor/v1`, `/wp-json/wp-abilities/v1`, `/wp-json/wp-site-health/v1` and `/wp-json/oembed/1.0`. Use GET for metadata, HEAD for status and OPTIONS to describe the index itself. Namespace responses include their own route and an `up` link to the root of the same site. For example:

```text
/wp-json/?_fields=show_on_front,page_on_front,page_for_posts
/wp-json/?_fields=site_icon,site_logo,_embedded.wp:featuredmedia.source_url&_embed=wp:featuredmedia
/sites/journal/wp-json/wp/v2?context=help&_fields=namespace,_links.up,routes./wp/v2/posts.methods
```

Assignment IDs are integers. Unlike raw stored options, unresolved or no-longer-published page assignments return zero. A contributor or higher can follow `_links.wp:active-theme` to the current native theme. Anonymous readers and subscribers do not get that link. Logo and icon embeds use only eligible public images in link order, with the same brief field projection as post embeds. No authentication grants, package revisions or private media are included. The index reports native REST handlers, not every core namespace, upload capability or remote authorization screen.

`cargo test --test rest_index --test rest_controls -- --nocapture` exercises literal GET/HEAD collection paths across all six caller contexts, checks access boundaries, and compares OPTIONS for dynamic patterns. Template lookups also exercise the required slug. This does not cover every parameter value, dynamic item, role transition or write.

## Read-only abilities

The `wp-abilities/v1` namespace implements an explicit subset of the [7.2 registry](../wp-includes/abilities.php) and [settings contract](../wp-includes/abilities/class-wp-abilities-settings.php). Discovery and OPTIONS are public, not the resource values. Sign in or use a site-scoped application password over HTTPS for the following reads:

```text
GET /wp-json/wp-abilities/v1/categories
GET /wp-json/wp-abilities/v1/categories/user?context=embed
GET /wp-json/wp-abilities/v1/abilities?namespace=core&has_required_capabilities=true
GET /wp-json/wp-abilities/v1/abilities/core/get-user-info
GET /wp-json/wp-abilities/v1/abilities/core/get-user-info/run?input[fields][]=id&input[fields][]=roles
GET /wp-json/wp-abilities/v1/abilities/core/get-site-info/run?input[fields][]=language
GET /wp-json/wp-abilities/v1/abilities/core/settings-get/run?input[group]=reading&input[fields][]=posts_per_page
```

Collections default to 50 per page (maximum 100). Filter the catalog by category, namespace, current capabilities, `meta[public]`, `meta[show_in_rest]` or boolean `meta[annotations][readonly]`, `destructive`, `idempotent`. Metadata links describe the operation, not a grant to execute it. The current user's identity comes from authentication, not an input ID. The site information and settings operations require an administrator. The separate [environment diagnostic](#local-site-diagnostics) is restricted to administrators of the primary site. Results are unwrapped JSON objects. Settings use only 19 approved fields across general, reading, writing and discussion, intersecting group and field filters. The native version is identified honestly; both site URLs refer to this site's base.

Inputs use bracket-encoded GET parameters, up to 32 distinct fields. Unsupported fields, group values and input shapes fail rather than broadening the request. HEAD is a bodyless read. The native server advertises GET only and refuses writes to known execution routes with 405. There is no PHP execution, callback registration, arbitrary environment inspection or general-purpose command runner. No claims of arbitrary plugin, query or metadata compatibility.

### Query abilities

```text
GET /wp-json/wp-abilities/v1/abilities/core/content-query/run?input[where][type]=page&input[where][parent]=0&input[fields][]=title.rendered
GET /wp-json/wp-abilities/v1/abilities/core/users-query/run?input[where][has_published_posts][]=post&input[fields][]=name&input[pagination][per_page]=10
```

These two reads require authentication and return `items` and `pagination` (`total`, `total_pages`) in the body. Read each operation's `input_schema` and `output_schema` for the exact fields. Array inputs use repeated `[]` or numeric indexes; when using curl, disable URL globbing or percent-encode brackets. Use `input[fields][]` for each item's fields, not the outer REST `_fields` projection. The inner projection always includes `id`. Parent names such as `date` select both `date.site` and `date.gmt` as ISO timestamps with offsets. Results are ordered newest first for posts, login ascending for users. The page size defaults to 10 or to 100 with IDs, slugs or usernames. A page beyond a nonempty result is a 404, while no matches yield zero totals. The native server bounds each page to 100 records and 8 MiB of serialized items.

- [Content](../wp-includes/abilities/class-wp-abilities-content.php): `where.type` is mandatory, `post` or `page` per the [pinned registrations](../wp-includes/post.php). Optional filters: IDs, normalized slugs, statuses, author ID and/or visible slug, and parent ID on pages. The default is published; explicit IDs or slugs also find readable non-public rows. Viewing drafts, pending or future posts requires edit access. Raw fields require edit rights; a locked body or excerpt is blank. A private row hidden from the caller does not contribute to the totals.
- [Users](../wp-includes/abilities/class-wp-abilities-users.php): IDs, slugs and published-post filters. Login and role filters require an administrator. Other callers see public bylines only, not authors of exclusively protected posts. Sensitive fields are limited to the caller or an administrator. Use `core/get-user-info` for your own profile regardless of publication history. As in the native user API, `avatar_urls` is an empty object and no external service is contacted.

Both operations apply exact filters together, not text search. Native collation, slugs, five-role permissions and server-rendered content still differ from PHP and plugins. Tests: `cargo test --locked --test rest_abilities --test ability_queries`.

## Local site diagnostics

Administrators can check two conditions without a network probe. The [pinned Site Health controller](../wp-includes/rest-api/endpoints/class-wp-rest-site-health-controller.php) defines the result keys and badge/status vocabulary. The native checks are deliberately narrower.

- `GET /wp-json/wp-site-health/v1/tests/https-status` checks that stored addresses match the configured site base. HTTPS is good, local HTTP is a recommendation and mismatched configuration is critical. This **does not** verify TLS, proxy forwarding or a certificate.
- `GET /wp-json/wp-site-health/v1/tests/authorization-header` is good only if the request actually authenticated with a valid application password. A cookie session reports an untested header, not a broken proxy. Credentials are never echoed. Do not send application passwords over unencrypted public HTTP.
- `GET /wp-json/wp-abilities/v1/abilities/core/get-environment-info/run` is a primary-site administrator read. The [environment type](https://developer.wordpress.org/reference/functions/wp_get_environment_type/) comes from `WP_ENVIRONMENT_TYPE` with only `local`, `development`, `staging` or `production` recognized. The default label `production` does not establish where the application is deployed. `db_server_info` identifies the connected SQLite version, `wp_version` identifies the native Rust implementation, and `php_version` is explicitly an empty string because PHP is not present. There is no other environment-variable or configuration lookup in this ability.

The capability name `view_site_health_checks` is metadata, not an extra grant to any site user. Rust uses its own administrator and site scope, not the PHP plugin installer or full Super Admin model. No remote checks, page-cache probes, directory scans, background updates or WordPress.org calls are performed. Tests: `cargo test --locked --test rest_diagnostics --test site_health --test app_passwords`.

## DataViews entity metadata

Authenticated editor clients can request local lists, forms, fields and action **descriptions**. For example, relative to `/wp-json/wp/v2/`:

- `GET view-config?kind=postType&name=page` returns version 1 defaults, layouts, presets and a form. Pages include the hierarchical list and six locked status presets in addition to “all”. The `isAny` filter contains a scalar status, not an array.
- `GET entity-fields?kind=postType&name=post` returns field IDs, types, localized labels and a subset of editor/filter hints. `GET entity-actions?kind=postType&name=page` describes eligible *types* of action. Neither lists records or returns passwords. `_fields` can restrict the response. Labels use the current user's language, then the site setting (`ja` or English).
- `OPTIONS` lists the two required parameters. A caller-specific `Allow: GET` requires a full readable entity key. Missing parameters return 400, unknown/unsupported keys return 404, anonymous callers for valid entities receive 401, and authenticated callers below the role floor receive 403.

Use the entity **name**, not its plural REST base. The native permission floors are Contributor for `post`, Author for `attachment`, Editor for `page`, `wp_block`, `wp_navigation` and active native custom types, Editor for `kind=taxonomy` (category, post_tag or an active registered taxonomy), and Administrator for `kind=root&name=site`. Taxonomies have the generic config and no registered fields/actions. Site identity has a form and four field descriptors; write actual values at `settings`. Active extensions do not inject field data or JS. If a pre-existing extension owns any of the three paths, even while disabled, this whole family is omitted; new registrations cannot take these paths.

Reference: [view defaults](../wp-includes/view-config.php), [field rules](../wp-includes/build/scripts/core-fields/index.php), [action rules](../wp-includes/build/scripts/core-actions/index.php). This is a native subset. `script_modules` stays empty; PHP hooks, remote JS callbacks, the complete forms/filters registry, previews and all Gutenberg UI behavior are not implemented. Field IDs such as `publish_date`, `sync-status` or `attached_to` are presentation keys, not REST write keys. Actions do not run by fetching a descriptor. Map supported actions to the existing record endpoint, recheck eligibility and version there, and handle destructive actions explicitly. `supportsBulk` is a client presentation hint, not permission or an atomic bulk endpoint. Media deletion still requires `force=true` and has no trash/restore action.

## Type, status, taxonomy and search discovery

The [type](../wp-includes/rest-api/endpoints/class-wp-rest-post-types-controller.php), [status](../wp-includes/rest-api/endpoints/class-wp-rest-post-statuses-controller.php), [taxonomy](../wp-includes/rest-api/endpoints/class-wp-rest-taxonomies-controller.php) and [search](../wp-includes/rest-api/endpoints/class-wp-rest-search-controller.php) routes expose GET and HEAD. OPTIONS reports field contexts and parameters; the namespace and main indexes include schemas with `?context=help`. There is no `search/{id}` endpoint. A schema in OPTIONS is not permission: check the caller's `Allow`, then the actual status.

- The three named collections are keyed objects. Use `types?_fields=post.name,page.name` on a collection, or `types/post?_fields=name,rest_base` on an item. Use `?context=embed` for brief discovery, not the edit-only field set. Search returns a paged array. Its subtype list reflects activated native extensions; filters must still match the selected search type.
- `taxonomies?type=post` filters by the registered **type**, not the plural route. Results may be empty. A taxonomy can describe an assignment even when the caller cannot create terms. Type and taxonomy links distinguish the dictionary collection from the actual item collection (`wp:items`).
- Only `publish` appears to readers. Contributors and above can also discover draft, pending, scheduled, private and trash statuses. This does not grant access to all content of those statuses. Inherit is an attachment state, not an editorial status. Undated draft/pending states have `date_floating` set.
- Type-specific edit contexts respect the native role floor. Templates, extension field schemas and insertion choices in the default view remain actor-specific. The labels, capability names, visibility and support flags are a **subset** for this implementation, not an implementation of PHP role registration, custom capabilities or arbitrary supports. Capability names are descriptive, never a permission grant. Internal pattern/navigation types remain restricted; recovery and extension fields use the native contract.

## Block-type and preview discovery

The route index and OPTIONS now describe the [block type](https://developer.wordpress.org/rest-api/reference/block-types/) collection, namespace and item separately. [Rendered blocks](https://developer.wordpress.org/rest-api/reference/rendered-blocks/) use `GET` or `POST` at `/wp-json/wp/v2/block-renderer/namespace/slug`, not a renderer collection. Descriptions are public; reading either resource requires contributor access or better. OPTIONS advertises `Allow` for a known, accessible type or a dynamic preview the caller can request. An extension preview also requires an editable post of the registered type: supply `post_id` in the OPTIONS query for the permission check. Static blocks, missing blocks and unavailable contexts have no advertised preview permission.

Use `context=help` on the **index** to include schemas and `context=view` or `context=edit` on a resource. A renderer accepts an attributes object in POST or flat `attributes[key]` query strings in GET. `_fields` also projects the rendered response. Native schemas describe the implemented metadata, not every upstream script handle, callback, nested query or attribute validation rule. An empty preview is not evidence of frontend parity. No PHP template or plugin code is run.

## Local font library

Administrators can [install bundled fonts, select body and heading families, and roll them back](FONT-LIBRARY.md). The collection, families and nested faces are local-only. No arbitrary CSS, file URLs, downloads, uploads or PHP are accepted.

## Icon library

`GET /wp-json/wp/v2/icon-collections` and `/icon-collections/core` describe the pinned public collection. `GET /wp-json/wp/v2/icons`, `/icons/core` and `/icons/core/arrow-down` read its 91 public icons. As in the [registered icon controller](https://developer.wordpress.org/reference/classes/wp_rest_icons_controller/), editing permission is required (native Contributor or above). A collection being public means that its **selected icons can be rendered on the published site**, not that anonymous callers have catalog access. Private `core-admin` entries are neither exposed nor rendered. OPTIONS lists the schema separately from the calling user's Allow header.

Search matches the qualified name, English label or keywords, e.g. `/wp-json/wp/v2/icons?collection=core&search=email&_fields=name,keywords`. `context=view|edit|embed` all have the same five read-only icon fields. The pinned [7.2 implementation](../wp-includes/rest-api/endpoints/class-wp-rest-icons-controller.php) returns the complete matching collection, not a page. It does not create icons, import new packs, search SVG paths or fetch remote data. See [native block rendering and limits](BLOCK-EDITOR.md#core-icons) and `tests/icons.rs`.

## Terms discovery

`categories`, `tags` and active native taxonomy routes describe collections and numeric items separately. `GET /wp-json/wp/v2?context=help` and `OPTIONS` share term properties, hierarchy-dependent `parent`, read filters, creation requirements and force-delete semantics. Only the built-in pair advertises supported batch writes. The regular namespace index omits full schemas. An unmatched OPTIONS path returns an empty array.

- Collections support GET and POST, not bulk replacement or deletion. Items add PUT, PATCH and DELETE. The `Allow` header depends on the caller; the default category cannot be deleted. `context=edit` and writes require an editor. The schema describes the route, not the caller's authorization to perform a specific operation.
- Use `_fields` to project create, update and delete receipts. Omit unregistered term metadata: writes do not implement third-party term meta. Use `force=true` for deletion; there is no trash for terms. See `cargo test --test rest_terms --test term_collections --test rest_batch --test reference_surface`.

## Patterns, navigation and registered content

`blocks`, `navigation` and each active native post type advertise their own numeric item, revision, autosave and local restoration routes. Check `OPTIONS` or `/wp-json/wp/v2?context=help` for the argument and response shapes. Bare collections support GET/POST only. An advertised method is not a permission grant: the collection and item `Allow` headers respect the current role and visibility. The patterns and navigation collections require an editor; a published menu on the website does not expose its REST source anonymously.

- Pattern reads expose `wp_pattern_sync_status` at the top level. Write `meta.wp_pattern_sync_status` on an individual request (`partial`, `unsynced`, or null to reset). Duplicate or unknown saved values are not replaced by discovery.
- When a native extension is active, appropriate collections show that type's assigned taxonomy ID filters and arrays, and public scalar metadata. Private field names stay outside discovery, including authenticated OPTIONS. Use authorized edit-context requests for editor-only values. Deactivation drops the registered routes and descriptors, not the data.
- See `cargo test --test rest_discovery --test rest_batch --test extensions --test pattern_sync`. This is a shared native controller, not every capability or raw field from the WordPress controllers.

## Same-site link details

`GET /wp-json/wp-block-editor/v1/url-details?url=...` follows the [7.2 URL details schema](../wp-includes/rest-api/endpoints/class-wp-rest-url-details-controller.php) for **local** published posts and pages. Use an absolute, URL-encoded canonical link or numeric post/page URL from the current site. A contributor or above receives `title`, a bounded text-only excerpt or summary as `description`, and the current public site icon and featured image URLs as `icon` and `image` (empty when unavailable). The endpoint reads one database snapshot, without DNS, redirects, HTTP, scraping or a persistent metadata cache. Unlike remote head parsing in PHP, this reflects local content, not arbitrary SEO plugin overrides. The same source restrictions as local oEmbed apply even to administrators; hidden, locked and other-site records return 404. Run `cargo test --locked --test rest_url_details --test oembed`.

## Block theme download

The [7.2 edit-site export route](../wp-includes/rest-api/endpoints/class-wp-rest-edit-site-export-controller.php) is available as `GET /wp-json/wp-block-editor/v1/export`. Administrators receive a private `application/zip` attachment containing a [limited portable block theme](SITE-EDITOR.md#download-a-block-theme-zip), not native package source. Anonymous and other accounts get `rest_cannot_export_templates` (401 and 403 respectively). There is no ZIP import route. Use the separate native design JSON for override transfers.

## Navigation fallback

`GET /wp-json/wp-block-editor/v1/navigation-fallback` follows the [pinned controller](../wp-includes/rest-api/endpoints/class-wp-rest-navigation-fallback-controller.php): Editor or Administrator only, returns the `id` of an existing published `wp_navigation` menu plus an embeddable `self` link to the same site. It uses [publication date descending](https://developer.wordpress.org/reference/classes/wp_navigation_fallback/get_fallback/), breaking ties by descending ID. It is not the header selector. Draft, trashed, private and password-protected records cannot win. `_embed=self` expands only a brief representation. `_fields=id` omits the link.

The native endpoint is intentionally **read-only**. Unlike the optional creation step in [WordPress](../wp-includes/class-wp-navigation-fallback.php), it returns `404 no_fallback_menu` if no eligible menu exists. GET/HEAD never publish a default, convert a classic menu, assign a header, or change any record. To supply a fallback, explicitly create and publish a reviewed menu at `/wp-json/wp/v2/navigation`. The header assignment remains independent.

## Classic menu routes

The [classic menu workflow](CLASSIC-MENUS.md#manage-native-classic-menus) exposes `menus`, `menu-items` and `menu-locations` under `wp/v2`. An administrator can read location assignments and manage native classic records. A contributor, author or editor can read menu records and valid published items in view context, not drafts, editing data or location resources. Subscribers and anonymous users cannot read the collections. Discovery and OPTIONS describe shapes, not authorization to perform writes. The keyed location collection matches the single native `primary` slot. Item and menu collections support `include`, `exclude`, `search`, `orderby`, `order`, `page`, `per_page` and `_fields`. Use `menus`, `parent` and `status` on items. `search` checks explicit titles, not a resolved fallback. Unfiltered items default to `publish`. Read `context=edit` before writing to obtain an optional revision guard.

## Sticky post order

`GET /wp-json/wp/v2/posts?per_page=2` ignores promotion by default. Set
`ignore_sticky=false` (or `0`) to use the native posts index order on
the first unfiltered page. This is not the same as `sticky=true` (only
pinned rows) or `sticky=false` (only unpinned rows). `OPTIONS` describes
the boolean; pagination links retain an explicit choice. If an existing
native taxonomy already owns that name, its numeric term filter takes
precedence and the new switch is unavailable.

* Keep sticky rows **on this page** at the front in their original order.
  Then insert other eligible published sticky rows newest first, without
  replacing the page's ordinary records. A promoted row can also occur in
  its normal position on a later page. Totals, offset and links describe
  the ordinary query; the first response can exceed `per_page`.
* Excluded IDs stay excluded. An explicit inclusion, search term, author,
  taxonomy or other content filter, edit context, non-public status, later
  page or nonzero offset keeps the ordinary order. This intentionally avoids
  broadening constrained queries. Presentation controls like `_fields`
  and `_embed` do not turn promotion off.
* The public latest-posts index and designated posts page use the same
  first-page behavior without a REST flag. The combined list never exceeds
  100 rows; once full, omitted pins keep only their natural placement.
  A singular [independent query block](BLOCK-EDITOR.md#paginated-query-loops)
  has a separate 20-row ceiling and omits protected posts.

See the [7.2 REST controller](../wp-includes/rest-api/endpoints/class-wp-rest-posts-controller.php)
and [WP_Query](../wp-includes/class-wp-query.php). This is a bounded subset,
not all upstream query combinations. Regression: `cargo test --test sticky_posts`.

## Discovery and collections

Public HTML advertises the REST root with a `Link` header and `link[rel="https://api.w.org/"]`. Published, unlocked single articles and pages additionally identify their JSON resource (alternate, `application/json`). `/wp-json/`, `/wp-json/wp/v2` and `/?rest_route=/wp/v2/posts` are supported. Prefix paths with `/sites/SLUG` for a subsite. Route discovery and `OPTIONS` describe the supported subset; they do not imply that the current credential may write.

For [posts](https://developer.wordpress.org/rest-api/reference/posts/) and [pages](https://developer.wordpress.org/rest-api/reference/pages/), the root and namespace indexes distinguish collections, single items, revisions and autosaves. Use `?context=help` on the index or [OPTIONS](https://developer.wordpress.org/reference/functions/rest_handle_options_request/) on a concrete route to inspect the implemented response schema and argument defaults. Schema coverage is partial; no support for upstream batch requests or arbitrary plugin schemas is implied. A request to `OPTIONS /wp-json/wp/v2/posts` advertises GET and POST, but the [Allow header](https://developer.wordpress.org/reference/functions/rest_send_allow_header/) lists only GET for a guest. If no method is permitted, the header is omitted. A cookie without its REST nonce counts as anonymous for reads.

Create with POST on the collection. PUT and PATCH require an item ID; unsupported route/method combinations return `404 rest_no_route`. The Rust editor also supports deleting your own working copy and POST to an explicit history item's `/restore` route. [Revision removal](https://developer.wordpress.org/rest-api/reference/post-revisions/) is permanent: DELETE requires `?force=true` and otherwise returns `501 rest_trash_not_supported`. An empty `_fields=` leaves the authorized response unfiltered.

Read-only examples, relative to the site:

```text
/wp-json/wp/v2/posts?per_page=5&page=1&_fields=id,title.rendered,link
/wp-json/wp/v2/posts?_embed=author,wp:term&_fields=id,title,_links,_embedded
/wp-json/wp/v2/pages?parent=0&orderby=menu_order&order=asc
/wp-json/wp/v2/posts?categories[terms][]=2&categories[include_children]=true
/wp-json/wp/v2/posts?categories[terms]=2,3&categories[operator]=AND
/wp-json/wp/v2/posts?categories=2&tags=4&tax_relation=OR
/wp-json/wp/v2/posts?search=Tokyo&search_columns=post_title,post_excerpt
/wp-json/wp/v2/posts?include=4,2,8&orderby=include
/wp-json/wp/v2/search?type=post&subtype=post,page&search=Tokyo&_embed=self
/wp-json/wp/v2/search?type=term&subtype=category,post_tag
/wp-json/wp/v2/search?type=post-format
```

Encode brackets in clients that interpret them. Arrays can be supplied as comma-separated values, repeated `name[]` or numerically indexed keys in request order. Collection lists are capped at 100 elements; `per_page` is 1–100. A response includes `X-WP-Total` and `X-WP-TotalPages` on paged collections. Follow `Link` entries with `rel="prev"` and `rel="next"` rather than computing offsets from returned length. Links retain recognized public query filters and omit credentials, unrecognized keys, and oversized header values. For offset queries use the returned offset rather than mixing `offset` and `page`.

- `_fields` selects nested JSON paths, including through arrays. `_embed`, `_embed=1` or `_embed=true` enables linked resources. Name one or more relations to reduce the work: `author`, `wp:featuredmedia`, `wp:term`, `replies` or `up` where available. If combining with `_fields`, request `_links` and `_embedded` too. Related records use reduced public fields, not the caller’s editing view. Replies contain up to ten approved comments. Direct `context=embed` also uses a reduced view.
- Post filters support parent inclusion/exclusion, selected search columns, positive and negative taxonomy filters with optional hierarchical expansion (1,000 terms per expanded clause), `tax_relation=AND|OR` and a per-inclusion `operator=AND|OR` (default `OR`, the earlier Rust spelling `IN` is still accepted). Collection `OPTIONS` and discovery now describe the [pinned controller](../wp-includes/rest-api/endpoints/class-wp-rest-posts-controller.php) `oneOf` contract for `categories`, `tags` and each assigned native taxonomy, including each `_exclude` filter. Use either a simple list or structured keys for one qualifier. `include_children` exists only on hierarchical taxonomies; `operator` exists only on includes. Unsupported nested fields are rejected instead of silently returning an unfiltered list. Creation, update and response fields still use ID lists. With `AND`, each requested term must be directly assigned, including any descendants explicitly expanded. Existing read permissions, post type and status restrictions still apply outside these groups.
- Search comparisons use [Unicode NFKC](https://www.unicode.org/reports/tr15/) and lowercase in a connection-local function, not SQLite’s [ASCII-only `lower()`](https://sqlite.org/lang_corefunc.html#lower). For example `ｶﾞｲﾄﾞ` and `ガイド`, full-width Latin and ASCII, and canonically equivalent accents match. `%` and `_` stay literal. No accent removal, locale-specific collation or kana transliteration is implied. Stored text, URLs, authentication, equality filters and sort keys are unchanged. See `tests/unicode_search.rs`.
- `orderby=include` follows the requested ID ordering; `orderby=include_slugs` follows the slug list. For post and page collections, `orderby=relevance` requires a search term. [Core's search parser](../wp-includes/class-wp-query.php) is the reference for `tests/post_search.rs` and the stopword/token fixtures in `src/query/search.rs`. A space, tab, comma or plus separates required text fragments. They can occur in different selected columns; quote a phrase to keep its spaces. Exclude a fragment with ASCII `-`: `/wp-json/wp/v2/posts?search=blue%20%22city%20guide%22%20-draft`. Exclusions apply across all selected fields. The stock English stopwords, short ASCII tokens and fallback to a single phrase for zero or more than nine usable tokens match the pinned defaults. Operators are parsed before width normalization. Terms, comments and users still use one literal substring.
- On post-like REST collections (including pages and media), add `search_semantics=exact` to require **each parsed term** to equal a whole selected field after the same Unicode normalization. For example `/wp-json/wp/v2/posts?search=%22City%20Guide%22&search_columns=post_title&search_semantics=exact` selects the whole title “City Guide”, not “City Guide 2”. Without quotes `city guide` requires one field equal to “city” and another equal to “guide”. A negative term excludes only a whole-field match. Percent and underscore remain literal. The filter survives pagination; unrecognized modes are rejected. This follows the [pinned posts controller](../wp-includes/rest-api/endpoints/class-wp-rest-posts-controller.php) and query parser, not every MySQL collation or ranking rule. It does not change the stand-alone search endpoint or public search.
- Ordinary REST post collections and feeds default to date order. The public `?s=` archive and the post branch of `/wp/v2/search` default to relevance. Rank by the complete title phrase, all then any positive title fragments (below seven), then the excerpt and body phrase, then publication date and ID. A single positive term prioritizes titles; negated queries skip phrase bonuses. `order=asc` affects date/ID ties, not the relevance score. Public search links preserve an explicit `orderby=date|modified|title|ID` and `order=asc`. The PHP filters, locale-provided stopword translations, full MySQL collations and arbitrary `WP_Query` arguments are not implemented. Search supports published posts/pages and active custom types, active terms including empty terms, and nonstandard post formats used by visible published posts (with a `?post_format=` archive). Post search omits protected articles. Unregistered types and private statuses are not searched.

See [Term collections](REST-TERMS.md) for taxonomy-specific visibility, direct assignments, `hide_empty`, ordered inclusion, parent links and embedding. [Bulk actions](BULK-ADMIN.md) make individual version-checked requests; `DELETE` accepts a `version` precondition for posts and pages.

## Site design discovery

The admin-only native [design transfer](SITE-EDITOR.md#transfer-design) resource `/wp/v2/site-design-imports/transfer` supports GET, POST and a matching OPTIONS descriptor. This JSON API is intentionally separate from the [block theme ZIP](#block-theme-download).

This is an administrator-only subset of the pinned [template controller](../wp-includes/rest-api/endpoints/class-wp-rest-templates-controller.php), [template revisions](../wp-includes/rest-api/endpoints/class-wp-rest-template-revisions-controller.php), [template autosaves](../wp-includes/rest-api/endpoints/class-wp-rest-template-autosaves-controller.php), [global styles](../wp-includes/rest-api/endpoints/class-wp-rest-global-styles-controller.php) and [style revisions](../wp-includes/rest-api/endpoints/class-wp-rest-global-styles-revisions-controller.php).

- `templates` and `template-parts` expose collection, lookup by slug, item, validation-only preview, revision list/item/restore and private autosave list/item. `global-styles` exposes active-theme lookup, numeric item and revision list/item/restore. The matching `context=help` and `OPTIONS` definitions include method groups, supported arguments and schema. `Allow` names GET for both GET and HEAD. New writes to the collection must use POST, not PUT/PATCH. Lookups and version lists are read-only.
- Site-design source and even its route-specific OPTIONS are restricted to administrators. This project uses active-theme template identifiers like `paper//front-page` as the parent, with numeric native history and private working-copy IDs. These are not upstream post IDs. Deletion of a private copy, normalized preview, optimistic version guards and explicit revision restores are native features. No general file operations, arbitrary template registration, global style variation catalog, PHP callbacks or upstream editor interface is implied. See the [operator workflow](SITE-EDITOR.md#private-working-copies).

## Widgets, sidebars and widget types

See [block widget REST support](WIDGETS.md#rest-subset) for authenticated routes, supported source, ordering, deactivation and recovery limits. These are not PHP widget instances.

## Installed themes and the local recovery extension

[Themes](https://developer.wordpress.org/rest-api/reference/themes/) and the pinned [7.2 controller](../wp-includes/rest-api/endpoints/class-wp-rest-themes-controller.php) expose read operations. Under `/wp-json/wp/v2`, administrators can list `GET themes` and select `themes/{stylesheet}`. The collection accepts `status=active`, `status=inactive`, comma-separated and bracket arrays, returns counts in `X-WP-Total` and `X-WP-TotalPages`, and supports `_fields`. Users with the native equivalent of `edit_posts` (contributor or above) can request exactly `?status=active` or the active item. This does not grant access to inactive packages. Discovery with `context=help` and OPTIONS expose all twenty top-level theme keys in the pinned schema, plus three native metadata fields. Field names are not a guarantee of identical values. Theme rows link to themselves and their collection. The active row offers the same template slugs and part areas as the native site editor, not every upstream layout. These descriptors carry empty descriptions. The active `theme_supports` object is empty: PHP feature registrations do not run.

The native build has no PHP or WordPress version requirement, source author or project URLs, screenshot or tag metadata, so those values are blank. Packages flatten a converted child and parent into one installed unit; `template` and `stylesheet` identify that unit. Only an active custom package row returned to an administrator has `stylesheet_uri` and `template_uri`, pointing to its real versioned public asset base. No inactive directory is fabricated, and old files stop serving after a switch. Native builds do not identify as PHP block themes or advertise a global-styles post, theme ZIP export or arbitrary directory access.

These additions are **local**, not upstream WordPress endpoints:

- In an administrator response, `wpr_revision` identifies the stored custom package (none on built-ins). For a guarded switch, send `{"theme":"fieldnotes","theme_revision":"…","theme_expected_active":"paper"}` to `POST settings`. The two optional checks run in the same transaction as the switch. Omit `theme_revision` for a built-in target.
- `GET themes/{stylesheet}/wpr-revisions` returns current and previous package metadata and the active flag, not package source or executable assets. A null `previous` means no distinct usable prior package. `invalid_previous` identifies an unreadable or mismatched backup.
- `POST themes/{stylesheet}/wpr-rollback` accepts only `{"revision":"…","restore_revision":"…","active":true}` with the two stored SHA-256 values and the Boolean from the preceding review. Any mismatch with a still-valid pair is a 409. Read again after a change. There is no GET mutation, install or arbitrary file path. Both recovery endpoints require an interactive administrator session and a valid REST nonce; application passwords cannot access them. See [theme operations](THEMES.md#review-and-restore-a-previous-build).

## Local manifests, design review and network routes

The [7.2 plugin controller](../wp-includes/rest-api/endpoints/class-wp-rest-plugins-controller.php) is the reference for search, status filters and self links. `GET plugins` lists only this site's installed declarative manifests for administrators. Filter by `status=active`, `status=inactive`, a comma-separated or repeated `status[]` list, or the single native alias `any`. The case-sensitive `search` substring matches ID, name or version. Use `context=view` or `edit`; project fields with `_fields`. There is no remote catalog, PHP, network activation, manifest installation or uninstall over HTTP.

- Read `plugins/{id}` and review the returned definitions. POST, PUT or PATCH `{"status":"active","wpr_revision":"…"}` or the inactive equivalent. The optional SHA-256 token covers both manifest and activation state. A stale token returns 409; refresh and inspect before trying again. The admin screen always includes this guard. This is a content fingerprint, not a historical change counter or a credential. Legacy calls without the token are unconditional.
- `site-design-imports` is read only. The per-record review and promotion endpoint is `site-design-imports/{id}`. The separate `transfer` action exchanges native overrides, not the inert upstream records.
- The two native `network/sites` routes are available only to an authenticated main-site operator. Their OPTIONS entries distinguish provisioning from archive changes. Password parameters are write only and never resource properties. The [network policy](NETWORK.md) still applies.

Use `cargo test --test rest_controls --test network -- --nocapture` for the in-process route-to-OPTIONS check. It compares the native index with real handlers, **not** a PHP server; successful discovery is not a full method/role equivalence test.

## Local oEmbed provider and cards

Public, unprotected posts and pages advertise JSON and XML discovery links. A local consumer can request:

```text
GET /wp-json/oembed/1.0/embed?url=http%3A%2F%2F127.0.0.1%3A8787%2Fhello-world%2F&maxwidth=480
```

- Pass the absolute canonical permalink for the current site or its explicit `?p=ID` / `?page_id=ID` form. Subsites use their own `/sites/<slug>/wp-json/…` endpoint and URLs. No remote fetch, proxy, redirects, tracking parameters, authenticated previews, password grants or private media are used. Missing or nonpublic resources return the same 404.
- The [local provider](https://developer.wordpress.org/reference/classes/wp_oembed_controller/register_routes/) supports GET, HEAD, OPTIONS, `_fields`, JSON by default and `format=xml`. It follows the [core width rules](https://developer.wordpress.org/reference/functions/get_oembed_response_data/) (200–600px, 16:9 with a 200px minimum height) and reports an available public featured image at its original size.
- The rich response is a **static quotation** linking to the article and site. It deliberately does not expose an iframe, post body, third-party code or a separate interactive embed page. Existing framing protections stay in place. This differs from PHP's script-assisted embeds.
- Gutenberg `core/embed` blocks referring to the current site use that quotation and a plain-text caption. Classic `[embed]URL[/embed]` uses the same provider; width/height arguments are ignored for static quotations. Unresolved or external entries fall back to the saved block contents with normal sanitization. No video providers, arbitrary HTML, `/proxy`, attachment cards or automatic embedding of bare URLs.

Run `cargo test --test oembed` with a local build.

## Attachments and missing sizes

`OPTIONS /wp-json/wp/v2/media`, its item and its image-only edit and post-process routes describe the local [media controller](../wp-includes/rest-api/endpoints/class-wp-rest-attachments-controller.php) subset. The response's `media_type` distinguishes `image` from `file`; the **collection filter** accepts image, audio, video, application or text families. `mime_type` selects specific formats in the installed upload allowlist. Send comma-delimited values or repeated `[]` keys. Family and MIME filters form a union; a known family without a supported MIME type yields no matches. Default search includes the stored filename (not the discarded upload name); explicit `search_columns` restricts matching to the requested text columns. See the [media reference](https://developer.wordpress.org/rest-api/reference/media/).

In `context=edit` attachment responses include `missing_image_sizes`. For a complete, editable `inherit` image, send `POST /wp-json/wp/v2/media/{id}/post-process` with `{"action":"create-image-subsizes","version":5}`, substituting the current version. The version is a recommended optimistic lock; a stale version returns 409. Like the [upstream action](https://developer.wordpress.org/reference/classes/wp_rest_attachments_controller/post_process_item/), the response describes the updated attachment. Only absent, eligible thumbnail/medium/medium_large/large rows are inserted. No changes means no version increment. Full bytes, existing derivatives and metadata are not replaced. Concurrent changes cause a conflict, and storage failure rolls back all insertions. The separate `/edit` endpoint creates another attachment.

No remote fetch, arbitrary source paths, custom plugin sizes, EXIF restoration, animation support, PDF previews, batch uploads or replacement of damaged-but-present rows. A missing original needs the [attachment import workflow](MIGRATION.md), not post-processing.

## Users and public bylines

The edit-context capability projection currently covers 35 primitives across the five built-in roles. `OPTIONS /wp-json/wp/v2/users` lists their boolean properties and the same collection filter enum. `capabilities` describes supported actions at the role level. `extra_capabilities` records the one role name. Both are read-only. Neither supersedes ownership, publication state, network-operator checks, the operator-only CLI or authentication requirements. For example, an author can edit their own published article without being allowed to edit another author’s article. The registry intentionally omits unsupported operations such as installing arbitrary code or updating core.

`cargo test --test role_matrix` statically reads only the pinned [WordPress 7.2 role initialization declarations](../wp-admin/includes/schema.php). It compares all 175 role/capability cells with authenticated responses and all 35 filters, exercises representative REST writes, and verifies role withdrawal after restart. This is not a test of every action, a PHP authorization oracle or support for custom roles. See also [Roles and Capabilities](https://wordpress.org/documentation/article/roles-and-capabilities/).

- `GET /wp-json/wp/v2/users`, `users/{id}` and `users/me` distinguish public, owner and site administrator contexts. Discover their operations and parameter shapes via `OPTIONS` or `/wp-json/wp/v2?context=help`. The `Allow` header additionally reflects the current actor. A supported verb is not a promise that every field is editable. This implementation does not support self-deletion, and protects network operators; deleting another account requires an administrator, `force=true` and reassignment to a different author or higher role.
- Filter and paginate with `include`, `exclude`, `slug`, `has_published_posts=true` or a comma-separated list of public type names (e.g. `post,page`). `false` means no extra filter, **not** “has no posts.” Nonadministrators' collections and other people's public bylines always require a published, non-password-protected post of a supported public type. This intentionally stays stricter for contributors requesting `who=authors`, which filters to contributors and above. Guest author listings stay on ordinary `users` queries.
- Order by `id`, `name` (default), `slug` or `url`; `orderby=include` and `orderby=include_slugs` preserve the requested ID or slug list. Search matches display names and public slugs by default; `search_columns=name,slug,id` narrows or expands that set. The administrator-only columns `username` and `email` must be explicitly requested. Links are omitted on those private searches; use totals for paging.
- Only administrators may read the full `context=edit` collection, filter `roles` or `capabilities`, or order by `email` or `registered_date`. The native capability projection derives from each user's one site role. A capability list matches **any** of its supported values, intersected with other filters. Consult the endpoint schema for recognized capability names; no imported capability, PHP hook, custom role or cross-site authority is implied. Profile owners can still edit their own supported profile fields.
- [Application-password management](OPERATIONS.md#managing-application-passwords) is owner-only via an interactive session, including rename, `app_id`, individual and bulk revocation. A REST client can query `GET users/me/application-passwords/introspect` only for the credential authenticating that request. Key material appears only once on creation. Discovery does not grant access.

Reference: [Users](https://developer.wordpress.org/rest-api/reference/users/), [collection parameters](https://developer.wordpress.org/reference/classes/wp_rest_users_controller/get_collection_params/), [7.2 controller](../wp-includes/rest-api/endpoints/class-wp-rest-users-controller.php), [application passwords](https://developer.wordpress.org/rest-api/reference/application-passwords/). Regression coverage: `cargo test --locked --test rest_users --test user_profile --test app_passwords`.

## Comments and article links

[Comments](https://developer.wordpress.org/rest-api/reference/comments/) have separate collection and item schemas in `?context=help` and `OPTIONS`. The collection accepts GET and authenticated POST, not item updates. Signed-in writers may submit on a published, accessible article with open comments; anonymous submissions remain limited to the public site form. Moderation, edits and deletion require an editor. The `Allow` header describes the current actor at route level, not whether every possible post will accept a particular body. Pending, private and unavailable item IDs never receive an anonymous `Allow` header.

- Filter by `post`, `parent` and `parent_exclude`, including comma-delimited lists and zero for a top-level comment. Public filtering/ordering uses the visible parent: a hidden or cross-article parent is treated as zero. Use `context=edit` for the actual stored parent. Sort by `date`, `date_gmt`, `id`, `post`, `type`, `parent` or `include`. Explicit include ordering respects the supplied list and requires at least one ID. Other ties are resolved by ID. Dates are stored in UTC.
- `status` accepts comma-delimited values or repeated `status[]` keys. Use `approve` or `approved`, `hold` or `unapproved`, `spam`, `trash`, or `all` alone. Only editors may request non-public statuses, edit context, or an exact case-insensitive `author_email` filter. **Do not put personal data in public URLs or logs.** Address-filtered results keep pagination totals but omit pagination links to avoid reflecting or dropping a private filter. Author ID filters and explicit pingback/trackback filters require at least contributor. As before, no type filter lists ordinary comments, pingbacks and trackbacks; supply `type=comment` for just ordinary comments. Plugin notes and reactions remain excluded.
- Links use the current article permalink and visible `cpage` when appropriate. Public `_links` identify the collection, article (`up`), author with a public byline, visible parent (`in-reply-to`), and direct approved replies (`children`). Request `_embed=up,author,in-reply-to` for one-level public projections. Follow `children` explicitly: reply collections are not recursively embedded. `_fields` also gates these expansions.
- The public response does not include private author fields or raw comment text. This is a native subset, not a full comment controller: no editorial notes/reactions API, author reassignment, anonymous REST writes, moderation notifications, or external avatar service. Run `cargo test --test rest_comments --test comment_threads --test latest_blocks` on synthetic data.

### Reviewed moderation

The **Comments** screen (`/wp-admin/edit-comments.php`) uses the active administrator or editor profile language. Filter by status, type, post or author/content search, select up to one page (20), then confirm a single action. **Quick Edit** changes only the text; **Reply** posts as the signed-in moderator on an eligible comment. Replies must still meet the article's status, openness and thread-depth rules. Admin replies are published immediately; use **Hold** or **Move to Trash** to keep a comment out of the public list. Selecting a new status is not the same as restoring historical state. The admin screen never issues a permanent delete. See the [WordPress screen](https://wordpress.org/documentation/article/comments-screen/) and [upstream list controls](../wp-admin/includes/class-wp-comments-list-table.php).

Native extensions, not required fields on standard WordPress clients:

- An edit-context comment includes `can_reply` and a 64-character `version` covering the displayed moderation state. This is a comparison token, not an authorization credential or a monotonic revision number. Reverting all compared fields can reproduce it. It excludes email and URL. The UI does not request email, and always quotes raw comment text.
- Supply `version` to an edit or deletion and `parent_version` to a moderator reply to reject stale state with HTTP 409. A malformed token returns 400. Clients that omit the token retain existing behavior. Following a conflict, preserve any local edits, reload and review the current version before applying an action.
- The editor-only `POST /wp-json/wp/v2/comments/moderate` takes `{"status":"hold","items":[{"id":23,"version":"…"}]}`. Use a single target (`approved`, `hold`, `spam` or `trash`) and 1–20 distinct IDs with versions. No mixed operations or permanent removal. All entries must be discussion comments, pingbacks or trackbacks; plugin-private records are excluded. One write transaction validates every entry, rolls back on any error and returns `status`, `updated` (IDs) and `unchanged` (count) on success. This is not `/batch/v1`. The whole site or another page is never implicitly selected.

No author identity editing, emails, automatic spam scoring, or arbitrary plugin moderation actions.

## Transport

`_envelope` wraps REST JSON as `{"body":...,"status":...,"headers":{...}}`, including JSON errors. The outer response is HTTP 200; check the **inner** status. Only collection totals, pagination links, location, allowed methods and retry timing are eligible for the headers object. No cookies or authentication material are copied into it. HEAD still produces no body. Newly created resources that supply a self link advertise `Location`.

For clients unable to issue normal verbs, submit **POST** to the resource with one `X-HTTP-Method-Override` header or one `_method` query parameter (`PUT`, `PATCH`, or `DELETE`). The underlying endpoint still enforces the ordinary origin, authentication, nonce and role checks. Overrides on GET are refused, and no JavaScript callback/JSONP mode is provided.

The implementation is not a complete reproduction of WordPress schemas, compound queries, PHP hooks, route filters, error shapes, CORS, client discovery or provider-specific embed behavior. The [official global-parameter](https://developer.wordpress.org/rest-api/using-the-rest-api/global-parameters/), [pagination](https://developer.wordpress.org/rest-api/using-the-rest-api/pagination/) and [search](https://developer.wordpress.org/rest-api/reference/search-results/) references describe upstream, not a guarantee of full parity. See `tests/transport.rs` and `tests/rest.rs` for executable examples.

## Batch writes

`POST /wp-json/batch/v1` runs up to 25 local writes for an authenticated user. `OPTIONS` returns the request shape; inspect `endpoints[].allow_batch.v1` on the individual write endpoints. Use an interactive REST nonce or an application password on the **outer** request. `/?rest_route=/batch/v1` and outer `_envelope` also work. The inner paths start with `/wp/v2/` even for a subsite. No network request, cross-site dispatch, arbitrary header forwarding or nested batch occurs.

Example with only unpublished drafts; as usual, retries of a create are not idempotent:

```json
{
  "validation": "require-all-validate",
  "requests": [
    { "path": "/wp/v2/posts", "body": { "title": "Field journal", "status": "draft" } },
    { "method": "POST", "path": "/wp/v2/pages", "body": { "title": "About", "status": "draft" } }
  ]
}
```

- The maximum JSON body size is 2 MiB. The outer structure, supported write methods and maximum count are checked before execution. The allowed resources are posts, pages, reusable blocks, navigation menus, categories, tags, and active native post types and taxonomies. A post can include arrays of registered taxonomy IDs. The outer user's content and taxonomy permissions apply separately to every write. POST creates on a collection. POST, PUT and PATCH update an item identified by a numeric path suffix. DELETE targets items only; term deletion requires explicit `force=true`. Use the current post/page `version` on edits and deletes to detect conflicts. Pass deletion flags in the query **or** the body, not both. Other writes take fields only in the body. For credentials, metadata (including synchronization mode and extension fields), media, user changes and history operations, use the individual route instead.
- The outer status is **207**, not a success indication for every item. Inspect `responses` in request order; each entry carries `status`, selected headers and the actual endpoint's `body`. `normal` runs the eligible items even if another item has invalid parameters. `require-all-validate` first checks routes and supported argument shapes. If that phase fails it returns `failed: "validation"`, the offending errors and `null` for valid entries, with **no writes**. A malformed outer request is instead a single 400 or 413.
- This is **not an all-or-nothing transaction**. Permissions, object existence, conflicts, date and record constraints are enforced by the ordinary endpoint on each execution. Each successful item commits separately. A later failure does not undo it. Once 16 MiB of result bodies have accumulated, the crossing receipt is retained; further eligible entries return 413 without execution. Split larger batches. Never blindly resend a partially completed batch.
- Only an optional JSON `Accept` or `Content-Type` descriptor is recognized on a subrequest. Batch credentials, origin and site come only from the authenticated outer request. There is no general HTTP proxy, method tunneling inside a batch or automatic retry.

See the [WordPress Core framework](https://make.wordpress.org/core/2020/11/20/rest-api-batch-framework-in-wordpress-5-6/), [server reference](https://developer.wordpress.org/reference/classes/wp_rest_server/serve_batch_request_v1/) and [pinned 7.2 server source](../wp-includes/rest-api/class-wp-rest-server.php). The native allowlist is intentionally narrower. Regression coverage: `cargo test --locked --test rest_batch`.
