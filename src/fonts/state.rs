//! A site-local index over immutable font assets. Only numeric references
//! and known slugs/filenames are persisted. Nothing is fetched or uploaded.
use super::catalog::{self, Face, Family};
use crate::{
    data::Data,
    db,
    error::{Fault, Result},
    web::Ctx,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeSet, fmt::Write as _};

const KEY: &str = "_wpr_font_library_v1";
const MAX_ID: i64 = 9_007_199_254_740_991;
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Library {
    pub version: i64,
    cursor: i64,
    pub families: Vec<Installed>,
    body: i64,
    heading: i64,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Installed {
    pub id: i64,
    slug: String,
    pub faces: Vec<Variant>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Variant {
    pub id: i64,
    file: String,
}
fn invalid() -> Fault {
    Fault::conflict("Invalid font library. Restore a verified site backup.")
}
impl Installed {
    pub fn source(&self) -> Result<&'static Family> {
        catalog::family(&self.slug).ok_or_else(invalid)
    }
    pub fn variant(&self, id: i64) -> Result<&Variant> {
        self.faces
            .iter()
            .find(|v| v.id == id)
            .ok_or_else(Fault::not_found)
    }
    fn selectable(&self) -> Result<bool> {
        let font = self.source()?;
        Ok(self.faces.iter().any(|item| {
            font.face(&item.file).is_some_and(|face| {
                face.style == "normal" && matches!(face.weight, "400" | "300 900")
            })
        }))
    }
}
impl Variant {
    pub fn source(&self, font: &Family) -> Result<&'static Face> {
        font.face(&self.file).ok_or_else(invalid)
    }
}
impl Library {
    pub fn load(c: &Ctx) -> Result<Self> {
        let raw = c.opt(KEY, "")?;
        if raw.is_empty() {
            return Ok(Self::default());
        }
        if raw.len() > 4096 {
            return Err(invalid());
        }
        let library: Self = serde_json::from_str(&raw).map_err(|_| invalid())?;
        library.validate()?;
        Ok(library)
    }
    fn validate(&self) -> Result<()> {
        if !(0..=MAX_ID).contains(&self.version) || !(0..=self.version).contains(&self.cursor) {
            return Err(invalid());
        }
        let mut ids = BTreeSet::new();
        let mut slugs = BTreeSet::new();
        let mut files = BTreeSet::new();
        for family in &self.families {
            let font = family.source()?;
            if !ids.insert(family.id) || !slugs.insert(&family.slug) {
                return Err(invalid());
            }
            for variant in &family.faces {
                variant.source(font)?;
                if !ids.insert(variant.id) || !files.insert(&variant.file) {
                    return Err(invalid());
                }
            }
        }
        if ids.iter().any(|id| !(1..=self.cursor).contains(id)) {
            return Err(invalid());
        }
        for id in [self.body, self.heading] {
            if id != 0 && !self.family(id).map_err(|_| invalid())?.selectable()? {
                return Err(invalid());
            }
        }
        Ok(())
    }
    pub fn ensure_version(&self, d: &Data) -> Result<()> {
        if !d.has("wpr_fonts_version") {
            return Err(Fault::bad(
                "Provide wpr_fonts_version from the current font library.",
            ));
        }
        if d.number("wpr_fonts_version", -1)? != self.version {
            return Err(Fault::conflict(
                "The font library changed. Refresh and try again.",
            ));
        }
        Ok(())
    }
    pub fn persist(&mut self, c: &Ctx) -> Result<()> {
        self.version = (self.version + 1).max(self.cursor);
        self.validate()?;
        db::set(
            c.db,
            KEY,
            &serde_json::to_string(self).map_err(Fault::internal)?,
        )
    }
    pub fn family(&self, id: i64) -> Result<&Installed> {
        self.families
            .iter()
            .find(|f| f.id == id)
            .ok_or_else(Fault::not_found)
    }
    pub fn install(&mut self, font: &Family) -> Result<i64> {
        if self.families.iter().any(|f| f.slug == font.slug) {
            return Err(Fault::conflict("This font family is already installed."));
        }
        self.cursor += 1;
        self.families.push(Installed {
            id: self.cursor,
            slug: font.slug.into(),
            faces: vec![],
        });
        Ok(self.cursor)
    }
    pub fn add_face(&mut self, id: i64, face: &Face) -> Result<i64> {
        if id == self.body || id == self.heading {
            return Err(Fault::conflict(
                "Deselect the family before changing its faces.",
            ));
        }
        let item = self
            .families
            .iter_mut()
            .find(|f| f.id == id)
            .ok_or_else(Fault::not_found)?;
        if item.source()?.face(face.file).is_none() {
            return Err(Fault::bad("Face belongs to another family."));
        }
        if item.faces.iter().any(|v| v.file == face.file) {
            return Err(Fault::conflict("This font face is already installed."));
        }
        self.cursor += 1;
        item.faces.push(Variant {
            id: self.cursor,
            file: face.file.into(),
        });
        Ok(self.cursor)
    }
    pub fn remove(&mut self, id: i64, face: Option<i64>) -> Result<()> {
        if id == self.body || id == self.heading {
            return Err(Fault::conflict(
                "Deselect the family before removing it or its faces.",
            ));
        }
        let row = self
            .families
            .iter_mut()
            .find(|f| f.id == id)
            .ok_or_else(Fault::not_found)?;
        if let Some(face) = face {
            row.variant(face)?;
            row.faces.retain(|item| item.id != face);
        } else {
            self.families.retain(|item| item.id != id);
        }
        Ok(())
    }
    pub fn settings(&self, out: &mut Value) {
        out["wpr_fonts_version"] = json!(self.version);
        out["wpr_body_font"] = json!(self.body);
        out["wpr_heading_font"] = json!(self.heading);
    }
    pub fn select(&mut self, c: &Ctx, d: &Data) -> Result<()> {
        self.ensure_version(d)?;
        let body = d.number("wpr_body_font", self.body)?;
        let heading = d.number("wpr_heading_font", self.heading)?;
        for id in [body, heading] {
            if id != 0
                && !self
                    .family(id)
                    .map_err(|_| Fault::bad("Choose an installed font family or zero."))?
                    .selectable()?
            {
                return Err(Fault::bad(
                    "Install a normal face covering weight 400 before selecting this family.",
                ));
            }
        }
        if self.body != body || self.heading != heading {
            self.body = body;
            self.heading = heading;
            self.persist(c)?;
        }
        Ok(())
    }
    pub fn css(&self, c: &Ctx) -> Result<String> {
        let mut css = String::new();
        for (id, selector) in [
            (self.body, "body.site,body.site .prose,body.site .summary"),
            (self.heading, "body.site :is(h1,h2,h3,h4,h5,h6)"),
        ] {
            if id == 0 {
                continue;
            }
            let item = self.family(id)?;
            let font = item.source()?;
            if id != self.body || css.is_empty() {
                writeln!(
                    css,
                    "/* {}: {}/assets/native-fonts/{} */",
                    font.name, c.prefix, font.license
                )
                .unwrap();
                for variant in &item.faces {
                    let face = variant.source(font)?;
                    writeln!(css,"@font-face{{font-family:'WPR {}';font-style:{};font-weight:{};font-display:swap;src:url('{}/assets/native-fonts/{}') format('woff2')}}",
                        font.name,face.style,face.weight,c.prefix,face.file).unwrap();
                }
            }
            writeln!(
                css,
                "{selector}{{font-family:'WPR {}',{}}}",
                font.name, font.fallback
            )
            .unwrap();
        }
        Ok(css)
    }
}
