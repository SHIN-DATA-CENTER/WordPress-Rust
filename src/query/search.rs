//! Search-only projection. Never use this to compare logins, passwords, slugs or record IDs.
use icu_normalizer::ComposingNormalizer;
use rusqlite::{
    Connection,
    functions::{Context, FunctionFlags},
    types::ValueRef,
};

pub(super) fn key(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    ComposingNormalizer::new_nfkc()
        .normalize(text)
        .to_lowercase()
}

// Register with the connection, not the schema. Missing optional (e.g. media)
// values have no searchable text. SQLite lower() itself is ASCII-only.
fn column(value: ValueRef<'_>) -> rusqlite::Result<String> {
    match value {
        ValueRef::Null => Ok(String::new()),
        ValueRef::Text(bytes) => std::str::from_utf8(bytes)
            .map(key)
            .map_err(|_| rusqlite::Error::InvalidQuery),
        _ => Err(rusqlite::Error::InvalidQuery),
    }
}

pub(crate) fn register(db: &Connection) -> rusqlite::Result<()> {
    let flags = FunctionFlags::SQLITE_UTF8
        | FunctionFlags::SQLITE_DETERMINISTIC
        | FunctionFlags::SQLITE_DIRECTONLY;
    db.create_scalar_function("wpr_search_key", 1, flags, |args| column(args.get_raw(0)))?;
    for (name, exact) in [("wpr_post_matches", false), ("wpr_post_exact", true)] {
        db.create_scalar_function(name, -1, flags, move |args| {
            if !(2..=5).contains(&args.len()) {
                return Err(rusqlite::Error::InvalidQuery);
            }
            Search::cached(args)?.matches(args, exact)
        })?;
    }
    db.create_scalar_function("wpr_post_rank", 4, flags, |args| {
        Search::cached(args)?.rank(args)
    })
}

// Reference: wp-includes/class-wp-query.php, parse_search[_terms],
// get_search_stopwords and parse_search_order from the pinned 7.2 snapshot.
// Use the core English list until a trusted translation supplies stopwords.
const STOPWORDS: &str = "about,an,are,as,at,be,by,com,for,from,how,in,is,it,of,on,or,that,the,this,to,was,what,when,where,who,will,with,www";

struct Search {
    phrase: Option<String>,
    multi: bool,
    include: Vec<String>,
    exclude: Vec<String>,
}

impl Search {
    fn parse(raw: &str) -> Self {
        let clean = raw.replace(['\r', '\n'], "");
        let mut rest = clean.as_str();
        let mut words = Vec::new();
        let mut count = 0;
        while !rest.is_empty() {
            rest = rest.trim_start_matches([' ', '\t', ',', '+']);
            if rest.is_empty() {
                break;
            }
            count += 1;
            let token;
            if let Some(quoted) = rest.strip_prefix('"') {
                if let Some((head, tail)) = quoted.split_once('"') {
                    token = head.trim_matches('\'');
                    rest = tail;
                } else {
                    token = quoted.trim_matches(['\'', ' ']);
                    rest = "";
                }
            } else {
                let end = rest.find([' ', '\t', ',', '+', '"']).unwrap_or(rest.len());
                token = rest[..end].trim_matches('\'');
                rest = &rest[end..];
            }
            if token.is_empty()
                || token == "0"
                || token == "-"
                || (token.len() == 1 && token.as_bytes()[0].is_ascii_alphabetic())
                || STOPWORDS.split(',').any(|w| w.eq_ignore_ascii_case(token))
            {
                continue;
            }
            words.push(token);
            if words.len() > 9 {
                break;
            }
        }
        if words.is_empty() || words.len() > 9 {
            words = vec![clean.as_str()];
        }
        let mut include = Vec::new();
        let mut exclude = Vec::new();
        for term in words {
            if let Some(word) = term.strip_prefix('-') {
                exclude.push(key(word));
            } else {
                include.push(key(term));
            }
        }
        Self {
            phrase: (count > 1 && exclude.is_empty()).then(|| key(&clean)),
            multi: count > 1,
            include,
            exclude,
        }
    }

    // SQLite can retain auxiliary data for a constant bound parameter.
    // If it discards that cache at any time, parsing again gives the same result.
    fn cached(args: &Context<'_>) -> rusqlite::Result<std::sync::Arc<Self>> {
        args.get_or_create_aux(0, |v| {
            let raw = v
                .as_str()
                .map_err(|e| rusqlite::Error::UserFunctionError(e.into()))?;
            Ok::<_, rusqlite::Error>(Self::parse(raw))
        })
    }

    fn matches(&self, args: &Context<'_>, exact: bool) -> rusqlite::Result<bool> {
        let mut mask = (1u16 << self.include.len()) - 1;
        for i in 1..args.len() {
            let field = column(args.get_raw(i))?;
            // In exact mode WP_Query removes the wildcards around each
            // parsed term, including exclusions. It doesn't disable parsing.
            let matched = |word: &str| {
                if exact {
                    field == word
                } else {
                    field.contains(word)
                }
            };
            if self.exclude.iter().any(|w| matched(w)) {
                return Ok(false);
            }
            for (index, word) in self.include.iter().enumerate() {
                let bit = 1 << index;
                if mask & bit != 0 && matched(word) {
                    mask &= !bit;
                }
            }
            if mask == 0 && self.exclude.is_empty() {
                return Ok(true);
            }
        }
        Ok(mask == 0)
    }

    fn rank(&self, args: &Context<'_>) -> rusqlite::Result<i64> {
        if self.include.is_empty() {
            return Ok(0);
        }
        let title = column(args.get_raw(1))?;
        if !self.multi {
            return Ok(i64::from(title.contains(&self.include[0])));
        }
        if self.phrase.as_ref().is_some_and(|p| title.contains(p)) {
            return Ok(5);
        }
        if self.include.len() < 7 {
            let hits = self.include.iter().filter(|w| title.contains(*w)).count();
            if hits == self.include.len() {
                return Ok(4);
            }
            if hits > 0 {
                return Ok(3);
            }
        }
        if let Some(phrase) = &self.phrase {
            if column(args.get_raw(2))?.contains(phrase) {
                return Ok(2);
            }
            if column(args.get_raw(3))?.contains(phrase) {
                return Ok(1);
            }
        }
        Ok(0)
    }
}

#[cfg(test)]
mod tests {
    use super::{STOPWORDS, Search};

    #[test]
    fn tokenization_follows_pinned_core_boundaries() {
        let wp = include_str!("../../wp-includes/class-wp-query.php");
        assert!(wp.contains(&format!("'{STOPWORDS}'")));
        for (raw, expected) in [
            ("the", vec!["the"]),
            ("The,WHO,of,-,x,0", vec!["the,who,of,-,x,0"]),
            (
                "foo\r\nbar + \" a \" 'pie'\"tea\" x THE",
                vec!["foobar", " a ", "pie", "tea"],
            ),
            ("\"open quote", vec!["open quote"]),
            ("猫,犬+虫\t狼", vec!["猫", "犬", "虫", "狼"]),
            (
                "11 22 33 44 55 66 77 88 99",
                vec!["11", "22", "33", "44", "55", "66", "77", "88", "99"],
            ),
            (
                "11 22 33 44 55 66 77 88 99 00",
                vec!["11 22 33 44 55 66 77 88 99 00"],
            ),
        ] {
            let parsed = Search::parse(raw);
            assert_eq!(parsed.include, expected, "{raw:?}");
            assert!(parsed.exclude.is_empty());
        }
        let parsed = Search::parse("石 -rock -鳥");
        assert_eq!(parsed.include, ["石"]);
        assert_eq!(parsed.exclude, ["rock", "鳥"]);
        assert!(parsed.phrase.is_none());
    }
}
