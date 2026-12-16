//! Narrow recognizer for literal theme copy. This is not a PHP evaluator.
//! Consume the complete field or leave the pattern unconverted. No named
//! variables, lookups, arbitrary calls, HTML injection or format programs.
use crate::data::esc;

struct Input<'a>(&'a str);
impl Input<'_> {
    fn take(&mut self, token: &str) -> bool {
        if let Some(next) = self.0.trim_start().strip_prefix(token) {
            self.0 = next;
            true
        } else {
            false
        }
    }
    fn expect(&mut self, token: &str) -> Option<()> {
        self.take(token).then_some(())
    }
    fn string(&mut self) -> Option<String> {
        self.expect("'")?;
        let mut output = String::new();
        let mut chars = self.0.chars();
        while let Some(c) = chars.next() {
            match c {
                '\'' => {
                    self.0 = chars.as_str();
                    return Some(output);
                }
                '\\' => match chars.next()? {
                    next @ ('\'' | '\\') => output.push(next),
                    _ => return None,
                },
                _ => output.push(c),
            }
        }
        None
    }
    fn translated(&mut self, context: bool) -> Option<String> {
        self.expect("(")?;
        let value = self.string()?;
        if context {
            self.expect(",")?;
            self.string()?;
        }
        if self.take(",") {
            self.string()?;
        }
        self.expect(")")?;
        Some(value)
    }
    fn argument(&mut self) -> Option<String> {
        if self.take("esc_html_x") {
            self.translated(true)
        } else {
            self.expect("esc_html__")?;
            self.translated(false)
        }
    }
    fn formatted(&mut self) -> Option<String> {
        self.expect("(")?;
        if self.take("/*") {
            let (comment, tail) = self.0.split_once("*/")?;
            if !comment.trim_start().starts_with("translators:") {
                return None;
            }
            self.0 = tail;
        }
        let format = self.argument()?;
        let (start, end) = format.split_once("%s")?;
        if start.contains('%') || end.contains('%') {
            return None;
        }
        self.expect(",")?;
        let value = if self.0.trim_start().starts_with('\'') {
            let tag = self.string()?;
            let closing = match tag.as_str() {
                "<strong>" => "</strong>",
                "<em>" => "</em>",
                _ => return None,
            };
            self.expect(".")?;
            let text = self.argument()?;
            self.expect(".")?;
            if self.string()? != closing {
                return None;
            }
            text
        } else {
            self.argument()?
        };
        self.expect(")")?;
        Some(format!("{start}{value}{end}"))
    }
    fn emphasized(&mut self) -> Option<String> {
        self.expect("(")?;
        self.expect("__")?;
        let mut text = self.translated(false)?;
        self.expect(")")?;
        for tag in [
            "<em>",
            "</em>",
            "<strong>",
            "</strong>",
            "<i>",
            "</i>",
            "<b>",
            "</b>",
        ] {
            text = text.replace(tag, "");
        }
        (!text.contains(['<', '>'])).then_some(text)
    }
}
pub(super) fn extract(src: &str) -> Option<String> {
    if src.len() > 8192 {
        return None;
    }
    let mut input = Input(src);
    let text = if input.take("echo") {
        if !input.0.starts_with(char::is_whitespace) {
            return None;
        }
        if input.take("wp_kses_post") {
            input.emphasized()?
        } else if input.take("sprintf") {
            input.formatted()?
        } else {
            input.argument()?
        }
    } else if input.take("esc_html_e") {
        input.translated(false)?
    } else if input.take("printf") {
        input.formatted()?
    } else {
        return None;
    };
    input.take(";");
    input.0.trim().is_empty().then(|| esc(&text))
}

/// Recognize literal attribute translations. Only the image opt-in also
/// permits the two fixed helpers for local file references.
/// No arbitrary expression or second statement is accepted.
pub(super) fn attribute(src: &str, images: bool) -> Option<String> {
    if src.len() > 8192 {
        return None;
    }
    let mut input = Input(src);
    let out = if input.take("echo") {
        if !input.0.starts_with(char::is_whitespace) {
            return None;
        }
        if images && input.take("esc_url") {
            input.expect("(")?;
            let tail = if input.take("get_parent_theme_file_uri") {
                input.expect("(")?;
                let file = input.string()?;
                crate::themes::images::mime(&file)?;
                input.expect(")")?;
                format!("{}{file}", super::image::MARKER)
            } else {
                input.expect("get_template_directory_uri")?;
                input.expect("(")?;
                input.expect(")")?;
                super::image::MARKER.trim_end_matches('/').to_owned()
            };
            input.expect(")")?;
            tail
        } else if input.take("esc_attr_x") {
            esc(&input.translated(true)?)
        } else {
            input.expect("esc_attr__")?;
            esc(&input.translated(false)?)
        }
    } else {
        input.expect("esc_attr_e")?;
        esc(&input.translated(false)?)
    };
    input.take(";");
    input.0.trim().is_empty().then_some(out)
}

#[cfg(test)]
mod tests {
    use super::extract;
    #[test]
    fn only_whole_literal_fields_and_one_known_placeholder_are_projected() {
        for (field, text) in [
            ("  esc_html_e( 'A & B', 'press' ); ", "A &amp; B"),
            (
                "echo esc_html_x('It\\'s here', 'title', 'press');",
                "It&#39;s here",
            ),
            (
                "echo wp_kses_post( __( '<em>Writing</em> here.', 'press' ) );",
                "Writing here.",
            ),
            (
                "printf(/* translators: %s is an example. */esc_html_x('At %s','caption','press'), '<strong>' . esc_html_x('Dawn','time','press') . '</strong>');",
                "At Dawn",
            ),
            (
                "echo sprintf(esc_html__('From %s.'),esc_html__('Porto'));",
                "From Porto.",
            ),
        ] {
            assert_eq!(extract(field).as_deref(), Some(text));
        }
        for field in [
            "echo get_the_title();",
            "echo esc_html__('One'); echo esc_html__('Two');",
            "echo wp_kses_post( __( '<a href=\"#\">Read</a>', 'press' ) );",
            "printf(esc_html__('%s %s'),esc_html__('One'));",
            "printf(esc_html__('%s'),$label);",
            "echoesc_html__('One');",
            "printf(esc_html__('%s'),'<strong>'.esc_html__('One').'</em>');",
        ] {
            assert_eq!(extract(field), None, "{field}");
        }
    }
}
