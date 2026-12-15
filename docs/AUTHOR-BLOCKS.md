# Author, discussion and adjacent-post blocks

Use the standard [7.2 block attributes](../wp-includes/blocks/) in a post, page, or synced pattern. The native renderer never runs PHP or fetches an avatar.

```html
<!-- wp:post-author {"showAvatar":true,"avatarSize":48,"isLink":true,"showBio":true,"byline":"Written by"} /-->
<!-- wp:post-comments-link /-->
<!-- wp:post-navigation-link {"type":"previous","showTitle":true,"taxonomy":"category","arrow":"chevron"} /-->
<!-- wp:post-navigation-link {"type":"next","showTitle":true,"linkLabel":true,"arrow":"arrow"} /-->
```

- `core/post-author-name`, `core/post-author-biography` and `core/post-author` use display name, local author archive and biography only. These fields are plain text, not HTML, shortcodes or embeds. Use a public pen name and description if you do not want your account details to identify you.
- `core/avatar` renders local initials; the closest supported size from 24 to 160 pixels is used. Supplying `userId` requires at least one published, public, non-password-protected byline. Removed or unmapped explicit IDs render nothing; [WXR](MIGRATION.md) remaps known authors. No Gravatar, calls to a remote service, third-party scripts or email hashes. Linked author names and avatars stay in this tab.
- [Previous/next posts](https://developer.wordpress.org/reference/functions/get_adjacent_post/) follow publication time and ID within the same public type. An optional `taxonomy` requires a direct shared term. Private, inaccessible or protected neighbors are not offered; navigation is singular, not one pair per query result. `label`, `showTitle`, `linkLabel`, `%title` interpolation, arrow and chevron are supported as text, not arbitrary markup.
- [Comment links](COMMENT-THREADS.md) are present only when comments are open on an unprotected article. The count omits moderation, spam, and non-discussion records. Links use `#respond` for zero approved comments, otherwise `#comments`. English and Japanese use the site language.

The native renderer is a subset: no external avatars, custom filters, full theme styling, RTL-specific arrow swapping, alternate link targets or complete WordPress locale support. See `cargo test --test author_blocks`.
