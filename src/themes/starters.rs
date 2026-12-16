//! V1 theme starter patterns contain typed editorial content, never arbitrary
//! layout HTML, dynamic data bindings, query strings, scripts or callbacks.
use super::{Deserialize, Fault, HashSet, Result, Serialize, esc, valid_slug};
use std::fmt::Write as _;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Starter {
    pub(crate) slug: String,
    pub(crate) title: String,
    pub(crate) blocks: Vec<Line>,
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum Line {
    Heading {
        level: u8,
        text: String,
    },
    Paragraph {
        text: String,
    },
    Link {
        text: String,
        href: String,
    },
    Button {
        text: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        href: String,
    },
    Details {
        summary: String,
        text: String,
        #[serde(default)]
        open: bool,
    },
    Search(Search),
    Image {
        file: String,
        sha256: String,
        alt: String,
    },
    Separator {},
}

/// An inert core Search marker, not a URL, callback, raw form or list
/// of query fields. The renderer supplies the current site's action.
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Search {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    label: String,
    #[serde(default = "show")]
    show_label: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    placeholder: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    button_text: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    aria_label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    tag_name: String,
    #[serde(default)]
    button_use_icon: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    button_position: String,
}
fn show() -> bool {
    true
}
impl Search {
    fn valid(&self) -> bool {
        matches!(self.tag_name.as_str(), "" | "form" | "search")
            && matches!(
                self.button_position.as_str(),
                "" | "button-outside" | "no-button"
            )
            && !(self.button_position == "no-button" && self.button_use_icon)
            && [
                &self.label,
                &self.button_text,
                &self.placeholder,
                &self.aria_label,
            ]
            .iter()
            .all(|s| s.is_empty() || (plain(s, 640) && s.chars().count() <= 160))
    }
    fn marker(&self) -> String {
        let attrs = serde_json::to_string(self)
            .expect("text and flags")
            .replace("--", r"\u002d\u002d")
            .replace('&', r"\u0026")
            .replace('<', r"\u003c")
            .replace('>', r"\u003e");
        format!("<!-- wp:search {attrs} /-->")
    }
}

pub(crate) fn destination(value: &str) -> bool {
    if value.is_empty() || value.len() > 512 {
        return false;
    }
    let safe = |x: char| x.is_alphanumeric() || matches!(x, '-' | '_' | '.' | '~');
    let (path, fragment) = value.split_once('#').unwrap_or((value, ""));
    if !fragment.chars().all(safe) {
        return false;
    }
    if path.is_empty() {
        return value.starts_with('#');
    }
    path.starts_with('/')
        && !path.contains("//")
        && path
            .split('/')
            .all(|part| !matches!(part, "." | "..") && part.chars().all(safe))
}
fn plain(s: &str, max: usize) -> bool {
    !s.trim().is_empty()
        && s.len() <= max
        && !s.chars().any(char::is_control)
        && !s.contains(['<', '>', '[', ']'])
        && !s.contains("{{")
        && !s.contains("}}")
}
pub(crate) fn validate(items: &[Starter]) -> Result<()> {
    let mut names = HashSet::new();
    let mut files = super::BTreeMap::new();
    if items.len() > 24 {
        return Err(Fault::bad("At most 24 starter patterns are supported."));
    }
    let mut bytes = 0;
    for item in items {
        if !valid_slug(&item.slug)
            || !names.insert(&item.slug)
            || !plain(&item.title, 180)
            || item.blocks.is_empty()
            || item.blocks.len() > 32
        {
            return Err(Fault::bad("Invalid starter pattern registration."));
        }
        let mut words = false;
        for block in &item.blocks {
            let valid = match block {
                Line::Heading { level, text } => (1..=6).contains(level) && plain(text, 512),
                Line::Paragraph { text } => plain(text, 2048),
                Line::Link { text, href } => plain(text, 512) && destination(href),
                Line::Button { text, href } => {
                    plain(text, 512) && (href.is_empty() || destination(href))
                }
                Line::Details { summary, text, .. } => plain(summary, 512) && plain(text, 2048),
                Line::Search(form) => form.valid(),
                Line::Image { file, sha256, alt } => {
                    super::images::mime(file).is_some()
                        && sha256.len() == 64
                        && sha256
                            .bytes()
                            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
                        && (alt.is_empty() || plain(alt, 512))
                        && files.insert(file, sha256).is_none_or(|prev| prev == sha256)
                        && files.len() <= super::images::COUNT
                }
                Line::Separator {} => continue,
            };
            if !valid {
                return Err(Fault::bad(
                    "Invalid starter text, heading, image or destination.",
                ));
            }
            words = true;
        }
        bytes += item.body().len();
        if !words || bytes > 96 * 1024 {
            return Err(Fault::bad(
                "Starter patterns require content and at most 96 KiB of markup.",
            ));
        }
    }
    Ok(())
}
impl Starter {
    pub(crate) fn placeholders(&self) -> usize {
        self.blocks
            .iter()
            .filter(|line| match line {
                Line::Button { href, .. } | Line::Link { href, .. } => {
                    href.is_empty() || href == "#"
                }
                _ => false,
            })
            .count()
    }
    pub(crate) fn images(&self) -> impl Iterator<Item = (&str, &str, &str)> {
        self.blocks.iter().filter_map(|line| match line {
            Line::Image { file, sha256, alt } => {
                Some((file.as_str(), sha256.as_str(), alt.as_str()))
            }
            _ => None,
        })
    }
    pub(crate) fn body(&self) -> String {
        self.render(&super::BTreeMap::new())
    }
    pub(crate) fn render(&self, images: &super::BTreeMap<String, (i64, String)>) -> String {
        let mut output = String::new();
        for (i, block) in self.blocks.iter().enumerate() {
            if i > 0 {
                output.push_str("\n\n");
            }
            match block{
                Line::Heading{level,text}=>{
                    let attr=if *level==2{String::new()}else{format!(r#" {{"level":{level}}}"#)};
                    write!(output,"<!-- wp:heading{attr} -->\n<h{level} class=\"wp-block-heading\">{}</h{level}>\n<!-- /wp:heading -->",esc(text)).unwrap();
                }
                Line::Paragraph{text}=>write!(output,"<!-- wp:paragraph -->\n<p>{}</p>\n<!-- /wp:paragraph -->",esc(text)).unwrap(),
                Line::Link{text,href}=>write!(output,"<!-- wp:paragraph -->\n<p><a href=\"{}\">{}</a></p>\n<!-- /wp:paragraph -->",esc(href),esc(text)).unwrap(),
                Line::Button{text,href}=>{
                    let url=if href.is_empty(){String::new()}else{format!(r#" href="{}""#,esc(href))};
                    write!(output,"<!-- wp:buttons -->\n<div class=\"wp-block-buttons\"><!-- wp:button -->\n<div class=\"wp-block-button\"><a class=\"wp-block-button__link wp-element-button\"{url}>{}</a></div>\n<!-- /wp:button --></div>\n<!-- /wp:buttons -->",esc(text)).unwrap();
                }
                Line::Details{summary,text,open}=>{
                    let (attr,expanded)=if *open{(r#" {"showContent":true}"#," open")}else{("","")};
                    write!(output,"<!-- wp:details{attr} -->\n<details class=\"wp-block-details\"{expanded}><summary>{}</summary><!-- wp:paragraph -->\n<p>{}</p>\n<!-- /wp:paragraph --></details>\n<!-- /wp:details -->",esc(summary),esc(text)).unwrap();
                }
                Line::Search(form)=>output.push_str(&form.marker()),
                Line::Image{sha256,alt,..}=>{
                    // No approval yet: count a conservative placeholder toward
                    // package limits, never return placeholder markup to clients.
                    if let Some((id,url))=images.get(sha256){
                        write!(output,"<!-- wp:image {{\"id\":{id},\"sizeSlug\":\"full\",\"linkDestination\":\"none\"}} -->\n<figure class=\"wp-block-image size-full\"><img src=\"{}\" alt=\"{}\" class=\"wp-image-{id}\"/></figure>\n<!-- /wp:image -->",esc(url),esc(alt)).unwrap();
                    }else{
                        output.push_str(&" ".repeat(1024+esc(alt).len()));
                    }
                }
                Line::Separator{}=>output.push_str("<!-- wp:separator -->\n<hr class=\"wp-block-separator has-alpha-channel-opacity\"/>\n<!-- /wp:separator -->")
            }
        }
        output
    }
}
