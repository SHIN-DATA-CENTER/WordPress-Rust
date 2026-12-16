//! Offline, one-account or explicitly scoped guest subset of WordPress's grouped personal data export.
//! A local operator must verify the requester and review the report privately.
//! No public URL, mail, arbitrary plugin callbacks or login secrets.
mod anonymize;
mod guest;
pub(crate) mod requests;
use super::{Profile, get};
use crate::{
    accounts,
    auth::Role,
    data::{esc, positive},
    db,
    error::{Fault, Result},
    network, paths,
};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fmt::Write as _,
    io::ErrorKind,
    path::{Path, PathBuf},
};

const LIMIT: usize = 4 * 1024 * 1024;
const MAX_ITEMS: usize = 10_000;

#[derive(Serialize)]
struct Field {
    name: &'static str,
    value: String,
}
fn field(name: &'static str, s: impl Into<String>) -> Field {
    Field {
        name,
        value: s.into(),
    }
}
#[derive(Serialize)]
struct Group {
    group_label: &'static str,
    group_description: &'static str,
    items: BTreeMap<String, Vec<Field>>,
}
#[derive(Default, Serialize)]
struct Report {
    #[serde(flatten)]
    data: BTreeMap<&'static str, Group>,
    #[serde(skip)]
    bytes: usize,
    #[serde(skip)]
    count: usize,
    #[serde(skip)]
    withheld_comments: usize,
    #[serde(skip)]
    withheld_media: usize,
}

#[derive(Clone, Copy)]
enum Format {
    Directory,
    Zip,
}

impl Format {
    fn parse<'a>(args: &'a [&'a str]) -> (Self, &'a [&'a str]) {
        match args {
            ["--zip", rest @ ..] => (Self::Zip, rest),
            _ => (Self::Directory, args),
        }
    }
}

struct Files {
    entries: Vec<(&'static str, Vec<u8>)>,
    checks: String,
}

impl Files {
    fn write(&self, target: &Path) -> Result<usize> {
        let folder = paths::output_dir(target)?;
        for (name, bytes) in &self.entries {
            paths::write_new(&folder.join(name), bytes)?;
        }
        // Never mark a partially written report as ready. ZIPs are private,
        // not encrypted; create the same restricted directory in either mode.
        paths::write_new(&folder.join("SHA256SUMS"), self.checks.as_bytes())?;
        Ok(self.entries.len() + 1)
    }
}

impl Report {
    fn files(&self, format: Format) -> Result<Files> {
        let data = serde_json::to_vec_pretty(self).map_err(Fault::internal)?;
        let html = self.html();
        let entries = match format {
            Format::Directory => vec![("report.json", data), ("report.html", html.into_bytes())],
            Format::Zip => {
                let bytes = crate::archive::store(
                    [
                        ("export.json".to_owned(), data.as_slice()),
                        ("index.html".to_owned(), html.as_bytes()),
                    ]
                    .into_iter(),
                    32 * 1024 * 1024,
                )?;
                vec![("export.zip", bytes)]
            }
        };
        // Binding both names and bytes keeps old directory plans stable and
        // prevents authorizing either representation with the other's token.
        let mut checks = String::new();
        for (name, bytes) in &entries {
            writeln!(checks, "{}  {name}", hash(bytes)).unwrap();
        }
        Ok(Files { entries, checks })
    }

    fn add(
        &mut self,
        key: &'static str,
        label: &'static str,
        description: &'static str,
        id: String,
        values: Vec<Field>,
    ) -> Result<()> {
        self.count += 1;
        self.bytes += values.iter().map(|v| v.value.len()).sum::<usize>();
        if self.bytes > LIMIT || self.count > MAX_ITEMS {
            return Err(Fault::bad(
                "Report too large. No partial report was approved.",
            ));
        }
        self.data
            .entry(key)
            .or_insert_with(|| Group {
                group_label: label,
                group_description: description,
                items: BTreeMap::new(),
            })
            .items
            .insert(id, values);
        Ok(())
    }
    fn items(&self, key: &str) -> usize {
        self.data.get(key).map_or(0, |g| g.items.len())
    }
    fn html(&self) -> String {
        let mut out = String::from(
            r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; base-uri 'none'; form-action 'none'"><meta name="referrer" content="no-referrer"><title>Personal data export</title></head><body><main><h1>Personal data export</h1>"#,
        );
        for group in self.data.values() {
            write!(
                out,
                "<section><h2>{}</h2><p>{}</p>",
                esc(group.group_label),
                esc(group.group_description)
            )
            .unwrap();
            for (id, fields) in &group.items {
                write!(out, "<h3>{}</h3><dl>", esc(id)).unwrap();
                for f in fields {
                    write!(out, "<dt>{}</dt><dd>{}</dd>", esc(f.name), esc(&f.value)).unwrap();
                }
                out.push_str("</dl>");
            }
            out.push_str("</section>");
        }
        out.push_str("</main></body></html>");
        out
    }
}

fn eligible(status: &str, kind: &str, mail: &str, account: &str) -> bool {
    matches!(status, "approved" | "hold")
        && matches!(kind, "comment" | "")
        && (mail.is_empty() || mail.eq_ignore_ascii_case(account))
}

fn collect(tx: &Connection, base: &str, operator: i64, subject: i64) -> Result<Report> {
    network::guard(tx)?;
    if get(tx, operator)?.role != Role::Administrator || accounts::imported_byline(tx, operator)? {
        return Err(Fault::denied());
    }
    let account = get(tx, subject)?;
    if accounts::imported_byline(tx, subject)? {
        return Err(Fault::conflict(
            "An imported byline is not a verified local account.",
        ));
    }
    let mut profile = json!({});
    Profile::read(tx, subject)?.add(tx, &account.login, &mut profile)?;
    let mut report = Report::default();
    report.add("about","About","Scope of this single-site report.","about-1".into(),vec![
        field("Website URL",base),
        field("Website name",db::opt(tx,"blogname","")?),
        field("Scope","Local profile, matching account comments and public uploaded file URLs only. Other or ambiguous records require separate review."),
    ])?;
    report.add(
        "user",
        "User",
        "Local account information.",
        format!("user-{subject}"),
        vec![
            field("User ID", subject.to_string()),
            field("User Login Name", account.login),
            field("User Nice Name", account.slug),
            field("User Email", &account.email),
            field("User URL", account.url),
            field("User Registration Date", account.registered),
            field("User Display Name", account.name),
            field(
                "User Nickname",
                profile["nickname"].as_str().unwrap_or_default(),
            ),
            field(
                "User First Name",
                profile["first_name"].as_str().unwrap_or_default(),
            ),
            field(
                "User Last Name",
                profile["last_name"].as_str().unwrap_or_default(),
            ),
            field("User Description", account.description),
            field("Language", profile["locale"].as_str().unwrap_or_default()),
        ],
    )?;

    // Never associate guest comments with a user based on an unverified email.
    // Do not include moderation notes or parent post/author data.
    {
        let mut q = tx.prepare(
            "SELECT comment_ID,comment_author,comment_author_email,comment_author_url,
             comment_date,comment_content,comment_approved,comment_type
             FROM wp_comments WHERE user_id=? ORDER BY comment_ID",
        )?;
        let mut rows = q.query([subject])?;
        while let Some(row) = rows.next()? {
            let mail: String = row.get(2)?;
            let state: String = row.get(6)?;
            let kind: String = row.get(7)?;
            if !eligible(&state, &kind, &mail, &account.email) {
                report.withheld_comments += 1;
                continue;
            }
            report.add(
                "comments",
                "Comments",
                "Account-linked comments. No other authors or thread context.",
                format!("comment-{}", row.get::<_, i64>(0)?),
                vec![
                    field("Comment Author", row.get::<_, String>(1)?),
                    field("Comment Author Email", mail),
                    field("Comment Author URL", row.get::<_, String>(3)?),
                    field("Comment Date", row.get::<_, String>(4)?),
                    field("Comment Content", row.get::<_, String>(5)?),
                ],
            )?;
        }
    }
    {
        let mut q = tx.prepare(
            "SELECT p.ID,CASE WHEN p.post_status='inherit' AND m.width>0 AND m.height>0
                 AND NOT EXISTS(SELECT 1 FROM post_passwords WHERE post_id=p.ID) THEN m.filename END
             FROM wp_posts p LEFT JOIN media m ON m.attachment=p.ID
             WHERE p.post_author=? AND p.post_type='attachment' ORDER BY p.ID",
        )?;
        let mut rows = q.query([subject])?;
        while let Some(row) = rows.next()? {
            let Some(name) = row.get::<_, Option<String>>(1)?.filter(|n| {
                paths::component(n)
                    && n.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b))
            }) else {
                report.withheld_media += 1;
                continue;
            };
            report.add(
                "media",
                "Media",
                "Public original URLs only; files not included.",
                format!("post-{}", row.get::<_, i64>(0)?),
                vec![field("URL", format!("{base}/wp-content/uploads/{name}"))],
            )?;
        }
    }
    Ok(report)
}

fn destination(root: &Path, name: &str) -> Result<PathBuf> {
    let requested = Path::new(name);
    let leaf = requested
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| paths::component(s))
        .ok_or_else(|| Fault::bad("Provide a new directory name."))?;
    let parent = paths::ordinary(
        requested
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new(".")),
    )?;
    let active = paths::ordinary(root)?;
    if !parent.is_dir()
        || parent.starts_with(&active)
        || cfg!(windows)
            && parent
                .ancestors()
                .any(|p| p.as_os_str().eq_ignore_ascii_case(active.as_os_str()))
    {
        return Err(Fault::bad("Use a private directory outside WP_DATA_DIR."));
    }
    let target = parent.join(leaf);
    match target.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(target),
        _ => Err(Fault::conflict(
            "Choose a new private directory; nothing may already exist there.",
        )),
    }
}

fn hash(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// The invoking OS operator already has direct database access. The explicit
/// actor and digest guard against mistakes; they are not authentication.
pub fn command(db: Connection, base: &str, root: &Path, args: &[String]) -> Result<()> {
    let raw = args.iter().map(String::as_str).collect::<Vec<_>>();
    if matches!(
        raw.first(),
        Some(&"export-guest") | Some(&"anonymize-guest")
    ) {
        return guest::command(db, base, root, &raw);
    }
    if let ["requests", "--operator", actor] = raw.as_slice() {
        return requests::queue(&db, base, actor);
    }
    if let ["anonymize-comments", options @ ..] = raw.as_slice() {
        return anonymize::command(db, base, options);
    }
    let ["export", subject, "--operator", operator, path, rest @ ..] = raw.as_slice() else {
        return Err(Fault::bad(
            "Use privacy export USER_ID --operator ADMIN_ID NEW_DIRECTORY [--zip] [--request REQUEST_ID] [--dry-run | --apply PLAN_SHA256].",
        ));
    };
    let (format, rest) = Format::parse(rest);
    let (request, rest) = requests::split(rest);
    let approval = match rest {
        [] | ["--dry-run"] => None,
        ["--apply", digest] => Some(*digest),
        _ => return Err(Fault::bad("Choose --dry-run or --apply PLAN_SHA256.")),
    };
    let subject = positive(subject)?;
    let operator = positive(operator)?;
    let claim = requests::Claim {
        id: request,
        owner: subject,
        operator,
        action: "export",
    };
    let mode = if approval.is_some() && request.is_some() {
        rusqlite::TransactionBehavior::Immediate
    } else {
        db.pragma_update(None, "query_only", true)?;
        rusqlite::TransactionBehavior::Deferred
    };
    let tx = rusqlite::Transaction::new_unchecked(&db, mode)?;
    if let Some(previous) = claim.review(&tx, base, approval)? {
        println!(
            "{}",
            json!({"action":"export","already_applied":true,"previous_files_written":previous,"files_written":0,"dry_run":false})
        );
        return Ok(());
    }
    let target = destination(root, path)?;
    let report = collect(&tx, base, operator, subject)?;
    let files = report.files(format)?;
    let code = serde_json::to_vec(&(
        "wpr-personal-export-v1",
        base,
        operator,
        subject,
        &target,
        report.withheld_comments,
        report.withheld_media,
        &files.checks,
    ))
    .map_err(Fault::internal)?;
    let plan = claim.digest(hash(&code));
    let files_written = if let Some(proof) = approval {
        if proof != plan {
            return Err(Fault::conflict(
                "Plan does not match. Verify the account and review a fresh preview.",
            ));
        }
        // Check the deadline and stage the receipt before touching disk.
        // A failed write rolls the receipt back; only a successful private
        // directory write and database commit can report completion.
        claim.complete(&tx, proof, files.entries.len() as i64 + 1)?;
        files.write(&target)?
    } else {
        0
    };
    tx.commit()?;
    println!(
        "{}",
        json!({"dry_run":approval.is_none(),"plan_sha256":plan,
        "account_id":subject,"profiles":report.items("user"),"comments":report.items("comments"),
        "media_urls":report.items("media"),"withheld_comments":report.withheld_comments,
        "withheld_media":report.withheld_media,"files_written":files_written})
    );
    Ok(())
}
