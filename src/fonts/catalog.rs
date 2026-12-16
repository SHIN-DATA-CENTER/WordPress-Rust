//! A local, finite font collection. Bytes and OFL notices are the exact
//! Twenty Twenty-Four assets in the pinned distribution. Filesystem paths,
//! CSS tokens and network destinations are never constructed from requests.
use crate::{
    error::{Fault, Result},
    web::{Ctx, content},
};
use axum::response::Response;
use serde_json::{Value, json};

pub(super) struct Family {
    pub slug: &'static str,
    pub name: &'static str,
    pub stack: &'static str,
    pub fallback: &'static str,
    pub faces: &'static [Face],
    pub license: &'static str,
    notice: &'static str,
}
pub(super) struct Face {
    pub file: &'static str,
    pub weight: &'static str,
    pub style: &'static str,
    bytes: &'static [u8],
}

macro_rules! original {
    ($p:literal) => {
        concat!("../../wp-content/themes/twentytwentyfour/assets/fonts/", $p)
    };
}
pub(super) const FAMILIES: &[Family] = &[
    Family {
        slug: "inter",
        name: "Inter",
        stack: "\"Inter\", sans-serif",
        fallback: "sans-serif",
        license: "inter-LICENSE.txt",
        notice: include_str!(original!("inter/LICENSE.txt")),
        faces: &[Face {
            file: "inter-variable.woff2",
            weight: "300 900",
            style: "normal",
            bytes: include_bytes!(original!("inter/Inter-VariableFont_slnt,wght.woff2")),
        }],
    },
    Family {
        slug: "cardo",
        name: "Cardo",
        stack: "Cardo",
        fallback: "serif",
        license: "cardo-LICENSE.txt",
        notice: include_str!(original!("cardo/LICENSE.txt")),
        faces: &[
            Face {
                file: "cardo-normal-400.woff2",
                weight: "400",
                style: "normal",
                bytes: include_bytes!(original!("cardo/cardo_normal_400.woff2")),
            },
            Face {
                file: "cardo-italic-400.woff2",
                weight: "400",
                style: "italic",
                bytes: include_bytes!(original!("cardo/cardo_italic_400.woff2")),
            },
            Face {
                file: "cardo-normal-700.woff2",
                weight: "700",
                style: "normal",
                bytes: include_bytes!(original!("cardo/cardo_normal_700.woff2")),
            },
        ],
    },
];

pub(super) fn family(slug: &str) -> Option<&'static Family> {
    FAMILIES.iter().find(|f| f.slug == slug)
}
impl Family {
    pub(super) fn settings(&self) -> Value {
        json!({"name":self.name,"slug":self.slug,"fontFamily":self.stack})
    }
    pub(super) fn face(&self, file: &str) -> Option<&'static Face> {
        self.faces.iter().find(|f| f.file == file)
    }
    pub(super) fn license_url(&self, c: &Ctx) -> String {
        format!("{}/assets/native-fonts/{}", c.base, self.license)
    }
}
impl Face {
    pub(super) fn settings(&self, c: &Ctx, f: &Family) -> Value {
        let mut data = json!({"fontFamily":f.name,"fontStyle":self.style,"fontWeight":self.weight,
            "src":[format!("{}/assets/native-fonts/{}",c.base,self.file)]});
        if f.slug == "inter" {
            data["fontStretch"] = json!("normal");
        }
        data
    }
}
pub(super) fn collection(c: &Ctx) -> Value {
    let base = format!("{}/wp-json/wp/v2/font-collections", c.base);
    let items:Vec<_>=FAMILIES.iter().map(|family|{
        let mut settings=family.settings();
        settings["fontFace"]=Value::Array(family.faces.iter().map(|f|f.settings(c,family)).collect());
        json!({"font_family_settings":settings,"categories":[family.fallback],"wpr_license":family.license_url(c)})
    }).collect();
    json!({"slug":"bundled","name":"Twenty Twenty-Four","description":"Inter and Cardo, self-hosted from the bundled WordPress theme.",
        "categories":[{"slug":"sans-serif","name":"Sans Serif"},{"slug":"serif","name":"Serif"}],
        "font_families":items,"_links":{"self":[{"href":format!("{base}/bundled")}],"collection":[{"href":base}]}})
}
pub(crate) fn asset(file: &str) -> Result<Response> {
    for family in FAMILIES {
        if file == family.license {
            return Ok(content("text/plain; charset=utf-8", family.notice));
        }
        if let Some(face) = family.face(file) {
            return Ok(content("font/woff2", face.bytes));
        }
    }
    Err(Fault::not_found())
}
