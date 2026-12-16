# REST term collections

## Editing assignments

In the post editor use **Name or slug** → **Search**, then **Next** / **Previous** for pages of 100. The **Selected** view lists the choices captured when you open it. Uncheck and recheck within that view, then choose **Selected** again to refresh; **All** returns to the full list. Search does not submit your post. The same controls work for active custom taxonomies.

Only a deliberate post save applies changed relationships. The editor keeps the recorded order of retained IDs and appends new choices in selection order. A title-only edit does not rewrite an untouched taxonomy, including a migrated record with more than 100 existing choices. To change such a list, reduce it to at most 100 first. An ID that no longer resolves is marked **Unavailable** in the selected view, not quietly discarded. Clearing all categories selects the configured default category on save; clearing all tags removes the assignments. Neither relationship changes nor search terms are included in text-only automatic or local copies.

## Reading terms

Read categories, tags and **active** registered [custom taxonomies](EXTENSIONS.md) at `/wp-json/wp/v2/{rest_base}`. Resolve the REST base and associated post types via `/wp-json/wp/v2/taxonomies`: core `category` uses `categories`, `post_tag` uses `tags`, and a native taxonomy uses its registered identifier. Prefix paths with `/sites/SLUG` for a subsite. Examples (replace sample IDs):

```text
/wp-json/wp/v2/categories?parent=0&hide_empty=true&per_page=20
/wp-json/wp/v2/tags?search=tokyo&orderby=count&order=desc
/wp-json/wp/v2/tags?slug=west,east&orderby=include_slugs
/wp-json/wp/v2/categories?post=37&_embed=up&_fields=id,name,_embedded.up.name
/wp-json/wp/v2/genre?include=9,7&orderby=include
```

- `search` matches literal substrings of the name or slug. `slug` accepts a list, normalized like imported slugs. A nonempty `include` takes precedence over `exclude` for **terms**, following [WP_Term_Query](https://developer.wordpress.org/reference/classes/wp_term_query/__construct/). Lists support comma-separated values and repeated or indexed brackets; each is limited to 100 entries.
- `orderby` accepts `name` (default), `id`, `slug`, `description`, `term_group`, `count`, `include` and `include_slugs`. Use `order=asc` (default) or `desc`; the latter reverses explicit ID/slug order too. Explicit ordering requires the corresponding nonempty list. The stored group is normally zero; ordering support does not imply import of legacy group values.
- For hierarchical taxonomies, `parent` selects immediate children; zero selects roots. Flat taxonomies ignore the parameter. `hide_empty` defaults to false. When true, ancestors with published descendants remain visible, even when their **direct** published `count` is zero. This is evaluated before paging, so totals include the ancestors actually returned.
- `post=ID` selects **direct** assignments to a readable post of an associated type. A missing ID returns HTTP 400; a disallowed type or unreadable item returns 401 for anonymous readers or 403 for signed-in callers. Zero applies no post filter. An authorized caller can see terms on a draft even with `hide_empty=true`; drafts and private posts do not increase published counts. Published password-protected entries still expose their taxonomy, not their protected content. `context=edit` separately requires an editor or administrator.
- A category's `link` includes the complete [archive hierarchy](OPERATIONS.md#hierarchical-archive-links). The public archive includes descendants; the REST `post` relation remains a direct assignment.
- Follow `_links.about` for taxonomy details and `_links["wp:post_type"]` for the related post collections. A child includes an `up` link. `_embed=up` embeds its immediate parent in brief context, never recursively. Use [REST transport](REST.md) for `_fields`, `_envelope`, `Link`, `X-WP-Total` and `X-WP-TotalPages`. HEAD returns the paged headers without a body.

This is not a complete controller replica. The native API uses SQLite collation, its own slug normalization and role model, no PHP filters, no arbitrary taxonomy arguments and no custom term-meta schema. The shared paging contract supports `offset` even on hierarchical collections and rejects out-of-range pages after page one. Prefer `page` and `per_page` (1–100) for portable clients.

Reference: [categories](https://developer.wordpress.org/rest-api/reference/categories/), [tags](https://developer.wordpress.org/rest-api/reference/tags/), pinned [7.2 terms controller](../wp-includes/rest-api/endpoints/class-wp-rest-terms-controller.php) and [term query](../wp-includes/class-wp-term-query.php). Run `cargo test --locked --test term_collections` for synthetic site and subsite HTTP cases. No original PHP code runs.
