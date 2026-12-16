//! Root and namespace discovery, following the pinned WP_REST_Server.
//! Only local links with an available reader are exposed. This describes
//! native routes, not a promise of compatibility with unimplemented APIs.
use super::{
    Ctx, Fault, HeaderValue, Http, Response, Result, Role, Selection, Value, abilities,
    diagnostics, json, ok,
};
use crate::{media, oembed, posts, themes};
use axum::http::Method;

const WP: &str = "wp/v2";
const EMBED: &str = "oembed/1.0";
const BLOCK_EDITOR: &str = "wp-block-editor/v1";

fn descriptor(c: &Ctx, ns: &str) -> Value {
    let mut args = json!({"context":{"default":"view","required":false}});
    if !ns.is_empty() {
        args["namespace"] = json!({"default":ns,"required":false});
    }
    json!({"namespace":ns,"methods":["GET"],"endpoints":[{"methods":["GET"],"args":args}],
        "_links":{"self":[{"href":format!("{}/wp-json/{ns}",c.base)}]}})
}
fn namespace(c: &Ctx, ns: &str, help: bool) -> Result<Value> {
    let mut routes = match ns {
        WP => super::wp_routes(c, help)?,
        diagnostics::NS => {
            let mut routes = json!({});
            diagnostics::register(&mut routes, help);
            routes
        }
        abilities::NS => {
            let mut routes = json!({});
            abilities::register(&mut routes, help);
            routes
        }
        EMBED => json!({(oembed::PATH):oembed::describe()}),
        BLOCK_EDITOR => {
            json!({(super::navigation_fallback::PATH):super::navigation_fallback::describe(help),
                (super::url_details::PATH):super::url_details::describe(help),
                (super::theme_export::PATH):super::theme_export::describe()})
        }
        _ => return Err(Fault::not_found()),
    };
    routes[format!("/{ns}")] = descriptor(c, ns);
    Ok(
        json!({"namespace":ns,"routes":routes,"_links":{"up":[{"href":format!("{}/wp-json/",c.base)}]}}),
    )
}

fn public_page(c: &Ctx, key: &str) -> Result<i64> {
    let id = c.opt(key, "0")?.parse::<i64>().unwrap_or_default();
    if id>0&&c.db.query_row(
        "SELECT EXISTS(SELECT 1 FROM wp_posts WHERE ID=? AND post_type='page' AND post_status='publish')",
        [id], |r|r.get::<_,bool>(0)
    )? {Ok(id)} else {Ok(0)}
}
fn root(c: &Ctx, r: &Http, help: bool) -> Result<Value> {
    let fields = r.q.list("_fields")?;
    let wants =
        |key: &str| fields.is_empty() || fields.iter().any(|f| f.split('.').next() == Some(key));
    let mut info = json!({
        "name":c.opt("blogname","")?,"description":c.opt("blogdescription","")?,
        "url":c.base,"home":c.base,"gmt_offset":c.clock.zone.hours(),
        "timezone_string":c.clock.zone.name(),"show_on_front":c.opt("show_on_front","posts")?,
        "page_for_posts":public_page(c,"page_for_posts")?,"page_on_front":public_page(c,"page_on_front")?,
        "namespaces":[WP,EMBED,BLOCK_EDITOR,abilities::NS,diagnostics::NS],"authentication":{}
    });
    if wants("routes") {
        let mut routes = super::wp_routes(c, help)?;
        for ns in ["", WP, EMBED, BLOCK_EDITOR, abilities::NS, diagnostics::NS] {
            routes[format!("/{ns}")] = descriptor(c, ns);
        }
        routes["/batch/v1"] = super::batch::describe();
        routes[oembed::PATH] = oembed::describe();
        routes[super::navigation_fallback::PATH] = super::navigation_fallback::describe(help);
        routes[super::url_details::PATH] = super::url_details::describe(help);
        routes[super::theme_export::PATH] = super::theme_export::describe();
        abilities::register(&mut routes, help);
        diagnostics::register(&mut routes, help);
        info["routes"] = routes;
    }
    if wants("_links") {
        info["_links"] = json!({"help":[{"href":"https://developer.wordpress.org/rest-api/"}]});
        if c.at_least(Role::Contributor) {
            let theme = themes::active(c.db)?;
            info["_links"]["wp:active-theme"] =
                json!([{"href":format!("{}/wp-json/wp/v2/themes/{}",c.base,theme.slug)}]);
        }
    }
    let select = Selection::from_query(&r.q)?;
    let embed = select.relation("wp:featuredmedia");
    if embed
        || ["site_logo", "site_icon", "site_icon_url", "_links"]
            .iter()
            .any(|key| wants(key))
    {
        media::branding::describe(c, &mut info, true)?;
    }
    if embed {
        // Keep the same ordered positions as the featuredmedia links, even
        // when the same published image fills both branding roles.
        let mut images = vec![];
        for key in ["site_logo", "site_icon"] {
            if let Some(id) = info[key].as_i64().filter(|n| *n > 0) {
                let p = posts::get(c.db, "attachment", id)?;
                if p.status != "inherit" || p.protected || !p.visible(c) {
                    return Err(Fault::not_found());
                }
                images.push(p.representation(c, false, &Selection::brief())?);
            }
        }
        if !images.is_empty() {
            info["_embedded"]["wp:featuredmedia"] = Value::Array(images);
        }
    }
    Ok(info)
}

pub(super) fn route(c: &Ctx, r: &Http, ns: &str) -> Result<Response> {
    if !r.read() {
        return Err(Fault::not_found());
    }
    let mut result = if r.method == Method::OPTIONS {
        descriptor(c, ns)
    } else {
        let snapshot = c.db.unchecked_transaction()?;
        let help = r.q.text("context", "view") == "help";
        let data = if ns.is_empty() {
            root(c, r, help)?
        } else {
            namespace(c, ns, help)?
        };
        snapshot.commit()?;
        data
    };
    if r.q.has("_fields") {
        result = r.q.project(result)?;
    }
    let mut response = ok(result);
    response
        .headers_mut()
        .insert("allow", HeaderValue::from_static("GET"));
    Ok(response)
}
