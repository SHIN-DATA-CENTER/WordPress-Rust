# WordPress 7.2 REST controller probes

**36 of 48 selected controller probes** have a local read path. This is **not** a percentage of WordPress, the REST API, or a compatibility score. It counts exactly one deliberately limited probe per matching controller source file. A collection read can pass with no rows; it says nothing about writes, secondary routes, schema equality or the behavior of third-party software.

The denominator is the set of `class-wp-rest-*-controller.php` files directly in the [pinned endpoint directory](../wp-includes/rest-api/endpoints/). This includes inherited and conditional controllers, and excludes the base class, unrepresented providers, other directories, theme or plugin registrations, native extensions, and additional routes for the same controller. The [registration code](../wp-includes/rest-api.php) and the pinned controllers are references, **not executed**. Some controllers share route shapes. A route in the PHP source is not evidence it is enabled on every installation.

Run `cargo test --locked --test rest_controller_matrix -- --nocapture`. The test parses the table below, compares the file set exactly, provisions an isolated site and a published post, and calls the Rust HTTP router with an interactive administrator session and anonymously. Positive rows require a local OPTIONS descriptor advertising GET, administrator GET 200, HEAD with matching status and no body, the listed top-level shape and the indicated anonymous GET/HEAD status. `list` means a JSON array. Other checks name a required object field. `{post}` and `{style}` are fixture IDs; the double slash in template IDs is significant. Paths are relative to `/wp-json/`.

For **gap** rows the test checks the selected path family is not advertised by the local administrator index. It does not send a network request, attempt a remote fetch, install anything or call an action. The example path is a pointer to the missing resource, not always a complete request. Native plugins are not PHP plugins. The design API, menus, widget areas and block renderer have narrower behavior than their namesakes; see [the client notes](REST.md) and [core acceptance gates](CORE-ACCEPTANCE.md).

| Pinned file stem between prefix and suffix | Local probe / reference path | Anonymous HTTP | Shape or gap |
|---|---|---:|---|
| `abilities-v1-categories` | `wp-abilities/v1/categories` | gap | No abilities category registry |
| `abilities-v1-list` | `wp-abilities/v1/abilities` | gap | No general abilities registry |
| `abilities-v1-run` | `wp-abilities/v1/abilities/{name}/run` | gap | No arbitrary ability execution |
| `application-passwords` | `wp/v2/users/me/application-passwords` | 401 | `list` |
| `attachments` | `wp/v2/media` | 200 | `list` |
| `autosaves` | `wp/v2/posts/{post}/autosaves` | 401 | `list` |
| `block-directory` | `wp/v2/block-directory/search` | gap | No remote directory lookup |
| `block-pattern-categories` | `wp/v2/block-patterns/categories` | 401 | `list` |
| `block-patterns` | `wp/v2/block-patterns/patterns` | 401 | `list` |
| `block-renderer` | `wp/v2/block-renderer/core/site-title` | 401 | `rendered` |
| `block-types` | `wp/v2/block-types/core/site-title` | 401 | `name` |
| `blocks` | `wp/v2/blocks` | 401 | `list` |
| `comments` | `wp/v2/comments` | 200 | `list` |
| `edit-site-export` | `wp-block-editor/v1/export` | gap | Native design transfer is not a WordPress ZIP |
| `entity-actions` | `wp/v2/entity-actions?kind=postType&name=page` | 401 | `actions` |
| `entity-fields` | `wp/v2/entity-fields?kind=postType&name=page` | 401 | `fields` |
| `font-collections` | `wp/v2/font-collections` | gap | No font collection registry |
| `font-faces` | `wp/v2/font-families/{font}/font-faces` | gap | No font face installation |
| `font-families` | `wp/v2/font-families` | gap | No font family resources |
| `global-styles` | `wp/v2/global-styles/themes/paper` | 401 | `id` |
| `global-styles-revisions` | `wp/v2/global-styles/{style}/revisions` | 401 | `list` |
| `icon-collections` | `wp/v2/icon-collections` | 401 | `list` |
| `icons` | `wp/v2/icons` | 401 | `list` |
| `menu-items` | `wp/v2/menu-items` | 401 | `list` |
| `menu-locations` | `wp/v2/menu-locations` | 401 | `primary` |
| `menus` | `wp/v2/menus` | 401 | `list` |
| `navigation-fallback` | `wp-block-editor/v1/navigation-fallback` | gap | Native header fallback is not this REST lookup |
| `pattern-directory` | `wp/v2/pattern-directory/patterns` | gap | No remote pattern directory |
| `plugins` | `wp/v2/plugins` | 401 | `list` |
| `post-statuses` | `wp/v2/statuses` | 200 | `publish` |
| `post-types` | `wp/v2/types` | 200 | `post` |
| `posts` | `wp/v2/posts` | 200 | `list` |
| `revisions` | `wp/v2/posts/{post}/revisions` | 401 | `list` |
| `search` | `wp/v2/search` | 200 | `list` |
| `settings` | `wp/v2/settings` | 401 | `title` |
| `sidebars` | `wp/v2/sidebars` | 401 | `list` |
| `site-health` | `wp-site-health/v1/tests/background-updates` | gap | Native site-health CLI is not this REST test |
| `taxonomies` | `wp/v2/taxonomies` | 200 | `category` |
| `template-autosaves` | `wp/v2/templates/paper//front-page/autosaves` | 401 | `list` |
| `template-revisions` | `wp/v2/templates/paper//front-page/revisions` | 401 | `list` |
| `templates` | `wp/v2/templates` | 401 | `list` |
| `terms` | `wp/v2/categories` | 200 | `list` |
| `themes` | `wp/v2/themes` | 401 | `list` |
| `url-details` | `wp-block-editor/v1/url-details` | gap | No arbitrary remote URL previews |
| `users` | `wp/v2/users` | 200 | `list` |
| `view-config` | `wp/v2/view-config?kind=postType&name=page` | 401 | `default_view` |
| `widget-types` | `wp/v2/widget-types` | 401 | `list` |
| `widgets` | `wp/v2/widgets` | 401 | `list` |
