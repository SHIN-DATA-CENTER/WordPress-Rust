//! A PHP-free local font library. The collection is read-only. Per-site
//! installation and selection reference exact, licensed, bundled WOFF2
//! assets; requests cannot provide bytes, CSS, filenames or remote URLs.
mod catalog;
mod contract;
mod state;
pub(crate) use catalog::asset;
pub(crate) use contract::{ROOTS, available, register};

use crate::{
    auth::Role,
    data::Data,
    db,
    error::{Fault, Result},
    rest::Selection,
    web::{Ctx, Http, collection, created, ok},
};
use axum::{
    http::{HeaderValue, Method, header},
    response::Response,
};
use contract::Route::{self, *};
use serde_json::{Value, json};
use state::{Installed, Library, Variant};

pub(crate) fn settings(c: &Ctx, settings: &mut Value) -> Result<()> {
    if available(c) {
        Library::load(c)?.settings(settings);
    }
    Ok(())
}
pub(crate) fn configure(c: &Ctx, d: &Data) -> Result<()> {
    if !available(c) {
        return Err(Fault::bad("Font library unavailable."));
    }
    Library::load(c)?.select(c, d)
}
pub(crate) fn css(c: &Ctx) -> String {
    // Damaged library metadata must not take a public site offline or
    // escape as stylesheet text. Administrative reads still report failure.
    if !available(c) {
        return String::new();
    }
    Library::load(c)
        .and_then(|lib| lib.css(c))
        .unwrap_or_default()
}
fn face_json(c: &Ctx, library: &Library, item: &Installed, variant: &Variant) -> Result<Value> {
    let font = item.source()?;
    let base = format!("{}/wp-json/wp/v2/font-families/{}", c.base, item.id);
    let settings = variant.source(font)?.settings(c, font);
    Ok(
        json!({"id":variant.id,"parent":item.id,"theme_json_version":3,"font_face_settings":settings,
        "wpr_fonts_version":library.version,"_links":{
            "self":[{"href":format!("{base}/font-faces/{}",variant.id)}],
            "collection":[{"href":format!("{base}/font-faces")}],
            "up":[{"href":base}]}}),
    )
}
fn family_json(c: &Ctx, library: &Library, item: &Installed, embed: bool) -> Result<Value> {
    let font = item.source()?;
    let base = format!("{}/wp-json/wp/v2/font-families", c.base);
    let url = format!("{base}/{}", item.id);
    let ids: Vec<_> = item.faces.iter().map(|face| face.id).collect();
    let links: Vec<_> = ids
        .iter()
        .map(|id| json!({"href":format!("{url}/font-faces/{id}"),"embeddable":true}))
        .collect();
    let mut result = json!({"id":item.id,"theme_json_version":3,"font_family_settings":font.settings(),
        "font_faces":ids,"wpr_license":font.license_url(c),"wpr_fonts_version":library.version,
        "_links":{"self":[{"href":url}],"collection":[{"href":base}],"font_faces":links}});
    if embed && !item.faces.is_empty() {
        result["_embedded"] = json!({"font_faces":item.faces.iter().map(|f|face_json(c,library,item,f)).collect::<Result<Vec<_>>>()?});
    }
    Ok(result)
}
fn read(c: &Ctx, r: &Http, route: Route, library: &Library, slug: &str) -> Result<Response> {
    r.q.only("context", &["view", "edit", "embed"], "view")?;
    let embed = Selection::from_query(&r.q)?.relation("font_faces");
    let data = match route {
        Collections => return collection(&r.q, vec![catalog::collection(c)]),
        Collection if slug == "bundled" => catalog::collection(c),
        Collection => return Err(Fault::not_found()),
        Families => {
            return collection(
                &r.q,
                library
                    .families
                    .iter()
                    .map(|f| family_json(c, library, f, embed))
                    .collect::<Result<_>>()?,
            );
        }
        Family(id) => family_json(c, library, library.family(id)?, embed)?,
        Faces(id) => {
            let family = library.family(id)?;
            return collection(
                &r.q,
                family
                    .faces
                    .iter()
                    .map(|face| face_json(c, library, family, face))
                    .collect::<Result<_>>()?,
            );
        }
        Face(id, face) => {
            let family = library.family(id)?;
            face_json(c, library, family, family.variant(face)?)?
        }
    };
    Ok(ok(r.q.project(data)?))
}

fn posted(d: &Data, key: &str) -> Result<Value> {
    if d.number("theme_json_version", 3)? != 3 {
        return Err(Fault::bad("Only theme.json version 3 is supported."));
    }
    if d.0.keys().any(|field| {
        field != key
            && !(key == "font_family_settings" && field == "wpr_install_faces")
            && !matches!(
                field.as_str(),
                "theme_json_version" | "wpr_fonts_version" | "_wpnonce"
            )
    }) {
        return Err(Fault::bad(
            "Use a bundled font entry without uploaded files or extra parameters.",
        ));
    }
    let input =
        d.0.get(key)
            .and_then(Value::as_str)
            .filter(|s| s.len() <= 8192)
            .ok_or_else(|| Fault::bad("Supply JSON-encoded settings from the bundled catalog."))?;
    serde_json::from_str(input).map_err(|_| Fault::bad("Invalid JSON in font settings."))
}

fn add(c: &Ctx, r: &Http, route: Route, library: &mut Library) -> Result<Response> {
    if r.body.has("wpr_fonts_version") {
        library.ensure_version(&r.body)?;
    }
    let data = match route {
        Families => {
            let input = posted(&r.body, "font_family_settings")?;
            let font = catalog::FAMILIES
                .iter()
                .find(|font| font.settings() == input)
                .ok_or_else(|| {
                    Fault::bad("Use a bundled family without fontFace. Add each face separately.")
                })?;
            let id = library.install(font)?;
            if r.body.flag("wpr_install_faces", false)? {
                library.ensure_version(&r.body)?;
                for face in font.faces {
                    library.add_face(id, face)?;
                }
            }
            library.persist(c)?;
            family_json(c, library, library.family(id)?, false)?
        }
        Faces(id) => {
            let input = posted(&r.body, "font_face_settings")?;
            let font = library.family(id)?.source()?;
            let face = font
                .faces
                .iter()
                .find(|face| face.settings(c, font) == input)
                .ok_or_else(|| Fault::bad("Use a face from this site's bundled font family."))?;
            let key = library.add_face(id, face)?;
            library.persist(c)?;
            let family = library.family(id)?;
            face_json(c, library, family, family.variant(key)?)?
        }
        _ => return Err(Fault::not_found()),
    };
    let location = HeaderValue::from_str(
        data["_links"]["self"][0]["href"]
            .as_str()
            .ok_or_else(|| Fault::internal("Missing font URL"))?,
    )
    .map_err(Fault::internal)?;
    let mut result = created(r.q.project(data)?);
    result.headers_mut().insert(header::LOCATION, location);
    Ok(result)
}
fn remove(c: &Ctx, r: &Http, route: Route, library: &mut Library) -> Result<Response> {
    if !r.q.flag("force", false)? {
        return Err(Fault::bad("Font deletion requires force=true."));
    }
    library.ensure_version(&r.q)?;
    let (id, face, previous) = match route {
        Family(id) => (
            id,
            None,
            family_json(c, library, library.family(id)?, true)?,
        ),
        Face(id, face) => {
            let family = library.family(id)?;
            (
                id,
                Some(face),
                face_json(c, library, family, family.variant(face)?)?,
            )
        }
        _ => return Err(Fault::not_found()),
    };
    library.remove(id, face)?;
    library.persist(c)?;
    Ok(ok(r.q.project(
        json!({"deleted":true,"previous":previous,"wpr_fonts_version":library.version}),
    )?))
}

pub(crate) fn route(c: &Ctx, r: &Http, ep: &str, path: &[&str]) -> Result<Response> {
    let options = r.method == Method::OPTIONS;
    let Some(route) = Route::parse(ep, path) else {
        return if options {
            Ok(ok(json!([])))
        } else {
            Err(Fault::not_found())
        };
    };
    let slug = path.first().copied().unwrap_or("");
    let (mut response, allowed) = if options {
        let allowed =
            c.at_least(Role::Administrator) && route.can_read(c, &Library::load(c)?, slug);
        (ok(r.q.project(route.describe(true))?), allowed)
    } else {
        c.require(Role::Administrator)?;
        let result = if r.read() {
            read(c, r, route, &Library::load(c)?, slug)?
        } else if route.methods().contains(&r.method.as_str()) {
            db::atomic(c.db, || {
                let mut library = Library::load(c)?;
                if r.is_delete() {
                    remove(c, r, route, &mut library)
                } else {
                    add(c, r, route, &mut library)
                }
            })?
        } else {
            return Err(Fault::not_found());
        };
        (result, true)
    };
    if allowed {
        response.headers_mut().insert(
            header::ALLOW,
            HeaderValue::from_str(&route.methods().join(", ")).map_err(Fault::internal)?,
        );
    }
    Ok(response)
}
