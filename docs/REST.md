# Native REST client notes

This Rust implementation targets the [WordPress REST API](https://developer.wordpress.org/rest-api/) and the controllers in the pinned 7.2 snapshot. It does not proxy requests to a PHP server. Start with a disposable installation and the [authentication guide](OPERATIONS.md#http-and-rest). Credentials, passwords and nonces belong in private headers or forms, not URLs.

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
- Post filters support parent inclusion/exclusion, selected search columns, positive and negative taxonomy filters with optional hierarchical expansion (1,000 terms per expanded clause), `tax_relation=AND|OR` and a per-inclusion `operator=IN|AND`. Use either a simple list or structured keys for one qualifier. With `AND`, each requested term must be directly assigned, including any descendants explicitly expanded. Existing read permissions, post type and status restrictions still apply outside these groups.
- `orderby=include` follows the requested ID ordering; `orderby=include_slugs` follows the slug list. Native `relevance` is a title/excerpt/body ranking, not the full WordPress tokenization and collation algorithm. Search supports published posts/pages and active custom types, active terms including empty terms, and nonstandard post formats used by visible published posts (with a `?post_format=` archive). Post search omits protected articles. Unregistered types and private statuses are not searched.

See [Term collections](REST-TERMS.md) for taxonomy-specific visibility, direct assignments, `hide_empty`, ordered inclusion, parent links and embedding. [Bulk actions](BULK-ADMIN.md) make individual version-checked requests; `DELETE` accepts a `version` precondition for posts and pages.

## Transport

`_envelope` wraps REST JSON as `{"body":...,"status":...,"headers":{...}}`, including JSON errors. The outer response is HTTP 200; check the **inner** status. Only collection totals, pagination links, location, allowed methods and retry timing are eligible for the headers object. No cookies or authentication material are copied into it. HEAD still produces no body. Newly created resources that supply a self link advertise `Location`.

For clients unable to issue normal verbs, submit **POST** to the resource with one `X-HTTP-Method-Override` header or one `_method` query parameter (`PUT`, `PATCH`, or `DELETE`). The underlying endpoint still enforces the ordinary origin, authentication, nonce and role checks. Overrides on GET are refused, and no JavaScript callback/JSONP mode is provided.

The implementation is not a complete reproduction of WordPress schemas, compound queries, PHP hooks, route filters, error shapes, CORS, client discovery or provider-specific embed behavior. The [official global-parameter](https://developer.wordpress.org/rest-api/using-the-rest-api/global-parameters/), [pagination](https://developer.wordpress.org/rest-api/using-the-rest-api/pagination/) and [search](https://developer.wordpress.org/rest-api/reference/search-results/) references describe upstream, not a guarantee of full parity. See `tests/transport.rs` and `tests/rest.rs` for executable examples.
