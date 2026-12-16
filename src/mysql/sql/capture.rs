//! Read-only capture for a stock, single-site WordPress 7.2 InnoDB source.
//! Only generate SQL; the operator runs it with an authorized database client.
//! A row is ASCII hex cells with a per-table sequence and a transport checksum.
//! Checksums are not authentication. Consume only reviewed, private sources.
use super::{FILE_LIMIT, OPTIONS, ROW_LIMIT};
use crate::error::{Fault, Result};
use sha2::{Digest, Sha256};
use std::fmt::Write as _;

const HEADER: &str = "WPR-MYSQL-1";
const END: &str = "END-WPR-MYSQL-1";
const ROWS: &[(&str, &str)] = &[
    (
        "posts",
        "id post_author post_date post_date_gmt post_content post_title post_excerpt post_status comment_status ping_status post_password post_name post_modified post_modified_gmt post_parent guid menu_order post_type post_mime_type comment_count",
    ),
    ("postmeta", "meta_id post_id meta_key meta_value"),
    ("users", "id user_login user_nicename display_name"),
    ("terms", "term_id name slug term_group"),
    (
        "term_taxonomy",
        "term_taxonomy_id term_id taxonomy description parent count",
    ),
    (
        "term_relationships",
        "object_id term_taxonomy_id term_order",
    ),
    ("termmeta", "meta_id term_id meta_key meta_value"),
    (
        "comments",
        "comment_id comment_post_id comment_author comment_author_email comment_author_url comment_date comment_date_gmt comment_content comment_karma comment_approved comment_type comment_parent user_id",
    ),
    ("commentmeta", "meta_id comment_id meta_key meta_value"),
    ("options", "option_id option_name option_value"),
];

fn valid(prefix: &str) -> bool {
    !prefix.is_empty()
        && prefix
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && ROWS.iter().all(|(name, _)| prefix.len() + name.len() <= 64)
}

pub fn capture_query(args: &[String]) -> Result<String> {
    let prefix = match args {
        [] => "wp_",
        [flag, name] if flag == "--prefix" && valid(name) => name,
        _ => {
            return Err(Fault::bad(
                "Use mysql-capture-query [--prefix wp_]. Use an ASCII letter, number or underscore prefix with table names up to 64 bytes.",
            ));
        }
    };
    let tables = ROWS
        .iter()
        .map(|(name, _)| format!("'{prefix}{name}'"))
        .collect::<Vec<_>>()
        .join(",");
    let mut output = String::from(
        "SET NAMES utf8mb4;\nSET TRANSACTION ISOLATION LEVEL REPEATABLE READ;\nSTART TRANSACTION WITH CONSISTENT SNAPSHOT, READ ONLY;\n",
    );
    writeln!(
        output,
        "SET @wpr_sources = (SELECT COUNT(*) FROM information_schema.TABLES \
         WHERE BINARY TABLE_SCHEMA=BINARY DATABASE() AND BINARY TABLE_NAME IN ({tables}) \
         AND TABLE_TYPE='BASE TABLE' AND ENGINE='InnoDB');"
    )
    .unwrap();
    writeln!(
        output,
        "SELECT CONCAT('{HEADER}|{prefix}|',@wpr_sources) AS wpr;"
    )
    .unwrap();
    for &(table, fields) in ROWS {
        let order = if table == "term_relationships" {
            "`object_id`,`term_taxonomy_id`".to_owned()
        } else {
            format!("`{}`", fields.split_ascii_whitespace().next().unwrap())
        };
        let cells = fields
            .split_ascii_whitespace()
            .map(|key| {
                if key == "post_password" {
                    // Do not transmit a password. Even a source NULL is not
                    // affirmative proof that this post was unprotected.
                    "HEX(IF(OCTET_LENGTH(`post_password`)=0,'','protected'))".to_owned()
                } else {
                    format!("HEX(COALESCE(CONVERT(`{key}` USING utf8mb4),''))")
                }
            })
            .collect::<Vec<_>>()
            .join(",'.',");
        let mut source = format!("FROM `{prefix}{table}` WHERE @wpr_sources={}", ROWS.len());
        if table == "options" {
            let keys = OPTIONS
                .iter()
                .map(|key| format!("'{key}'"))
                .collect::<Vec<_>>()
                .join(",");
            write!(source, " AND BINARY `option_name` IN ({keys})").unwrap();
        }
        // Keep each row independent of command-line escaping, collation of
        // text payloads, result-column headings and locale-specific numbers.
        writeln!(
            output,
            "SELECT CONCAT(record,'|',SHA2(record,256)) AS wpr \
             FROM (SELECT ordinal,CONCAT('R|{table}|',ordinal,'|',cells) AS record \
             FROM (SELECT ROW_NUMBER() OVER (ORDER BY {order}) AS ordinal, \
             CONCAT({cells}) AS cells {source}) AS indexed_rows) AS captured ORDER BY ordinal;"
        )
        .unwrap();
        writeln!(
            output,
            "SELECT CONCAT('N|{table}|',COUNT(*)) AS wpr {source};"
        )
        .unwrap();
    }
    writeln!(output, "COMMIT;\nSELECT '{END}' AS wpr;").unwrap();
    Ok(output)
}

pub(super) fn recognized(input: &str) -> bool {
    input.trim_start_matches('\u{feff}').starts_with(HEADER)
}

fn damaged() -> Fault {
    Fault::bad(
        "Invalid, incomplete or unsupported MySQL capture. Check the prefix, InnoDB tables, capture version and client output settings.",
    )
}

/// Build *inert* literals for the existing bounded reader. This temporary
/// representation is never returned to the caller, executed, or logged.
pub(super) fn unpack(input: &str, prefix: &str) -> Result<Option<String>> {
    let input = input.trim_start_matches('\u{feff}');
    if !recognized(input) {
        return Ok(None);
    }
    let mut lines = input.lines();
    if !valid(prefix) || lines.next() != Some(&format!("{HEADER}|{prefix}|{}", ROWS.len())) {
        return Err(damaged());
    }
    let mut output = String::new();
    let mut total = 0;
    for &(table, fields) in ROWS {
        let mut count = 0;
        let columns = fields.split_ascii_whitespace().collect::<Vec<_>>();
        loop {
            let line = lines.next().ok_or_else(damaged)?;
            if line.starts_with("N|") {
                if line != format!("N|{table}|{count}") {
                    return Err(damaged());
                }
                if count > 0 {
                    output.push(';');
                }
                break;
            }
            count += 1;
            total += 1;
            if total > ROW_LIMIT {
                return Err(damaged());
            }
            let (data, sum) = line.rsplit_once('|').ok_or_else(damaged)?;
            if sum.len() != 64 || hex::encode(Sha256::digest(data.as_bytes())) != sum {
                return Err(damaged());
            }
            let cells = data
                .strip_prefix(&format!("R|{table}|{count}|"))
                .ok_or_else(damaged)?;
            if count == 1 {
                write!(
                    output,
                    "INSERT INTO `{prefix}{table}` (`{}`) VALUES ",
                    columns.join("`,`")
                )
                .unwrap();
            } else {
                output.push(',');
            }
            let mut values = cells.split('.');
            output.push('(');
            for (i, key) in columns.iter().enumerate() {
                if i > 0 {
                    output.push(',');
                }
                let encoded = values.next().ok_or_else(damaged)?;
                if encoded.len() > 16 * 1024 * 1024 {
                    return Err(damaged());
                }
                let bytes = hex::decode(encoded).map_err(|_| damaged())?;
                let text = std::str::from_utf8(&bytes).map_err(|_| damaged())?;
                if (*key == "post_password" && !matches!(text, "" | "protected"))
                    || text.chars().any(|ch| {
                        ch < ' ' && !matches!(ch, '\n' | '\r' | '\t')
                            || matches!(ch, '\u{fffe}' | '\u{ffff}')
                    })
                {
                    return Err(damaged());
                }
                output.push('\'');
                for ch in text.chars() {
                    if ch == '\'' || ch == '\\' {
                        output.push(ch)
                    }
                    output.push(ch);
                }
                output.push('\'');
            }
            output.push(')');
            if values.next().is_some() || output.len() as u64 > FILE_LIMIT {
                return Err(damaged());
            }
        }
    }
    if lines.next() != Some(END) || lines.next().is_some() || output.len() as u64 > FILE_LIMIT {
        return Err(damaged());
    }
    Ok(Some(output))
}

#[cfg(test)]
mod tests {
    use super::super::SCHEMA;
    use super::*;

    #[test]
    fn generated_reader_only_selects_fixed_72_identifiers() {
        let q = capture_query(&[]).unwrap();
        assert_eq!(ROWS.len(), SCHEMA.len());
        for (table, fields) in ROWS {
            let (_, schema) = SCHEMA.iter().find(|(name, _)| name == table).unwrap();
            for field in fields.split_ascii_whitespace() {
                assert!(schema.split_ascii_whitespace().any(|key| key == field));
            }
            assert!(q.contains(&format!("FROM `wp_{table}` WHERE @wpr_sources=10")));
        }
        assert!(q.contains("WITH CONSISTENT SNAPSHOT, READ ONLY"));
        assert!(q.contains("ENGINE='InnoDB'"));
        for name in [
            "user_pass",
            "user_activation_key",
            "user_email",
            "comment_author_ip",
            "comment_agent",
            "usermeta",
            "INTO OUTFILE",
            "INSERT ",
            "UPDATE ",
            "DELETE ",
            "DROP ",
            "CREATE ",
            "CALL ",
        ] {
            assert!(!q.contains(name), "{name}");
        }
        assert!(q.contains("OCTET_LENGTH(`post_password`)"));
        assert!(!q.contains("CONVERT(`post_password`"));
        assert!(!q.contains("active_plugins"));
        for prefix in [
            "",
            "-",
            "site.foo",
            "name with spaces",
            "試験",
            "prefix`",
            "wp_;",
            &"x".repeat(47),
        ] {
            assert!(capture_query(&["--prefix".into(), prefix.into()]).is_err());
        }
        assert!(
            capture_query(&["--prefix".into(), "lab_".into()])
                .unwrap()
                .contains("`lab_posts`")
        );
    }

    fn frame(payload: &str) -> String {
        let mut output = format!("{HEADER}|lab_|{}\n", ROWS.len());
        for (table, _) in ROWS {
            if *table == "postmeta" {
                let row = format!("R|postmeta|1|31.32.6B.{payload}");
                writeln!(
                    output,
                    "{row}|{}",
                    hex::encode(Sha256::digest(row.as_bytes()))
                )
                .unwrap();
                writeln!(output, "N|postmeta|1").unwrap();
            } else {
                writeln!(output, "N|{table}|0").unwrap();
            }
        }
        writeln!(output, "{END}").unwrap();
        output
    }

    #[test]
    fn rejects_torn_reordered_oversupplied_and_invalid_frames_before_mapping() {
        let capture = frame(&hex::encode("a'b\\_c\n京都 🍵"));
        let normalized = unpack(&capture, "lab_").unwrap().unwrap();
        assert!(normalized.contains("'a''b\\\\_c\n京都 🍵'"));
        let windows = format!("\u{feff}{}", capture.replace('\n', "\r\n"));
        assert_eq!(unpack(&windows, "lab_").unwrap(), Some(normalized));
        assert!(unpack(&capture, "wp_").is_err());
        let row = capture.lines().find(|line| line.starts_with("R|")).unwrap();
        for invalid in [
            capture.replace("|10\n", "|9\n"),
            capture.replace(row, ""),
            capture.replace(row, &format!("{row}\n{row}")),
            capture.replace("6B.", "6C."),
            capture.replace("N|terms|0\n", ""),
            capture.replace("N|postmeta|1", "N|postmeta|2"),
            capture.replace(END, ""),
            format!("{capture}EXTRA\n"),
            frame("bad-hex"),
            frame("FF"),
            frame("41.42"),
            frame("0000"),
        ] {
            assert!(unpack(&invalid, "lab_").is_err());
        }
    }
}
