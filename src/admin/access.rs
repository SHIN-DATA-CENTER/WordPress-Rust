//! WordPress-style account screens. The login language is independent
//! of the profile language and never changes site-wide settings.
use super::locale::Locale;
use crate::{
    auth,
    data::esc,
    error::{Fault, Result},
    web::{Ctx, Http, html, redirect},
};
use axum::{
    http::{HeaderValue, Method, StatusCode, header},
    response::Response,
};

#[derive(Clone, Copy)]
pub(crate) struct Screen(Locale);

fn supported(raw: &str) -> Option<Locale> {
    match raw {
        "en_US" => Some(Locale::English),
        "ja" => Some(Locale::Japanese),
        _ => None,
    }
}

pub(crate) fn browser(r: &Http) -> bool {
    r.header("accept").split(',').any(|part| {
        part.split(';')
            .next()
            .is_some_and(|kind| kind.trim().eq_ignore_ascii_case("text/html"))
    })
}

impl Screen {
    pub(super) fn site(c: &Ctx) -> Self {
        Self(if c.clock.japanese {
            Locale::Japanese
        } else {
            Locale::English
        })
    }
    pub(crate) fn select(c: &Ctx, r: &Http) -> Self {
        let locale = supported(r.q.text("wp_lang", "")).or_else(|| {
            r.header("cookie")
                .split(';')
                .filter_map(|part| part.trim().strip_prefix("wp_lang="))
                .find_map(supported)
        });
        locale.map_or_else(|| Self::site(c), Self)
    }
    pub(crate) fn install(language: &str) -> Self {
        Self(Locale::from_site(language))
    }
    fn code(self) -> &'static str {
        match self.0 {
            Locale::Japanese => "ja",
            Locale::English => "en_US",
        }
    }
    pub(crate) fn remember(self, c: &Ctx, r: &Http, out: &mut Response) -> Result<()> {
        if r.method == Method::GET
            && out.status().is_success()
            && supported(r.q.text("wp_lang", "")).is_some()
        {
            let secure = if c.base.starts_with("https://") {
                "; Secure"
            } else {
                ""
            };
            let cookie = format!(
                "wp_lang={}; Path={}/wp-login.php; HttpOnly; SameSite=Lax{secure}",
                self.code(),
                c.prefix
            );
            out.headers_mut().append(
                header::SET_COOKIE,
                HeaderValue::from_str(&cookie).map_err(Fault::internal)?,
            );
        }
        Ok(())
    }
    pub(crate) fn t(self, s: &'static str) -> &'static str {
        self.0.text("access", s)
    }
    fn document(self, root: &str, title: &str, body: &str) -> Response {
        let lang = self.0.html_lang();
        let mut out = html(format!(
            r#"<!doctype html><html lang="{lang}"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><link rel="stylesheet" href="{root}/assets/style.css"><title>{title}</title></head><body class="access"><main>{body}</main></body></html>"#
        ));
        out.headers_mut().insert(
            header::REFERRER_POLICY,
            HeaderValue::from_static("no-referrer"),
        );
        out.headers_mut()
            .insert(header::CONTENT_LANGUAGE, HeaderValue::from_static(lang));
        out
    }
    // Only pass reviewed, generated hidden fields. In particular, never
    // put a setup/reset key, password or post body into a GET selector.
    fn switch(self, url: &str, field: &str, hidden: &str) -> String {
        let (en, ja) = if self.0 == Locale::English {
            (" selected", "")
        } else {
            ("", " selected")
        };
        format!(
            r#"<form class="language-switcher" method="get" action="{url}">{hidden}<label><span>{}</span><select name="{field}"><option value="en_US" lang="en"{en}>English</option><option value="ja" lang="ja"{ja}>日本語</option></select></label><button type="submit">{}</button></form>"#,
            self.t("Language"),
            self.t("Change")
        )
    }
    pub(crate) fn setup(self, failed: bool) -> Response {
        let t = |s| self.t(s);
        let title = t("Set up your site");
        let url = "/wp-admin/install.php";
        let switch = self.switch(url, "language", "");
        let notice = if failed {
            format!(
                r#"<p role="alert">{}</p>"#,
                t("Review the setup key, site language, administrator name, address and password.")
            )
        } else {
            String::new()
        };
        self.document("",title,&format!(r#"<span class="mark" aria-hidden="true">W</span><h1>{title}</h1>{notice}
<form method="post" action="{url}">
<input type="hidden" name="language" value="{}">
<label>{}<input type="password" name="setup_key" minlength="32" autocomplete="off" required></label>
<label>{}<input name="title" maxlength="250" required></label>
<label>{}<input name="user" autocomplete="username" required></label>
<label>{}<input type="email" name="email" autocomplete="email" required></label>
<label>{}<input type="password" name="password" minlength="12" autocomplete="new-password" required aria-describedby="length"></label>
<small id="length">{}</small><button type="submit">{}</button></form>{switch}"#,
             self.code(),t("Setup key"),t("Site title"),t("Administrator"),t("Email"),t("Password"),t("Use at least 12 characters."),t("Create site")))
    }

    pub(crate) fn login(
        self,
        c: &Ctx,
        id: Option<i64>,
        notice: Option<(&'static str, bool)>,
    ) -> Result<Response> {
        if c.user.is_some() {
            return redirect(&auth::account_destination(c, id, "/wp-admin/"));
        }
        let root = &c.prefix;
        let url = format!("{root}/wp-login.php");
        let title = esc(&c.opt("blogname", "")?);
        let t = |s| self.t(s);
        let target = auth::return_field(id);
        let switch = self.switch(&url, "wp_lang", &target);
        let signup = if c.opt("users_can_register", "0")? == "1" {
            format!(
                r#"<a href="{url}?action=register">{}</a> · "#,
                t("Create account")
            )
        } else {
            String::new()
        };
        let notice = notice.map_or_else(String::new, |(message, failure)| {
            let role = if failure { "alert" } else { "status" };
            format!(r#"<p role="{role}">{}</p>"#, t(message))
        });
        let policy = crate::public::privacy_link(c)?;
        let login = t("Log in");
        Ok(self.document(root,&format!("{login} · {title}"),&format!(r#"<span class="mark" aria-hidden="true">W</span><p class="eyebrow">{title}</p><h1>{}</h1>{notice}
<form method="post" action="{url}">{target}
<label>{}<input name="log" autocomplete="username" required></label>
<label>{}<input name="pwd" type="password" autocomplete="current-password" required></label>
<label class="check"><input type="checkbox" name="rememberme" value="forever">{}</label>
<button type="submit">{login}</button></form>
<p>{signup}<a href="{url}?action=lostpassword">{}</a></p><p><a href="{root}/">← {} {title}</a></p>{policy}{switch}"#,
            t("Welcome back"),t("Username or email"),t("Password"),t("Remember me"),t("Lost your password?"),t("Back to"))))
    }

    pub(crate) fn layout(self, c: &Ctx, title: &'static str, body: &str) -> Response {
        let root = &c.prefix;
        let title = self.t(title);
        let back = self.t("Return to log in");
        let policy = crate::public::privacy_link(c).unwrap_or_default();
        self.document(
            root,
            title,
            &format!(r#"<h1>{title}</h1>{body}<a href="{root}/wp-login.php">{back}</a> {policy}"#),
        )
    }

    pub(crate) fn failure(self, c: &Ctx, r: &Http, error: Fault) -> Result<Response> {
        use StatusCode as S;
        if !browser(r)
            || !matches!(
                error.0,
                S::BAD_REQUEST
                    | S::UNAUTHORIZED
                    | S::FORBIDDEN
                    | S::CONFLICT
                    | S::TOO_MANY_REQUESTS
            )
        {
            return Err(error);
        }
        let action = r.q.text("action", "login");
        let message = match (error.0, action) {
            (S::TOO_MANY_REQUESTS, _) => "Please try again later.",
            (_, "login") => "Unable to log in. Check your username or email and password.",
            (S::BAD_REQUEST, "rp" | "resetpass") => {
                "The passwords must match and be at least 12 characters long."
            }
            (_, "rp" | "resetpass") => {
                "This reset link is invalid or expired. Ask your site operator for a new link."
            }
            (_, "register") => {
                "Unable to create this account. Check the available registration options and your entries."
            }
            _ => "This action is not available.",
        };
        let mut out = if action == "login" && c.user.is_none() {
            self.login(c, auth::return_post(c, &r.body)?, Some((message, true)))?
        } else {
            self.layout(
                c,
                "Request unsuccessful",
                &format!(r#"<p role="alert">{}</p>"#, self.t(message)),
            )
        };
        *out.status_mut() = error.0;
        Ok(out)
    }
}
