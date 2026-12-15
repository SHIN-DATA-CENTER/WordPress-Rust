-- Adapted from wp-admin/includes/schema.php (WordPress 7.2).
-- Each SQLite file represents one site. All datetimes are UTC.
CREATE TABLE wp_options (
    option_id INTEGER PRIMARY KEY,
    option_name TEXT UNIQUE NOT NULL,
    option_value TEXT NOT NULL,
    autoload TEXT NOT NULL DEFAULT 'yes'
);
CREATE TABLE wp_users (
    ID INTEGER PRIMARY KEY AUTOINCREMENT,
    user_login TEXT COLLATE NOCASE UNIQUE NOT NULL,
    user_pass TEXT NOT NULL,
    user_nicename TEXT UNIQUE NOT NULL,
    user_email TEXT COLLATE NOCASE UNIQUE NOT NULL,
    user_url TEXT NOT NULL DEFAULT '',
    user_registered TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    display_name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    role TEXT NOT NULL CHECK(role IN ('administrator','editor','author','contributor','subscriber'))
);
CREATE TABLE wp_usermeta (
    umeta_id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES wp_users ON DELETE CASCADE,
    meta_key TEXT NOT NULL, meta_value TEXT NOT NULL
);
CREATE INDEX usermeta_lookup ON wp_usermeta(user_id, meta_key);
CREATE TABLE sessions (
    token_hash TEXT PRIMARY KEY,
    user_id INTEGER NOT NULL REFERENCES wp_users ON DELETE CASCADE,
    nonce TEXT NOT NULL,
    expires INTEGER NOT NULL
);
CREATE INDEX session_expiration ON sessions(expires);
CREATE TABLE app_passwords (
    uuid TEXT PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES wp_users ON DELETE CASCADE,
    name TEXT NOT NULL, token_hash TEXT UNIQUE NOT NULL, created TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    last_used TEXT, UNIQUE(user_id,name)
);
CREATE TABLE failed_logins (
    account TEXT PRIMARY KEY, attempts INTEGER NOT NULL, until INTEGER NOT NULL
);
CREATE TABLE wp_posts (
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
    post_format TEXT NOT NULL DEFAULT 'standard',
    UNIQUE(post_type,post_name)
);
CREATE INDEX post_search ON wp_posts(post_type,post_status,post_date DESC,ID DESC);
CREATE INDEX post_parents ON wp_posts(post_parent);
CREATE INDEX post_authors ON wp_posts(post_author);
CREATE TABLE wp_postmeta (
    meta_id INTEGER PRIMARY KEY, post_id INTEGER NOT NULL REFERENCES wp_posts ON DELETE CASCADE,
    meta_key TEXT NOT NULL, meta_value TEXT NOT NULL
);
CREATE INDEX postmeta_lookup ON wp_postmeta(post_id,meta_key);
CREATE TABLE revisions (
    id INTEGER PRIMARY KEY AUTOINCREMENT, post_id INTEGER NOT NULL REFERENCES wp_posts ON DELETE CASCADE,
    author INTEGER NOT NULL REFERENCES wp_users ON DELETE CASCADE,
    date TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP, title TEXT NOT NULL,
    content TEXT NOT NULL, excerpt TEXT NOT NULL, autosave INTEGER NOT NULL
);
CREATE INDEX revisions_lookup ON revisions(post_id,autosave,id);
CREATE UNIQUE INDEX one_autosave_per_user ON revisions(post_id,author) WHERE autosave = 1;
CREATE TABLE wp_terms (
    term_id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL,
    slug TEXT NOT NULL, term_group INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX slug_lookup ON wp_terms(slug);
CREATE TABLE wp_term_taxonomy (
    term_taxonomy_id INTEGER PRIMARY KEY,
    term_id INTEGER NOT NULL UNIQUE REFERENCES wp_terms ON DELETE CASCADE,
    taxonomy TEXT NOT NULL, description TEXT NOT NULL DEFAULT '', parent INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX term_type ON wp_term_taxonomy(taxonomy);
CREATE TABLE wp_termmeta (
    meta_id INTEGER PRIMARY KEY, term_id INTEGER NOT NULL REFERENCES wp_terms ON DELETE CASCADE,
    meta_key TEXT NOT NULL, meta_value TEXT NOT NULL
);
CREATE TABLE wp_term_relationships (
    object_id INTEGER NOT NULL REFERENCES wp_posts ON DELETE CASCADE,
    term_taxonomy_id INTEGER NOT NULL REFERENCES wp_term_taxonomy ON DELETE CASCADE,
    term_order INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(object_id,term_taxonomy_id)
);
CREATE INDEX term_reverse ON wp_term_relationships(term_taxonomy_id);
CREATE TABLE wp_comments (
    comment_ID INTEGER PRIMARY KEY AUTOINCREMENT,
    comment_post_ID INTEGER NOT NULL REFERENCES wp_posts ON DELETE CASCADE,
    comment_author TEXT NOT NULL, comment_author_email TEXT NOT NULL DEFAULT '',
    comment_author_url TEXT NOT NULL DEFAULT '', comment_date TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    comment_content TEXT NOT NULL,
    comment_approved TEXT NOT NULL CHECK(comment_approved IN ('approved','hold','spam','trash')),
    comment_type TEXT NOT NULL DEFAULT 'comment', comment_parent INTEGER NOT NULL DEFAULT 0,
    user_id INTEGER REFERENCES wp_users ON DELETE SET NULL
);
CREATE INDEX comment_posts ON wp_comments(comment_post_ID,comment_approved,comment_date);
CREATE TABLE wp_commentmeta (
    meta_id INTEGER PRIMARY KEY, comment_id INTEGER NOT NULL REFERENCES wp_comments ON DELETE CASCADE,
    meta_key TEXT NOT NULL, meta_value TEXT NOT NULL
);
CREATE TABLE media (
    attachment INTEGER PRIMARY KEY REFERENCES wp_posts ON DELETE CASCADE,
    filename TEXT NOT NULL UNIQUE, alt_text TEXT NOT NULL DEFAULT '',
    width INTEGER NOT NULL, height INTEGER NOT NULL, bytes BLOB NOT NULL
);
CREATE TABLE media_sizes (
    attachment INTEGER REFERENCES media ON DELETE CASCADE, size TEXT NOT NULL,
    filename TEXT NOT NULL UNIQUE, width INTEGER NOT NULL, height INTEGER NOT NULL,
    bytes BLOB NOT NULL, PRIMARY KEY(attachment,size)
);
PRAGMA user_version=1;
