//! Static PHP template recognition for the offline migrator. This is not an
//! interpreter. Only literal paths in the inventoried directory can be read.
use super::{Analyzer, Fault, LOCALIZE, PHP_CALL, Regex, Result, esc, slot};
use std::{collections::BTreeMap, fmt::Write, sync::LazyLock};

static PART: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r#"(?is)^\s*['"]([a-z0-9_-]+(?:/[a-z0-9_-]+)*)['"]\s*(?:,\s*(?:['"]([a-z0-9_-]*)['"]|((?:get_post_format|get_post_type)\s*\(\s*\)|get_theme_mod\s*\(\s*['"][a-z0-9_-]+['"]\s*,\s*['"][a-z0-9_-]+['"]\s*\))))?\s*$"#
).unwrap()
});
static STRUCTURE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<(/?)(main|section|div|article|aside)\b([^<>]*)>").unwrap());
static CLASS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)(?:^|\s)class\s*=\s*['"]([a-z0-9_ -]+)['"]"#).unwrap());

/// Build an equal-byte-length call mask. Quoted strings, inline prose and
/// comments cannot introduce fake function calls or parenthesis boundaries.
struct Region<'a> {
    code: &'a str,
    mask: String,
    ends: BTreeMap<usize, usize>,
    tail: &'a str,
}
fn region(source: &str) -> Result<Region<'_>> {
    let bytes = source.as_bytes();
    let mut mask = Vec::with_capacity(bytes.len().min(4096));
    let mut i = 0;
    let mut stack = Vec::new();
    let mut ends = BTreeMap::new();
    let bad = || Fault::bad("Unsupported or incomplete PHP literal. Review the template manually.");
    while i < bytes.len() {
        let rest = &bytes[i..];
        if rest.starts_with(b"?>") {
            break;
        }
        if rest.starts_with(b"<<<") {
            return Err(bad());
        }
        if rest.starts_with(b"/*") {
            let end = rest[2..]
                .windows(2)
                .position(|v| v == b"*/")
                .ok_or_else(bad)?;
            i += end + 4;
        } else if rest.starts_with(b"//") || rest.starts_with(b"#") {
            while i < bytes.len() && bytes[i] != b'\n' && !bytes[i..].starts_with(b"?>") {
                i += 1;
            }
        } else if matches!(bytes[i], b'\'' | b'"' | b'`') {
            let quote = bytes[i];
            i += 1;
            loop {
                if i >= bytes.len() {
                    return Err(bad());
                }
                let ch = bytes[i];
                i += 1;
                if ch == quote {
                    break;
                }
                if ch == b'\\' {
                    i += 1;
                }
            }
            mask.push(b'@');
        } else {
            match bytes[i] {
                b'(' if stack.len() >= 128 => return Err(bad()),
                b'(' => stack.push(i),
                b')' => {
                    if let Some(start) = stack.pop() {
                        ends.insert(start, i);
                    }
                }
                _ => {}
            }
            mask.push(bytes[i]);
            i += 1;
        }
        mask.resize(i, b' ');
    }
    let code = &source[..i];
    let tail = if i == bytes.len() {
        ""
    } else {
        &source[i + 2..]
    };
    Ok(Region {
        code,
        mask: String::from_utf8(mask).map_err(|_| bad())?,
        ends,
        tail,
    })
}

#[derive(Default)]
struct Piece {
    html: String,
    content: bool,
    parts: bool,
    conditional: bool,
}
impl Piece {
    fn emit(&mut self, a: &mut Analyzer, part: &str) {
        if self.content {
            a.generated_body = None;
            a.limit("Multiple classic content branches use one native content region.");
            return;
        }
        self.html.push_str(part);
        self.content = true;
    }
}

/// Rebuild just the ancestors of the proven content region. This prevents
/// copying the no-results branch or a second conditional loop into all pages.
fn skeleton(html: &str) -> Result<String> {
    let (before, after) = html
        .split_once("{{content}}")
        .ok_or_else(|| Fault::bad("No content marker."))?;
    if html.matches("{{sidebar}}").count() > 1 {
        return Err(Fault::bad(
            "Multiple sidebar calls; select one primary widget area manually.",
        ));
    }
    if after.contains("{{content}}") || before.rfind('<') > before.rfind('>') {
        return Err(Fault::bad(
            "Ambiguous content marker or a tag in a template attribute.",
        ));
    }
    let mut stack: Vec<(String, String)> = Vec::new();
    for cap in STRUCTURE.captures_iter(before) {
        let tag = cap[2].to_ascii_lowercase();
        if cap[1].is_empty() {
            if stack.len() > 48 {
                return Err(Fault::bad("Too many classic container ancestors."));
            }
            let classes = CLASS
                .captures(&cap[3])
                .map(|v| v[1].trim().to_owned())
                .filter(|v| v.len() < 512)
                .unwrap_or_default();
            stack.push((tag, classes));
        } else if let Some(idx) = stack.iter().rposition(|(v, _)| v == &tag) {
            stack.truncate(idx);
        }
    }
    let mut out = String::new();
    if before.contains("{{header}}") {
        out.push_str("{{header}}");
    }
    if before.contains("{{navigation}}") {
        out.push_str("{{navigation}}");
    }
    if before.contains("{{sidebar}}") {
        out.push_str("{{sidebar}}");
    }
    if before.contains("{{privacyPolicyLink}}") {
        out.push_str("{{privacyPolicyLink}}");
    }
    if before.contains("{{searchForm}}") {
        out.push_str("{{searchForm}}");
    }
    out.push_str("<main id=\"content\">");
    let mut count = 0;
    for (_, class) in stack {
        if !class.is_empty() {
            write!(out, "<div class=\"{}\">", esc(&class)).unwrap();
            count += 1;
        }
    }
    out.push_str("{{content}}");
    out.push_str(&"</div>".repeat(count));
    out.push_str("</main>");
    if after.contains("{{navigation}}") {
        out.push_str("{{navigation}}");
    }
    if after.contains("{{sidebar}}") {
        out.push_str("{{sidebar}}");
    }
    if after.contains("{{privacyPolicyLink}}") {
        out.push_str("{{privacyPolicyLink}}");
    }
    if after.contains("{{searchForm}}") {
        out.push_str("{{searchForm}}");
    }
    if after.contains("{{footer}}") {
        out.push_str("{{footer}}");
    }
    Ok(out)
}

/// In 404 templates there is normally no Loop. Anchor the native message
/// to a single statically recognized search form or first-level heading.
/// Keep layout ancestors, never ambiguous branches, PHP or arbitrary copy.
pub(super) fn missing_page(raw: &str) -> Result<String> {
    static HEADING: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)<h1(?:\s[^<>]*)?>").unwrap());
    let forms = raw.matches("{{searchForm}}").count();
    if forms == 1 {
        let with_slot = raw.replacen("{{searchForm}}", "{{content}}", 1);
        return Ok(skeleton(&with_slot)?.replacen("{{content}}", "{{content}}{{searchForm}}", 1));
    }
    if forms == 0 {
        let mut headings = HEADING.find_iter(raw);
        if let Some(start) = headings.next()
            && headings.next().is_none()
        {
            let mut with_slot = raw.to_owned();
            with_slot.insert_str(start.start(), "{{content}}");
            return skeleton(&with_slot);
        }
    }
    Err(Fault::bad("No single static 404 search form or heading."))
}

impl Analyzer {
    pub(super) fn classic(&mut self, file: &str) -> Result<String> {
        let item = self.classic_piece(file)?;
        self.body = item.content;
        Ok(item.html)
    }

    fn classic_piece(&mut self, file: &str) -> Result<Piece> {
        if self.visited.len() >= 10 || !self.visited.insert(file.into()) {
            return Err(Fault::bad(
                "Recursive or deeply nested classic template reference.",
            ));
        }
        let result = (|| {
            let source = self.src.read(file)?;
            self.remaining = self
                .remaining
                .checked_sub(source.len().max(128))
                .ok_or_else(|| Fault::bad("Classic template expansion budget exceeded."))?;
            let mut input = source.as_str();
            let mut output = Piece::default();
            while let Some((prefix, tail)) = input.split_once("<?") {
                if prefix.contains("{{") {
                    return Err(Fault::bad("Reserved template markers in source HTML."));
                }
                output.html.push_str(prefix);
                let tail = tail
                    .strip_prefix("php")
                    .or_else(|| tail.strip_prefix('='))
                    .unwrap_or(tail);
                let chunk = region(tail)?;
                self.classic_calls(file, &chunk, &mut output)?;
                input = chunk.tail;
            }
            if input.contains("{{") {
                return Err(Fault::bad("Reserved template markers in source HTML."));
            }
            output.html.push_str(input);
            if output.content && (output.parts || output.conditional || self.visited.len() > 1) {
                self.limit("Classic template parts and conditional branches retain structural classes around one native content slot; PHP conditions, alternate layouts and sidebar output require review.");
                output.html = skeleton(&output.html)?;
            }
            Ok(output)
        })();
        self.visited.remove(file);
        result
    }

    fn classic_calls(&mut self, file: &str, chunk: &Region<'_>, output: &mut Piece) -> Result<()> {
        let src = chunk.code.trim();
        let mask = chunk.mask.trim();
        if mask.is_empty() {
            return Ok(());
        }
        if let Some(local) = LOCALIZE.captures(src) {
            output.html.push_str(&esc(&local[1]));
            return Ok(());
        }
        if mask.contains("else") {
            output.conditional = true;
        }
        let mut matched = false;
        for call in PHP_CALL.captures_iter(&chunk.mask) {
            let span = call.get(0).unwrap();
            let prefix = chunk.mask[..span.start()].trim_end();
            let name = call[1].to_ascii_lowercase();
            if prefix.ends_with(['$', '\\'])
                || prefix.ends_with("->")
                || prefix.ends_with("::")
                || prefix.ends_with("function")
            {
                self.report
                    .dynamic_php
                    .insert(format!("{file}: non-global {name}()"));
                continue;
            }
            let Some(&end) = chunk.ends.get(&(span.end() - 1)) else {
                self.report
                    .dynamic_php
                    .insert(format!("{file}: incomplete {name}()"));
                continue;
            };
            let args = chunk.code[span.end()..end].trim();
            matched = true;
            match name.as_str() {
                "get_header" => output.html.push_str("{{header}}"),
                "get_footer" => output.html.push_str("{{footer}}"),
                "wp_nav_menu" => output.html.push_str("{{navigation}}"),
                "get_sidebar" if args.is_empty() => {
                    output.html.push_str("{{sidebar}}");
                    self.limit("get_sidebar() maps to the optional primary sidebar pattern. Review and assign a published pattern in Settings. No sidebar.php, conditional logic, dynamic_sidebar() or PHP hooks execute.");
                }
                "get_search_form" if args.is_empty() => {
                    output.html.push_str("{{searchForm}}");
                    self.limit("get_search_form() uses the site-scoped native search form; custom searchform.php and filters are not executed.");
                }
                "the_privacy_policy_link" if args.is_empty() => {
                    output.html.push_str("{{privacyPolicyLink}}")
                }
                "the_custom_logo" if args.is_empty() => output.html.push_str("{{siteLogo}}"),
                "twentyfourteen_list_authors"
                    if args.is_empty() && self.visited.len() == 1 && !output.content =>
                {
                    self.generated_body = Some(crate::themes::generated::Body::Contributors {});
                    output.emit(self, &slot("content"));
                    self.limit("The authors list is a native, local approximation: up to 100 contributors and no avatars or filters.");
                }
                "the_content" | "the_excerpt" => output.emit(self, &slot("content")),
                "get_template_part" => {
                    output.parts = true;
                    if let Some(part) = self.classic_part(file, args)? {
                        output.emit(self, &part.html);
                    }
                }
                "bloginfo" if matches!(args, "'name'" | "\"name\"") => {
                    output.html.push_str("{{siteTitle}}")
                }
                "bloginfo" if matches!(args, "'description'" | "\"description\"") => {
                    output.html.push_str("{{siteDescription}}")
                }
                "while" | "if" | "have_posts" | "the_post" | "the_title" | "the_permalink"
                | "the_date" | "the_author" | "the_post_thumbnail" | "post_class" | "wp_head"
                | "wp_footer" => {
                    self.limit(
                        "Classic loop fields are rendered by the native Rust article or archive.",
                    );
                }
                other => {
                    self.report.dynamic_php.insert(format!("{file}: {other}()"));
                }
            }
        }
        if !matched && !matches!(mask, "endif;" | "endwhile;" | "}" | "{") {
            self.report.dynamic_php.insert(file.into());
        }
        Ok(())
    }

    fn classic_part(&mut self, file: &str, args: &str) -> Result<Option<Piece>> {
        let Some(parts) = PART.captures(args) else {
            self.report.unresolved_template_parts.insert(format!(
                "{file}: dynamic or invalid get_template_part() arguments"
            ));
            return Ok(None);
        };
        let base = &parts[1];
        let variation = parts.get(2).map_or("", |m| m.as_str());
        if base.len() > 200
            || variation.len() > 100
            || variation == "none"
            || base.ends_with("-none")
        {
            self.report
                .unresolved_template_parts
                .insert(format!("{file}: alternate or unsupported template part"));
            return Ok(None);
        }
        let named = format!("{base}-{variation}.php");
        let candidate = if !variation.is_empty() && self.src.files.contains_key(&named) {
            named
        } else {
            format!("{base}.php")
        };
        if !self.src.files.contains_key(&candidate) {
            self.report
                .unresolved_template_parts
                .insert(format!("{file}: no local {candidate}"));
            return Ok(None);
        }
        if parts.get(3).is_some() {
            self.limit(format!(
                "{file}: dynamic template variant; inspected the {candidate} fallback only."
            ));
        }
        let body = self.classic_piece(&candidate)?;
        if !body.content {
            self.report.unresolved_template_parts.insert(format!(
                "{file}: {candidate} has no recognized post content"
            ));
            return Ok(None);
        }
        self.report
            .resolved_template_parts
            .insert(format!("{file} -> {candidate}"));
        Ok(Some(body))
    }
}
