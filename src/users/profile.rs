//! Optional profile fields are private and don't change a published byline.
//! Store only an explicit preference; a blank locale follows the site.
use crate::{
    data::Data,
    db,
    error::{Fault, Result},
};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields, default)]
pub(super) struct Profile {
    first_name: String,
    last_name: String,
    nickname: String,
    locale: String,
}
fn key(id: i64) -> String {
    format!("_wpr_profile_v1_{id}")
}
impl Profile {
    pub(super) fn read(db: &Connection, id: i64) -> Result<Self> {
        let raw = db::opt(db, &key(id), "{}")?;
        serde_json::from_str(&raw).map_err(Fault::internal)
    }
    fn effective(&self, db: &Connection) -> Result<String> {
        let lang = if self.locale.is_empty() {
            db::opt(db, "WPLANG", "en_US")?
        } else {
            self.locale.clone()
        };
        Ok(if lang == "ja" { "ja" } else { "en_US" }.to_owned())
    }
    pub(super) fn add(&self, db: &Connection, login: &str, to: &mut Value) -> Result<()> {
        to["first_name"] = json!(self.first_name);
        to["last_name"] = json!(self.last_name);
        to["nickname"] = json!(if self.nickname.is_empty() {
            login
        } else {
            &self.nickname
        });
        to["locale"] = json!(self.effective(db)?);
        // The core locale field returns the resolved value. Retain the
        // distinction between "follow site" and an explicit matching choice.
        to["wpr_locale_preference"] = json!(self.locale);
        Ok(())
    }
    pub(super) fn merge(mut self, data: &Data) -> Result<Self> {
        for (name, dest) in [
            ("first_name", &mut self.first_name),
            ("last_name", &mut self.last_name),
            ("nickname", &mut self.nickname),
        ] {
            if let Some(raw) = data.0.get(name) {
                let text = raw
                    .as_str()
                    .ok_or_else(|| Fault::bad("Profile fields must be text."))?
                    .trim();
                if text.len() > 250
                    || text.chars().any(char::is_control)
                    || text.contains(['<', '>'])
                    || (name == "nickname" && text.is_empty())
                {
                    return Err(Fault::bad(
                        "Use plain text for names and a nonempty nickname (up to 250 bytes).",
                    ));
                }
                *dest = text.to_owned();
            }
        }
        if let Some(value) = data.0.get("locale") {
            self.locale = match value.as_str() {
                Some(locale @ ("" | "en_US" | "ja")) => locale.to_owned(),
                _ => return Err(Fault::bad("Choose the site default, en_US or ja.")),
            };
        }
        Ok(self)
    }
    pub(super) fn write(&self, db: &Connection, id: i64) -> Result<()> {
        if self.first_name.is_empty()
            && self.last_name.is_empty()
            && self.nickname.is_empty()
            && self.locale.is_empty()
        {
            remove(db, id)
        } else {
            db::set(
                db,
                &key(id),
                &serde_json::to_string(self).map_err(Fault::internal)?,
            )
        }
    }
}
pub(super) fn remove(db: &Connection, id: i64) -> Result<()> {
    db.execute("DELETE FROM wp_options WHERE option_name=?", [key(id)])?;
    Ok(())
}
pub(super) fn changed(d: &Data) -> bool {
    ["first_name", "last_name", "nickname", "locale"]
        .iter()
        .any(|key| d.has(key))
}
pub(crate) fn locale(db: &Connection, id: i64) -> Result<String> {
    Profile::read(db, id)?.effective(db)
}
