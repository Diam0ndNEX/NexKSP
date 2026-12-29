//! M5 chunk 6 — Kerbal crew (sim side).
//!
//! The stock experience-trait system, built on the machine-generated
//! [`trait_defs`] (Pilot/Engineer/Scientist/Tourist from Traits.cfg):
//!
//! - Stock career starts with exactly four named kerbals — Jebediah,
//!   Bill, Bob and Valentina Kerman (wiki-verified; the roster itself
//!   is code-side, not cfg — the mission `persistent.mission` files
//!   reference them but carry no stat data).
//! - Each kerbal carries per-trait **experience**; the experience→level
//!   curve lives in PC-only code (`KerbalExperience`), so levels are
//!   stored directly here until that code reaches the iPad. Stock
//!   levels run 0–5; the five `modifiers` values in the cfg map to
//!   levels 1–5 (level 0 = the base value 1.0 — documented
//!   assumption; the PC decode will confirm).
//! - Effect helpers implemented now (pure data lookups): g-force
//!   tolerance (crew survivability, feeds the landing/crash model) and
//!   the scientist science-return multiplier (feeds `ScienceStore`).
//!
//! Not implemented yet (documented): experience gain rules, level-up
//! curve, training/failure semantics, tourist funds behaviour.

use crate::trait_defs::{self, ExperienceTrait};

/// The stock starting roster (wiki-verified names; all Kerbans).
pub const START_ROSTER: [&str; 4] = [
    "Jebediah Kerman",
    "Bill Kerman",
    "Bob Kerman",
    "Valentina Kerman",
];

/// One kerbal's crew state: per-trait experience levels.
#[derive(Clone, Debug)]
pub struct Kerbal {
    pub name: String,
    /// Level per trait id (0 = untrained). Traits the kerbal does not
    /// carry are absent (stock: every kerbal carries exactly one
    /// experience trait; tourists carry Tourist).
    pub levels: Vec<(&'static str, i64)>,
}

impl Kerbal {
    /// A stock roster kerbal with no training (all levels 0).
    pub fn rookie(name: &str) -> Self {
        Kerbal {
            name: name.to_string(),
            levels: trait_defs::TRAITS.iter().map(|t| (t.name, 0i64)).collect(),
        }
    }

    pub fn level(&self, trait_id: &str) -> i64 {
        self.levels
            .iter()
            .find(|(t, _)| *t == trait_id)
            .map(|(_, l)| *l)
            .unwrap_or(0)
    }

    /// The g-force tolerance multiplier at this kerbal's level in the
    /// trait carrying `GeeForceTolerance` (stock: every non-tourist
    /// trait carries it; Tourist's is 0.75 flat). Level 0 ⇒ 1.0.
    pub fn gee_tolerance(&self) -> f64 {
        for (trait_id, level) in &self.levels {
            if let Some(t) = trait_defs::by_id(trait_id) {
                if let Some(m) = gee_modifier(t, *level) {
                    return m;
                }
            }
        }
        1.0
    }

    /// The scientist science-return multiplier (VesselScienceReturn at
    /// level). 1.0 for non-scientists or level 0.
    pub fn science_return_multiplier(&self) -> f64 {
        if let Some(s) = trait_defs::by_id("Scientist") {
            if let Some(m) = effect_modifier(s, "VesselScienceReturn", self.level("Scientist")) {
                return m;
            }
        }
        1.0
    }
}

/// GeeForceTolerance modifier for a trait at `level` (levels 1–5 index
/// the five cfg values; level 0 ⇒ `None` ⇒ caller falls back to 1.0).
fn gee_modifier(t: &ExperienceTrait, level: i64) -> Option<f64> {
    effect_modifier(t, "GeeForceTolerance", level)
}

/// Look up an effect's modifier at `level` (documented convention: the
/// five cfg values map to levels 1–5; level 0 and out-of-range ⇒ None).
fn effect_modifier(t: &ExperienceTrait, effect_name: &str, level: i64) -> Option<f64> {
    let e = t.effects.iter().find(|e| e.name == effect_name)?;
    let mods = e.modifiers?;
    if (1..=5).contains(&level) {
        Some(mods[(level - 1) as usize])
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roster_and_rookie_levels() {
        assert_eq!(START_ROSTER.len(), 4);
        let jeb = Kerbal::rookie("Jebediah Kerman");
        assert_eq!(jeb.level("Pilot"), 0);
        assert_eq!(jeb.gee_tolerance(), 1.0); // level 0 ⇒ base
        assert_eq!(jeb.science_return_multiplier(), 1.0);
    }

    #[test]
    fn pilot_gee_tolerance_scales_with_level() {
        let mut jeb = Kerbal::rookie("Jebediah Kerman");
        jeb.levels = vec![("Pilot", 3)];
        // Pilot GeeForceTolerance modifiers[2] = 1.6 (levels 1–5).
        assert_eq!(jeb.gee_tolerance(), 1.6);
        jeb.levels = vec![("Pilot", 5)];
        assert_eq!(jeb.gee_tolerance(), 2.0);
    }

    #[test]
    fn scientist_boosts_science_return() {
        let mut bob = Kerbal::rookie("Bob Kerman");
        bob.levels = vec![("Scientist", 2)];
        // Scientist VesselScienceReturn modifiers[1] = 1.1.
        assert_eq!(bob.science_return_multiplier(), 1.1);
        // A pilot does not boost science.
        let jeb = Kerbal::rookie("Jebediah Kerman");
        assert_eq!(jeb.science_return_multiplier(), 1.0);
    }

    #[test]
    fn tourist_flat_tolerance() {
        let mut t = Kerbal::rookie("Tourist Test");
        t.levels = vec![("Tourist", 4)];
        // Tourist GeeForceTolerance is 0.75 at every level.
        assert_eq!(t.gee_tolerance(), 0.75);
    }
}
