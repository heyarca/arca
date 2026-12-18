//! The companion's skins — same creature, different coats. A port of the
//! Swift `SkinPalette` (the framework-free data layer the app and widget
//! share) and `SkinPricing` from `CompanionProgress.swift`. The originals
//! are cheap; the rare glows cost a few good weeks of work.

use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

/// The coat the companion owns and wears from the first launch.
pub const DEFAULT_SKIN_ID: &str = "ember";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct Skin {
    pub id: String,
    pub name: String,
    pub flavor: String,
    /// Brand palette stops, as 0xRRGGBB — the values the Swift app and
    /// widget render from.
    pub hi: u32,
    pub mid: u32,
    pub lo: u32,
    pub fin: u32,
}

pub static SKINS: LazyLock<Vec<Skin>> = LazyLock::new(|| {
    vec![
        Skin {
            id: "ember".into(),
            name: "Ember".into(),
            flavor: "The original flame.".into(),
            hi: 0xff9d6b,
            mid: 0xf75b2b,
            lo: 0xe2331a,
            fin: 0xe2331a,
        },
        Skin {
            id: "tide".into(),
            name: "Tide".into(),
            flavor: "Deep-water calm.".into(),
            hi: 0x7da9f5,
            mid: 0x477ee9,
            lo: 0x2f5fc4,
            fin: 0x2f5fc4,
        },
        Skin {
            id: "blossom".into(),
            name: "Blossom".into(),
            flavor: "Sharp and sweet.".into(),
            hi: 0xff7d9c,
            mid: 0xfb2d54,
            lo: 0xd11840,
            fin: 0xd11840,
        },
        Skin {
            id: "moss".into(),
            name: "Moss".into(),
            flavor: "Grows on you.".into(),
            hi: 0x6fe0a2,
            mid: 0x34c771,
            lo: 0x1f9e54,
            fin: 0x1f9e54,
        },
        Skin {
            id: "aurum".into(),
            name: "Aurum".into(),
            flavor: "Money never blinks.".into(),
            hi: 0xffd37a,
            mid: 0xf0a72b,
            lo: 0xc97f0e,
            fin: 0xc97f0e,
        },
        Skin {
            id: "wisp".into(),
            name: "Wisp".into(),
            flavor: "A ghost of the deep night.".into(),
            hi: 0x9ff5f0,
            mid: 0x2ed3de,
            lo: 0x0e7c8c,
            fin: 0x0e7c8c,
        },
    ]
});

pub fn skin(skin_id: &str) -> Option<&'static Skin> {
    SKINS.iter().find(|skin| skin.id == skin_id)
}

/// The price in coins. Unlike the Swift `SkinPricing` table, which priced
/// unknown ids at 80, unknown ids price to nothing: the shop only sells the
/// catalog, and every catalog id is priced here.
pub fn skin_price(skin_id: &str) -> Option<i64> {
    match skin_id {
        "ember" => Some(0),
        "tide" | "moss" => Some(60),
        "blossom" => Some(90),
        "aurum" => Some(140),
        "wisp" => Some(180),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prices_match_swift_table() {
        assert_eq!(skin_price("ember"), Some(0));
        assert_eq!(skin_price("tide"), Some(60));
        assert_eq!(skin_price("moss"), Some(60));
        assert_eq!(skin_price("blossom"), Some(90));
        assert_eq!(skin_price("aurum"), Some(140));
        assert_eq!(skin_price("wisp"), Some(180));
        assert_eq!(skin_price("not-a-skin"), None);
    }

    #[test]
    fn default_skin_is_the_original() {
        assert_eq!(DEFAULT_SKIN_ID, "ember");
        assert_eq!(skin("ember").map(|skin| skin.name.as_str()), Some("Ember"));
    }
}
