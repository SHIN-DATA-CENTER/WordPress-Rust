//! A saved core/math block is not an arbitrary MathML permission for HTML.
//! Reconstruct a bounded presentation tree with literal element and attribute
//! names. Never run a TeX engine, pass through source HTML, or load a URL.
use super::{Block, Value, esc};
use roxmltree::{Document, Node, ParsingOptions};

const NS: &str = "http://www.w3.org/1998/Math/MathML";
const MAX_INPUT: usize = 64 * 1024;
const MAX_OUTPUT: usize = 128 * 1024;

fn formula<'a, 'doc>(root: Node<'a, 'doc>) -> Option<Node<'a, 'doc>> {
    let math = if root.has_tag_name("div")
        && root
            .attribute("class")?
            .split_ascii_whitespace()
            .any(|cl| cl == "wp-block-math")
    {
        let children = elements(root)?;
        if children.len() != 1 {
            return None;
        }
        children[0]
    } else {
        root
    };
    (name(math)? == "math").then_some(math)
}

fn name<'doc>(node: Node<'_, 'doc>) -> Option<&'doc str> {
    let tag = node.tag_name();
    if tag.namespace().is_some_and(|v| v != NS) {
        return None;
    }
    Some(tag.name())
}

fn elements<'a, 'doc>(node: Node<'a, 'doc>) -> Option<Vec<Node<'a, 'doc>>> {
    let mut list = Vec::new();
    for child in node.children() {
        if child.is_element() {
            list.push(child);
        } else if !child.is_text() || !child.text()?.trim().is_empty() {
            return None;
        }
    }
    Some(list)
}

fn text(node: Node<'_, '_>) -> Option<String> {
    let mut value = String::new();
    for child in node.children() {
        if !child.is_text() {
            return None;
        }
        value.push_str(child.text()?);
    }
    Some(value)
}

fn annotation(node: Node<'_, '_>) -> Option<String> {
    if name(node)? != "annotation" || node.attribute("encoding")? != "application/x-tex" {
        return None;
    }
    text(node)
}

fn presentation(node: Node<'_, '_>, depth: usize, out: &mut String) -> Option<()> {
    if depth > 32 || out.len() > MAX_OUTPUT {
        return None;
    }
    let tag = name(node)?;
    let parent = name(node.parent_element()?)?;
    // The spelling of the generated tag is always drawn from this allowlist;
    // identifiers, styles, links and source namespace declarations are never copied.
    let args = match tag {
        "mi" | "mn" | "mo" | "mtext" | "ms" => {
            let variant = if tag == "mi" && node.attribute("mathvariant") == Some("normal") {
                r#" mathvariant="normal""#
            } else {
                ""
            };
            out.push_str(&format!("<{tag}{variant}>{}</{tag}>", esc(&text(node)?)));
            return Some(());
        }
        "semantics" if parent == "math" => {
            let kids = elements(node)?;
            let primary = match &kids[..] {
                [one] => *one,
                [one, second] if annotation(*second).is_some() => *one,
                _ => return None,
            };
            return presentation(primary, depth + 1, out);
        }
        "mroot" | "mfrac" | "msup" | "msub" | "mover" | "munder" => Some(2),
        "msubsup" | "munderover" => Some(3),
        "mrow" | "msqrt" | "mtable" => None,
        "mtr" if parent == "mtable" => None,
        "mtd" if parent == "mtr" => None,
        _ => return None,
    };
    let kids = elements(node)?;
    if args.is_some_and(|n| n != kids.len()) || (kids.is_empty() && !matches!(tag, "mrow" | "mtd"))
    {
        return None;
    }
    out.push_str(&format!("<{tag}>"));
    for child in kids {
        if (tag == "mtable" && name(child)? != "mtr") || (tag == "mtr" && name(child)? != "mtd") {
            return None;
        }
        presentation(child, depth + 1, out)?;
    }
    out.push_str(&format!("</{tag}>"));
    Some(())
}

fn fallback(source: &str) -> Option<String> {
    let source = source.trim();
    if source.is_empty() || source.len() > 16 * 1024 {
        return None;
    }
    Some(format!(
        r#"<div class="wp-block-math"><code>{}</code></div>"#,
        esc(source)
    ))
}

fn saved(source: &str) -> Option<String> {
    if source.len() > MAX_INPUT {
        return None;
    }
    let doc = Document::parse_with_options(
        source.trim(),
        ParsingOptions {
            allow_dtd: false,
            nodes_limit: 1024,
            ..Default::default()
        },
    )
    .ok()?;
    let math = formula(doc.root_element())?;
    let parts = elements(math)?;
    if parts.is_empty() {
        return None;
    }
    let mut output = String::new();
    let supported = parts
        .iter()
        .all(|&part| presentation(part, 0, &mut output).is_some());
    if !supported || output.len() > MAX_OUTPUT {
        // Annotation-only is the canonical serializer's fallback if MathML
        // generation was unavailable. Never recover arbitrary hidden text.
        let [semantics] = parts.as_slice() else {
            return None;
        };
        if name(*semantics)? != "semantics" {
            return None;
        }
        let fields = elements(*semantics)?;
        return match &fields[..] {
            [last] | [_, last] => fallback(&annotation(*last)?),
            _ => None,
        };
    }
    Some(format!(
        r#"<div class="wp-block-math"><math xmlns="{NS}" display="block">{output}</math></div>"#
    ))
}

pub(super) fn render(attrs: &Value, inner: &[Block]) -> Option<String> {
    match inner {
        [Block::Text(source)] => saved(source),
        [] => None,
        _ => return None,
    }
    .or_else(|| fallback(attrs["latex"].as_str()?))
}
