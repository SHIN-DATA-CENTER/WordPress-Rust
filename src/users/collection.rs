//! Closed set of core capabilities, query columns and public byline types.
//! Role thresholds describe this server, not an arbitrary PHP capability store.
use super::{COLUMNS, User};
use crate::{
    auth::Role,
    data::{Data, Page},
    error::{Fault, Result},
    query::{self, Filter},
    web::{Ctx, paged},
};
use axum::response::Response;
use serde_json::Value;

pub(crate) const ROLES: &[Role] = &[
    Role::Subscriber,
    Role::Contributor,
    Role::Author,
    Role::Editor,
    Role::Administrator,
];
pub(crate) const CAPS: &[(&str, Role)] = &[
    ("read", Role::Subscriber),
    ("edit_posts", Role::Contributor),
    ("delete_posts", Role::Contributor),
    ("publish_posts", Role::Author),
    ("upload_files", Role::Author),
    ("edit_published_posts", Role::Author),
    ("delete_published_posts", Role::Author),
    ("edit_others_posts", Role::Editor),
    ("delete_others_posts", Role::Editor),
    ("edit_private_posts", Role::Editor),
    ("delete_private_posts", Role::Editor),
    ("read_private_posts", Role::Editor),
    ("edit_pages", Role::Editor),
    ("edit_others_pages", Role::Editor),
    ("edit_published_pages", Role::Editor),
    ("publish_pages", Role::Editor),
    ("delete_pages", Role::Editor),
    ("delete_others_pages", Role::Editor),
    ("delete_published_pages", Role::Editor),
    ("delete_private_pages", Role::Editor),
    ("edit_private_pages", Role::Editor),
    ("read_private_pages", Role::Editor),
    ("moderate_comments", Role::Editor),
    ("manage_categories", Role::Editor),
    ("manage_options", Role::Administrator),
    ("list_users", Role::Administrator),
    ("edit_users", Role::Administrator),
    ("create_users", Role::Administrator),
    ("delete_users", Role::Administrator),
    ("promote_users", Role::Administrator),
    ("switch_themes", Role::Administrator),
    ("edit_theme_options", Role::Administrator),
    ("activate_plugins", Role::Administrator),
    ("import", Role::Administrator),
    ("export", Role::Administrator),
];
pub(super) fn capabilities(role: Role) -> Value {
    Value::Object(
        CAPS.iter()
            .map(|&(key, min)| (key.into(), Value::Bool(role >= min)))
            .collect(),
    )
}
pub(crate) fn allowed(c: &Ctx, q: &Data) -> bool {
    if c.at_least(Role::Administrator) {
        return true;
    }
    q.text("context", "view") != "edit"
        && !q.has("roles")
        && !q.has("capabilities")
        && !matches!(q.text("orderby", "name"), "email" | "registered_date")
        && (q.text("who", "") != "authors" || c.at_least(Role::Contributor))
        && q.list("search_columns").is_ok_and(|cols| {
            cols.iter()
                .all(|name| !matches!(name.as_str(), "username" | "email"))
        })
}

pub(crate) fn publication(c: &Ctx, q: &Data, f: &mut Filter) -> Result<()> {
    // false means no additional filter. It never widens public visibility.
    let types = match q.0.get("has_published_posts") {
        None | Some(Value::Bool(false)) => None,
        Some(Value::Bool(true)) => Some(c.registry.public_types()),
        Some(Value::String(s)) if matches!(s.as_str(), "0" | "false" | "") => None,
        Some(Value::String(s)) if matches!(s.as_str(), "1" | "true") => {
            Some(c.registry.public_types())
        }
        Some(_) => {
            let names = q.list("has_published_posts")?;
            if names.is_empty() || names.iter().any(|kind| !c.registry.public(kind)) {
                return Err(Fault::bad("Select registered public post types."));
            }
            Some(names)
        }
    };
    if let Some(names) =
        types.or_else(|| (!c.at_least(Role::Administrator)).then(|| c.registry.public_types()))
    {
        f.any(
            "EXISTS(SELECT 1 FROM wp_posts p WHERE p.post_author=wp_users.ID
            AND p.post_type IN ({}) AND p.post_status='publish'
            AND NOT EXISTS(SELECT 1 FROM post_passwords WHERE post_id=p.ID))",
            names,
        );
    }
    Ok(())
}

fn filter_roles(q: &Data, f: &mut Filter) -> Result<()> {
    match q.text("who", "") {
        "" => {}
        "authors" => f.clause("role!='subscriber'"),
        _ => return Err(Fault::bad("Use who=authors.")),
    }
    let roles = q.list("roles")?;
    for name in &roles {
        Role::parse(name)?;
    }
    f.any("role IN ({})", roles);
    let caps = q.list("capabilities")?;
    if !caps.is_empty() {
        let mut minimum = Role::Administrator;
        for cap in caps {
            let (_, role) = CAPS
                .iter()
                .find(|(name, _)| *name == cap)
                .ok_or_else(|| Fault::bad("Unsupported capability."))?;
            minimum = minimum.min(*role);
        }
        f.any(
            "role IN ({})",
            ROLES
                .iter()
                .filter(|&&r| r >= minimum)
                .map(|r| r.as_str().to_owned())
                .collect(),
        );
    }
    Ok(())
}
pub(super) fn list(c: &Ctx, q: &Data, edit: bool) -> Result<Response> {
    if !allowed(c, q) {
        return Err(Fault::denied());
    }
    let mut f = Filter::default();
    publication(c, q, &mut f)?;
    filter_roles(q, &mut f)?;
    f.ids(q, "ID")?;
    let slugs = q.list("slug")?;
    f.any("user_nicename IN ({})", slugs.clone());
    let mut columns = Vec::new();
    for name in q.list("search_columns")? {
        let col = match name.as_str() {
            "id" => "CAST(ID AS TEXT)",
            "name" => "display_name",
            "slug" => "user_nicename",
            "username" => "user_login",
            "email" => "user_email",
            _ => return Err(Fault::bad("Invalid user search column.")),
        };
        if !columns.contains(&col) {
            columns.push(col);
        }
    }
    if columns.is_empty() {
        columns.extend(["display_name", "user_nicename"]);
    }
    f.search(q.text("search", ""), &columns)?;
    let dir = query::direction(q, "asc")?;
    let order = match q.text("orderby", "name") {
        "include" => f.explicit_order("ID", q.ids("include")?)?,
        "include_slugs" => f.explicit_order("user_nicename", slugs)?,
        name => {
            let col = match name {
                "id" => "ID",
                "name" => "display_name",
                "slug" => "user_nicename",
                "registered_date" => "user_registered",
                "email" => "user_email",
                "url" => "user_url",
                _ => return Err(Fault::bad("Invalid user ordering.")),
            };
            format!("{col} {dir}, ID ASC")
        }
    };
    let page = Page::new(q)?;
    let (total, items) = f.page(c.db, COLUMNS, "wp_users", &order, page, User::row)?;
    paged(
        q,
        page,
        total,
        items
            .iter()
            .map(|u| Ok(crate::rest::contextual(q, "user", u.json(c, edit)?)))
            .collect::<Result<Vec<_>>>()?,
    )
}
