//! Export a bounded subset of site designs as a conventional block theme.
//! Native JSON transfer is still required for lossless override round trips.
mod zip;
use super::{Active, archive, listing};
use crate::{
    error::{Fault, Result},
    layouts, styles,
    web::Ctx,
};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

const SEARCH: &str = r#"<!-- wp:search {"showLabel":false} /-->"#;
const TITLE: &str = "<!-- wp:post-title /-->";
const HEADER: &str = "<!-- wp:site-title /--><!-- wp:site-tagline /--><!-- wp:navigation /-->";
const FOOTER: &str = r#"<!-- wp:site-title {"level":0} /-->"#;

#[derive(Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Report {
    omitted_slots: BTreeSet<String>,
    moved_into_query: BTreeSet<String>,
    materialized_fallbacks: BTreeSet<String>,
}

// Use compiled, sanitized HTML only. A greater-than sign inside a quoted
// attribute must never make a placeholder look like text to the exporter.
fn structure(input: &str) -> Result<String> {
    let (mut tag, mut quote) = (false, 0);
    for b in input.bytes() {
        if tag && b == b'{' {
            return Err(Fault::conflict("Review template attributes before export."));
        }
        if quote != 0 {
            if b == quote {
                quote = 0;
            }
        } else if tag && matches!(b, b'\'' | b'"') {
            quote = b;
        } else if b == b'<' {
            tag = true;
        } else if b == b'>' {
            tag = false;
        }
    }
    if tag || input.contains("<!--") || input.contains("<?") {
        return Err(Fault::conflict("Review template structure before export."));
    }
    // Authored text cannot introduce a shortcode on the receiving site.
    Ok(input.replace('[', "&#91;").replace(']', "&#93;"))
}
fn heading(key: &str) -> String {
    let (name, level) = key.split_once(':').unwrap_or((key, "1"));
    // archive::parse already checked the suffix is one digit, 1 through 6.
    let property = match name {
        "archiveTitle" => r#""type":"archive","showPrefix":true"#,
        "archiveName" => r#""type":"archive","showPrefix":false"#,
        "searchTitle" => r#""type":"search","showSearchTerm":true"#,
        _ => r#""type":"search","showSearchTerm":false"#,
    };
    format!("<!-- wp:query-title {{{property},\"level\":{level}}} /-->")
}
fn pagination(key: &str) -> String {
    let (shape, style) = key.split_once(':').unwrap_or((key, "none"));
    let arrow = style.trim_end_matches("-icons");
    let labels = !style.ends_with("-icons");
    let mut out = format!(
        "<!-- wp:query-pagination {{\"paginationArrow\":\"{arrow}\",\"showLabel\":{labels}}} -->"
    );
    if shape != "queryNumbers" {
        out.push_str("<!-- wp:query-pagination-previous /-->");
    }
    if shape != "queryButtons" {
        out.push_str("<!-- wp:query-pagination-numbers /-->");
    }
    if shape != "queryNumbers" {
        out.push_str("<!-- wp:query-pagination-next /-->");
    }
    out.push_str("<!-- /wp:query-pagination -->");
    out
}
fn content(layout: &str, view: &str, single: bool) -> String {
    if single {
        let title = if layout.contains("{{pageTitle}}") {
            ""
        } else {
            TITLE
        };
        return format!("{title}<!-- wp:post-content /-->");
    }
    if view == "notFound" {
        let search = if layout.contains("{{searchForm}}") {
            ""
        } else {
            SEARCH
        };
        return format!(
            r#"<!-- wp:heading --><h2 class="wp-block-heading">404</h2><!-- /wp:heading -->{search}"#
        );
    }
    let total = if layout.contains("{{queryRange}}") {
        r#"<!-- wp:query-total {"displayType":"range-display"} /-->"#
    } else if layout.contains("{{queryTotal}}") {
        r#"<!-- wp:query-total {"displayType":"total-results"} /-->"#
    } else {
        ""
    };
    let control = layout
        .split("{{")
        .skip(1)
        .filter_map(|s| s.split_once("}}"))
        .map(|(key, _)| key)
        .find(|key| listing::parse(key).is_some())
        .unwrap_or("queryPagination");
    let nav = pagination(control);
    format!(
        r#"<!-- wp:query {{"query":{{"inherit":true}}}} --><div class="wp-block-query">{total}<!-- wp:post-template --><!-- wp:post-title {{"isLink":true}} /--><!-- wp:post-excerpt /--><!-- /wp:post-template -->{nav}</div><!-- /wp:query -->"#
    )
}

fn convert(
    layout: &str,
    view: &str,
    part: bool,
    single: bool,
    report: &mut Report,
) -> Result<String> {
    let html = structure(layout)?;
    let is_list = !single && !part && view != "notFound";
    let mut unknown = false;
    let output = super::expand(&html, part, |key| {
        match key {
            "content" => return content(&html, view, single),
            "header" if part => HEADER,
            "footer" if part => FOOTER,
            "header" => r#"<!-- wp:template-part {"slug":"header"} /-->"#,
            "footer" => r#"<!-- wp:template-part {"slug":"footer"} /-->"#,
            "siteLink" => "<!-- wp:site-title /-->",
            "siteTitle" => r#"<!-- wp:site-title {"isLink":false,"level":0} /-->"#,
            "siteLogo" => "<!-- wp:site-logo /-->",
            "siteLogoImage" => r#"<!-- wp:site-logo {"isLink":false} /-->"#,
            "siteDescription" => "<!-- wp:site-tagline /-->",
            "navigation" => "<!-- wp:navigation /-->",
            "searchForm" => SEARCH,
            "loginOut" => "<!-- wp:loginout /-->",
            "pageTitle" if single => TITLE,
            "archiveDescription" if is_list => "<!-- wp:term-description /-->",
            _ if archive::parse(key).is_some() && is_list => return heading(key),
            _ if listing::parse(key).is_some() || matches!(key, "queryRange" | "queryTotal") => {
                if is_list {
                    report.moved_into_query.insert(format!("{view}:{key}"));
                } else {
                    report.omitted_slots.insert(format!("{view}:{key}"));
                }
                ""
            }
            _ if matches!(
                key,
                "year" | "pageTitle" | "privacyPolicyLink" | "sidebar" | "archiveDescription"
            ) || archive::parse(key).is_some() =>
            {
                report.omitted_slots.insert(format!("{view}:{key}"));
                ""
            }
            _ => {
                unknown = true;
                ""
            }
        }
        .to_owned()
    })?;
    if unknown || output.contains("{{") {
        return Err(Fault::conflict(
            "Unresolved layout. Review this theme before export.",
        ));
    }
    if output.trim().is_empty() {
        report.omitted_slots.insert(format!("{view}:empty"));
        return Ok(
            r#"<!-- wp:group --><div class="wp-block-group"></div><!-- /wp:group -->"#.into(),
        );
    }
    Ok(output)
}
fn project(c: &Ctx, theme: &Active) -> Result<BTreeMap<String, String>> {
    let slug = &theme.slug;
    let mut files = BTreeMap::new();
    let mut report = Report::default();
    let static_front = c.opt("show_on_front", "posts")? == "page";
    for (name, view) in
        layouts::template_views().chain([("header", "header"), ("footer", "footer")])
    {
        let part = matches!(name, "header" | "footer");
        let folder = if part { "parts" } else { "templates" };
        let change = layouts::selected(c.db, slug, name)?;
        if let Some(raw) = change.raw {
            // Rendering can fall back from damaged overrides. Never silently
            // replace one with the default when exporting an administrator's work.
            layouts::compile(&raw, part)
                .map_err(|_| Fault::conflict("Unreadable published template."))?;
        } else if theme.exact(view).is_none() {
            report.materialized_fallbacks.insert(name.into());
        }
        let route = if view == "front" && static_front {
            "front-static"
        } else {
            view
        };
        let layout = layouts::resolve(c.db, theme, route)?;
        let single = matches!(
            view,
            "page" | "single" | "singular" | "privacyPolicy" | "attachment"
        ) || view == "front" && static_front;
        files.insert(
            format!("{folder}/{name}.html"),
            convert(&layout, view, part, single, &mut report)?,
        );
    }
    let mut config = styles::for_export(c, slug)
        .map_err(|_| Fault::conflict("Unreadable published global styles."))?;
    config["version"] = json!(3);
    config["templateParts"] = json!([
        {"name":"header","title":"Header","area":"header"},{"name":"footer","title":"Footer","area":"footer"}
    ]);
    files.insert("theme.json".into(), config.to_string());
    files.insert("style.css".into(),format!("/*\nTheme Name: WordPress Rust Export - {slug}\nDescription: Block theme projection. Review wpr-export.json and NOTICE.txt before use.\nVersion: 1.0\n*/\n"));
    files.insert(
        "license.txt".into(),
        include_str!("../../license.txt").into(),
    );
    let mut notice = String::from(
        "Generated by WordPress Rust (GPL-2.0-or-later). See license.txt for the generator license. Authored material retains its original terms. Review before distribution.\n",
    );
    let mut omissions = json!({"customTemplates":0,"starterPatterns":0,"assets":0});
    if let Some(p) = &theme.source {
        notice.push_str(&format!(
            "\nSource theme: {} {}\nAuthor: {}\n\n{}",
            p.name, p.version, p.author, p.notice
        ));
        omissions = json!({"customTemplates":p.custom_templates.len(),"starterPatterns":p.patterns.len(),"assets":p.assets.len()});
    }
    files.insert("NOTICE.txt".into(), notice);
    let manifest = json!({
        "format":"wpr-block-projection/v1","theme":slug,"frontPage":if static_front{"page"}else{"posts"},
        "roundTrip":false,"layout":report,"omittedPackageCounts":omissions,
        "review":["Resolved built-in views, not a faithful copy of a native package. Check target reading settings.",
            "Review static template text, navigation, query cards, structural HTML, header/footer and appearance.",
            "No scripts, native CSS, font files, images, widget data, custom assignments or starter patterns.",
            "No posts, users, media library, menu contents, editor history, private working copies or PHP."]
    });
    files.insert("wpr-export.json".into(), manifest.to_string());
    Ok(files)
}

pub(crate) fn export(c: &Ctx) -> Result<(String, Vec<u8>)> {
    let tx = c.db.unchecked_transaction()?;
    let chosen = c.opt("stylesheet", "paper")?;
    let theme = super::load(c.db, &chosen)
        .map_err(|_| Fault::conflict("Repair the active theme before exporting."))?;
    let files = project(c, &theme)?;
    tx.commit()?;
    Ok((format!("wpr-{chosen}.zip"), zip::build(&chosen, files)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slots_are_never_inserted_inside_attributes() {
        for source in [
            r#"<span title="> {{siteTitle}}">bad</span>"#,
            r#"<span title='> {{siteTitle}}'>bad</span>"#,
        ] {
            assert!(structure(source).is_err());
        }
        assert_eq!(
            structure("<span>[literal]</span>{{content}}").unwrap(),
            "<span>&#91;literal&#93;</span>{{content}}"
        );
    }
}
