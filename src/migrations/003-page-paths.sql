-- SQLite's table rebuild procedure. Existing sites use an exclusive operator
-- upgrade with a verified backup and foreign_keys OFF on the migration handle.
-- The new-install path has no data yet. Neither path accepts schema extensions.
CREATE TEMP TABLE preserved_post_sequence AS
    SELECT coalesce(max(seq),0) AS seq FROM sqlite_sequence WHERE name='wp_posts';
CREATE TABLE wp_posts_v3 (
    ID INTEGER PRIMARY KEY AUTOINCREMENT,
    post_author INTEGER NOT NULL REFERENCES wp_users ON DELETE RESTRICT,
    post_date TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    post_content TEXT NOT NULL DEFAULT '', post_title TEXT NOT NULL DEFAULT '',
    post_excerpt TEXT NOT NULL DEFAULT '',
    post_status TEXT NOT NULL DEFAULT 'draft'
        CHECK(post_status IN ('publish','draft','pending','future','private','trash','inherit')),
    comment_status TEXT NOT NULL DEFAULT 'open' CHECK(comment_status IN ('open','closed')),
    ping_status TEXT NOT NULL DEFAULT 'closed' CHECK(ping_status IN ('open','closed')),
    post_name TEXT NOT NULL,
    post_modified TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    post_parent INTEGER NOT NULL DEFAULT 0,
    guid TEXT NOT NULL DEFAULT '', menu_order INTEGER NOT NULL DEFAULT 0,
    post_type TEXT NOT NULL, post_mime_type TEXT NOT NULL DEFAULT '',
    featured_media INTEGER NOT NULL DEFAULT 0, sticky INTEGER NOT NULL DEFAULT 0,
    version INTEGER NOT NULL DEFAULT 1, before_trash TEXT, template TEXT NOT NULL DEFAULT '',
    post_format TEXT NOT NULL DEFAULT 'standard'
);
INSERT INTO wp_posts_v3 SELECT * FROM wp_posts;
DROP TABLE wp_posts;
ALTER TABLE wp_posts_v3 RENAME TO wp_posts;
-- Preserve the high watermark even if the highest post ID has been deleted.
INSERT INTO sqlite_sequence(name,seq)
    SELECT 'wp_posts',seq FROM preserved_post_sequence
    WHERE NOT EXISTS(SELECT 1 FROM sqlite_sequence WHERE name='wp_posts');
UPDATE sqlite_sequence SET seq=max(seq,(SELECT seq FROM preserved_post_sequence))
    WHERE name='wp_posts';
DROP TABLE preserved_post_sequence;
CREATE INDEX post_search ON wp_posts(post_type,post_status,post_date DESC,ID DESC);
CREATE INDEX post_parents ON wp_posts(post_parent);
CREATE INDEX post_authors ON wp_posts(post_author);
CREATE UNIQUE INDEX post_flat_names ON wp_posts(post_type,post_name) WHERE post_type<>'page';
CREATE UNIQUE INDEX post_page_names ON wp_posts(post_parent,post_name) WHERE post_type='page';
CREATE INDEX post_slug_lookup ON wp_posts(post_name,post_type,post_parent);
PRAGMA user_version=3;
