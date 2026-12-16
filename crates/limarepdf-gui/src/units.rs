//! The units lengths are shown in (#242): inches, millimetres or points, chosen with a
//! ruler's right-click menu or in the Settings window, at first the region's, as Word's.
//! The app puts them in egui's memory each frame ([`set`]), so every length box reads them
//! ([`crate::spin::Spin::length`]) and the rulers are drawn in them. Font sizes and line
//! widths stay in points, as Word's.

use eframe::egui;
pub use limarepdf_core::Unit;

fn id() -> egui::Id {
    egui::Id::unique("limarepdf-units")
}

/// Shows lengths in `unit` from now on.
pub fn set(ctx: &egui::Context, unit: Unit) {
    ctx.data_mut(|d| d.insert_temp(id(), unit));
}

/// The units lengths are shown in: points until the app sets them, as for a box tried on
/// its own.
pub fn get(ctx: &egui::Context) -> Unit {
    ctx.data(|d| d.get_temp(id())).unwrap_or(Unit::Pt)
}

/// The unit's name in menus and the Settings window.
pub fn label(unit: Unit) -> &'static str {
    match unit {
        Unit::In => "Inches",
        Unit::Mm => "Millimetres",
        Unit::Pt => "Points",
    }
}

/// The unit's name in the settings file.
pub fn key(unit: Unit) -> &'static str {
    match unit {
        Unit::In => "inches",
        Unit::Mm => "millimetres",
        Unit::Pt => "points",
    }
}

/// The unit the settings file names `key`.
pub fn from_key(key: &str) -> Option<Unit> {
    Unit::ALL.into_iter().find(|&u| self::key(u) == key)
}

/// How far a length box's arrows step it, in `unit`: a tenth of an inch, a millimetre or
/// a point, as Word's.
pub fn step(unit: Unit) -> f64 {
    match unit {
        Unit::In => 0.1,
        Unit::Mm | Unit::Pt => 1.0,
    }
}

/// The names a unit may be typed with after a number, longest first so "inches" isn't read
/// as "in" and "es", and how many points each is. Centimetres are taken too, as Word takes
/// them.
const TYPED: [(&str, f32); 11] = [
    ("millimetres", 72.0 / 25.4),
    ("centimetres", 72.0 / 2.54),
    ("inches", 72.0),
    ("points", 1.0),
    ("inch", 72.0),
    ("mm", 72.0 / 25.4),
    ("cm", 72.0 / 2.54),
    ("in", 72.0),
    ("pt", 1.0),
    ("\"", 72.0),
    ("″", 72.0),
];

/// `text` with the name of a unit at its end taken off, and how many points one of that
/// unit is; `None` when it ends in no unit's name.
pub(crate) fn unit_typed(text: &str) -> (&str, Option<f32>) {
    let t = text.trim();
    for (name, per) in TYPED {
        let Some(cut) = t.len().checked_sub(name.len()) else {
            continue;
        };
        if t.is_char_boundary(cut) && t[cut..].eq_ignore_ascii_case(name) {
            return (t[..cut].trim_end(), Some(per));
        }
    }
    (t, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units_are_named_and_kept_by_name() {
        for u in Unit::ALL {
            assert_eq!(from_key(key(u)), Some(u));
        }
        assert_eq!(from_key("furlongs"), None);
        assert_eq!(label(Unit::Mm), "Millimetres");
        let ctx = egui::Context::default();
        assert_eq!(get(&ctx), Unit::Pt);
        set(&ctx, Unit::In);
        assert_eq!(get(&ctx), Unit::In);
    }

    #[test]
    fn a_unit_typed_after_a_number_is_read() {
        assert_eq!(unit_typed("1 in"), ("1", Some(72.0)));
        assert_eq!(unit_typed(" 2.5 Inches "), ("2.5", Some(72.0)));
        assert_eq!(unit_typed("25mm"), ("25", Some(72.0 / 25.4)));
        assert_eq!(unit_typed("3 cm"), ("3", Some(72.0 / 2.54)));
        assert_eq!(unit_typed("72 PT"), ("72", Some(1.0)));
        assert_eq!(unit_typed("1\""), ("1", Some(72.0)));
        assert_eq!(unit_typed("12"), ("12", None));
        assert_eq!(unit_typed("walrus"), ("walrus", None));
    }
}
