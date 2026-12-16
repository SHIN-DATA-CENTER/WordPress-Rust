//! Bounded WordPress image settings and resize math shared by upload,
//! import, edit, recovery, and site health. No filter callbacks are executed.
use crate::{
    db,
    error::{Fault, Result},
};
use rusqlite::Connection;
use serde_json::{Value, json};

pub(crate) const MAX: u32 = 2048;
pub(crate) const OPTIONS: [(&str, u32); 8] = [
    ("thumbnail_size_w", 150),
    ("thumbnail_size_h", 150),
    ("medium_size_w", 300),
    ("medium_size_h", 300),
    ("medium_large_size_w", 768),
    ("medium_large_size_h", 0),
    ("large_size_w", 1024),
    ("large_size_h", 1024),
];
pub(crate) fn dimension(key: &str) -> bool {
    OPTIONS.iter().any(|(name, _)| *name == key)
}
pub(crate) fn imported(key: &str, value: &str) -> Option<String> {
    if key == "thumbnail_crop" {
        return match value {
            "0" | "" => Some("0".into()),
            "1" => Some("1".into()),
            _ => None,
        };
    }
    value
        .parse::<u32>()
        .ok()
        .filter(|n| *n <= MAX && dimension(key))
        .map(|n| n.to_string())
}
pub(crate) fn early(
    db: &Connection,
    options: &std::collections::HashMap<&str, &str>,
) -> Result<()> {
    // MySQL imports apply settings only on a fresh, empty site. Media arrives
    // before front-page references are resolved, so stage only these options
    // inside the importer's transaction, using the same validation as its report.
    if db.is_autocommit() {
        return Err(Fault::conflict("Expected transactional image import."));
    }
    for (key, value) in options {
        if (dimension(key) || *key == "thumbnail_crop")
            && let Some(v) = imported(key, value)
        {
            db::set(db, key, &v)?;
        }
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Policy {
    dimensions: [u32; 8],
    crop: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Target {
    pub label: &'static str,
    pub width: u32,
    pub height: u32,
    pub crop_w: u32,
    pub crop_h: u32,
}

impl Policy {
    pub(crate) fn load(db: &Connection) -> Result<Self> {
        let mut out = Self {
            dimensions: OPTIONS.map(|(_, v)| v),
            crop: true,
        };
        let mut q=db.prepare_cached("SELECT option_name,option_value FROM wp_options WHERE option_name IN (?1,?2,?3,?4,?5,?6,?7,?8,'thumbnail_crop')")?;
        let mut rows = q.query(OPTIONS.map(|(key, _)| key))?;
        while let Some(row) = rows.next()? {
            let name: String = row.get(0)?;
            let value: String = row.get(1)?;
            if name == "thumbnail_crop" {
                out.crop = value == "1";
            } else if let Some(i) = OPTIONS.iter().position(|(key, _)| *key == name)
                && let Ok(number) = value.parse::<u32>()
                && number <= MAX
            {
                out.dimensions[i] = number;
            }
        }
        Ok(out)
    }
    pub(crate) fn settings(&self, result: &mut Value) {
        for ((name, _), number) in OPTIONS.into_iter().zip(self.dimensions) {
            result[name] = json!(number)
        }
        result["thumbnail_crop"] = json!(self.crop);
    }
    pub(super) fn expected(&self, w: u32, h: u32) -> impl Iterator<Item = Target> + '_ {
        let [tw, th, mw, mh, mlw, mlh, lw, lh] = self.dimensions;
        [
            ("thumbnail", tw, th, self.crop),
            ("medium", mw, mh, false),
            ("medium_large", mlw, mlh, false),
            ("large", lw, lh, false),
            ("1536x1536", 1536, 1536, false),
            ("2048x2048", 2048, 2048, false),
        ]
        .into_iter()
        .filter_map(move |(name, max_w, max_h, crop)| target(name, w, h, max_w, max_h, crop))
    }
}

fn target(label: &'static str, w: u32, h: u32, mw: u32, mh: u32, crop: bool) -> Option<Target> {
    if w == 0 || h == 0 || (mw == 0 || w <= mw) && (mh == 0 || h <= mh) {
        return None;
    }
    let (fw, fh) = (f64::from(w), f64::from(h));
    // 7.2 image_resize_dimensions and wp_constrain_dimensions. A zero
    // constraint means proportional, never "stretch to the other bound".
    let (width, height, crop_w, crop_h) = if crop && mw > 0 && mh > 0 {
        let (x, y) = (w.min(mw), h.min(mh));
        let scale = (f64::from(x) / fw).max(f64::from(y) / fh);
        let projected = |v, limit| ((f64::from(v) / scale).round() as u32).clamp(1, limit);
        (x, y, projected(x, w), projected(y, h))
    } else {
        let ratio = |current: u32, max: u32| {
            if max > 0 && current > max {
                f64::from(max) / f64::from(current)
            } else {
                1.0
            }
        };
        let (rx, ry) = (ratio(w, mw), ratio(h, mh));
        let larger = rx.max(ry);
        let scale =
            if (fw * larger).round() > f64::from(mw) || (fh * larger).round() > f64::from(mh) {
                rx.min(ry)
            } else {
                larger
            };
        let fit = |current: u32, max: u32| {
            let n = ((f64::from(current) * scale).round() as u32).clamp(1, current);
            if max > 0 && current > max && n == max - 1 {
                max
            } else {
                n
            }
        };
        (fit(w, mw), fit(h, mh), w, h)
    };
    // wp_fuzzy_number_match skips sizes within a pixel on both axes.
    if w.abs_diff(width) <= 1 && h.abs_diff(height) <= 1 {
        return None;
    }
    Some(Target {
        label,
        width,
        height,
        crop_w,
        crop_h,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_enlargement_disabled_axes_center_crop_and_rounding() {
        let dim = |w, h, mw, mh, crop| {
            target("example", w, h, mw, mh, crop).map(|s| (s.width, s.height, s.crop_w, s.crop_h))
        };
        assert_eq!(dim(160, 120, 150, 150, true), Some((150, 120, 150, 120)));
        assert_eq!(dim(160, 120, 150, 150, false), Some((150, 113, 160, 120)));
        assert_eq!(dim(400, 300, 180, 100, true), Some((180, 100, 400, 222)));
        assert_eq!(dim(300, 1200, 768, 0, false), None);
        assert_eq!(
            dim(2000, 3000, 768, 0, false),
            Some((768, 1152, 2000, 3000))
        );
        assert_eq!(dim(800, 400, 0, 100, true), Some((200, 100, 800, 400)));
        assert_eq!(dim(150, 151, 150, 150, true), None);
        assert_eq!(dim(500, 400, 0, 0, true), None);
        assert_eq!(dim(8192, 1, 80, 80, true), Some((80, 1, 80, 1)));
    }
}
