//! Bounded reader for the scalar and array grammar used by WordPress
//! widget options. No object, reference, class lookup, or PHP execution.
//! String lengths are bytes; input remains borrowed throughout decoding.
use std::collections::BTreeMap;

#[derive(Debug)]
pub(super) enum Field<'a> {
    Scalar(&'a str),
    Flag(&'a str),
    Array(BTreeMap<&'a str, Field<'a>>),
    Null,
}
impl<'a> Field<'a> {
    pub fn fields(&self) -> Option<&BTreeMap<&'a str, Field<'a>>> {
        match self {
            Self::Array(map) => Some(map),
            _ => None,
        }
    }
    pub fn text(&self) -> Option<&'a str> {
        match self {
            Self::Scalar(s) | Self::Flag(s) => Some(s),
            _ => None,
        }
    }
    pub fn get(&self, key: &str) -> Option<&Self> {
        self.fields()?.get(key)
    }
}

pub(super) fn parse(input: &str) -> Option<Field<'_>> {
    if input.len() > 1024 * 1024 {
        return None;
    }
    let mut reader = Reader {
        remaining: input,
        budget: 8192,
    };
    let result = reader.value(0)?;
    (reader.remaining.is_empty() && result.fields().is_some()).then_some(result)
}
// The settings projection accepts an integer or canonical decimal string,
// never a boolean, object, class, reference, nested value or duplicate key.
pub(in crate::mysql) fn logo(input: &str) -> Result<Option<&str>, ()> {
    let fields = parse(input).ok_or(())?;
    match fields.get("custom_logo") {
        None => Ok(None),
        Some(Field::Scalar(id))
            if id
                .parse::<i64>()
                .is_ok_and(|n| n >= 0 && n.to_string() == *id) =>
        {
            Ok(Some(*id))
        }
        Some(_) => Err(()),
    }
}

struct Reader<'a> {
    remaining: &'a str,
    budget: usize,
}
impl<'a> Reader<'a> {
    fn take(&mut self, prefix: &str) -> Option<()> {
        self.remaining = self.remaining.strip_prefix(prefix)?;
        Some(())
    }
    fn digits(&mut self, sep: char) -> Option<&'a str> {
        let (value, tail) = self.remaining.split_once(sep)?;
        if value.is_empty()
            || value.len() > 20
            || !value.bytes().all(|b| b.is_ascii_digit())
            || (value.starts_with('0') && value.len() > 1)
        {
            return None;
        }
        self.remaining = tail;
        Some(value)
    }
    fn key(&mut self) -> Option<&'a str> {
        if self.remaining.starts_with("i:") {
            self.take("i:")?;
            let saved = self.remaining;
            let _negative = self.take("-");
            self.digits(';')?;
            let n = saved.get(..saved.len().checked_sub(self.remaining.len() + 1)?)?;
            n.parse::<i64>().ok()?;
            Some(n)
        } else {
            self.take("s:")?;
            let len = self.digits(':')?.parse::<usize>().ok()?;
            self.take("\"")?;
            let value = self.remaining.get(..len)?;
            self.remaining = self.remaining.get(len..)?;
            self.take("\";")?;
            Some(value)
        }
    }
    fn value(&mut self, depth: usize) -> Option<Field<'a>> {
        if depth > 8 {
            return None;
        }
        self.budget = self.budget.checked_sub(1)?;
        match self.remaining.as_bytes().first()? {
            b's' | b'i' => Some(Field::Scalar(self.key()?)),
            b'N' => {
                self.take("N;")?;
                Some(Field::Null)
            }
            b'b' => {
                self.take("b:")?;
                let raw = self.digits(';')?;
                matches!(raw, "0" | "1").then_some(Field::Flag(raw))
            }
            b'a' => {
                self.take("a:")?;
                let count = self.digits(':')?.parse::<usize>().ok()?;
                if count > 4096 || count > self.budget {
                    return None;
                }
                self.take("{")?;
                let mut fields = BTreeMap::new();
                for _ in 0..count {
                    let key = self.key()?;
                    if key.len() > 256 || fields.insert(key, self.value(depth + 1)?).is_some() {
                        return None;
                    }
                }
                self.take("}")?;
                Some(Field::Array(fields))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn byte_lengths_and_closed_scalar_grammar() {
        let value = parse(r#"a:4:{i:2;s:6:"東京";s:1:"b";b:1;i:-1;i:-4;i:0;N;}"#).unwrap();
        assert_eq!(value.get("2").unwrap().text(), Some("東京"));
        assert_eq!(value.get("-1").unwrap().text(), Some("-4"));
        assert!(matches!(value.get("0"), Some(Field::Null)));
        for raw in [
            r#"a:1:{i:0;s:2:"東京";}"#,
            r#"a:1:{i:0;s:6:"Tokyo";}"#,
            "a:2:{i:0;i:1;i:0;i:2;}",
            "a:1:{i:1;b:3;}",
            "a:1:{i:0;R:1;}",
            "a:1:{i:0;X:0;}",
            "a:1:{i:0;O:0;}",
            "a:1:{}",
            "a:0:{}!",
            "a:5000:{}",
        ] {
            assert!(parse(raw).is_none());
        }
        let deep = format!("{}N;{}", "a:1:{i:1;".repeat(12), "}".repeat(12));
        assert!(parse(&deep).is_none());
    }
}
