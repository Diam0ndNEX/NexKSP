//! M4 science: situation masks, experiment availability, science store.
//!
//! Stock data: [`crate::science_defs`] (machine-generated from the
//! install's `Squad/Resources/ScienceDefs.cfg` — 18 experiments with
//! situation masks and science values).
//!
//! Stock behaviour reproduced (KSP wiki + `CelestialBodyScienceParams`
//! class reference, both verified 2026-12-29):
//! - Situation bits: SrfLanded = 1, SrfSplashed = 2, FlyingLow = 4,
//!   FlyingHigh = 8, InSpaceLow = 16, InSpaceHigh = 32 (the cfg header
//!   is authoritative).
//! - FlyingLow/FlyingHigh split at `flyingAltitudeThreshold` = 18 000 m
//!   (stock `CelestialBodyScienceParams` default); InSpaceLow/High split
//!   at `spaceAltitudeThreshold` = 250 000 m.
//! - Escape-trajectory rule: a vessel crossing an atmosphere on an
//!   escape trajectory is **In Space Low** regardless of atmosphere
//!   (KSP wiki, Science page).
//! - An experiment is available when its `situationMask` intersects the
//!   vessel's current situation mask.
//!
//! ## Documented approximations
//!
//! - **Per-body science multipliers** (`landedDataValue` etc.) are
//!   stock 1.0 in the `CelestialBodyScienceParams` class defaults; the
//!   install's per-body overrides live in planet configs PC-only.
//!   [`ScienceStore::award`] takes the multiplier as a parameter
//!   (default 1.0 at call sites).
//! - **Biomes are unmodelled** (PQS terrain is M6): `biome_mask` is
//!   carried in the generated table but ignored by availability.
//! - **The award formula is simplified**: base value × multiplier,
//!   capped at `scienceCap`. KSP's full pipeline (data collection at
//!   `dataScale`, transmission vs recovery fractions, diminishing
//!   returns) needs the decompiled `ScienceExperiment.cs` (PC-only).
//! - **Persistence**: KSP stores science in the career persistence
//!   file; [`ScienceStore`] is in-memory until the science UI/economy
//!   chunk wires it into the save format.

use crate::science_defs::{self, ExperimentDef};
use bevy_ecs::prelude::*;

/// Situation bits (ScienceDefs.cfg header — authoritative).
pub const SRFLANDED: u8 = 1;
/// Surface splashed (ocean/liquid body).
pub const SRFSPLASHED: u8 = 2;
/// In atmosphere below [`FLYING_ALTITUDE_THRESHOLD_M`].
pub const FLYINGLOW: u8 = 4;
/// In atmosphere at/above [`FLYING_ALTITUDE_THRESHOLD_M`].
pub const FLYINGHIGH: u8 = 8;
/// In space below [`SPACE_ALTITUDE_THRESHOLD_M`].
/// (Stock name is mixed-case; the generator preserves it verbatim.)
#[allow(non_upper_case_globals)]
pub const INSPACELow: u8 = 16;
/// In space at/above [`SPACE_ALTITUDE_THRESHOLD_M`].
pub const INSPACEHIGH: u8 = 32;

/// FlyingLow/FlyingHigh split, m — stock
/// `CelestialBodyScienceParams.flyingAltitudeThreshold` default (per-body
/// overrides are PC-only).
pub const FLYING_ALTITUDE_THRESHOLD_M: f64 = 18_000.0;

/// InSpaceLow/InSpaceHigh split, m — stock
/// `CelestialBodyScienceParams.spaceAltitudeThreshold` default.
pub const SPACE_ALTITUDE_THRESHOLD_M: f64 = 250_000.0;

/// The vessel's current situation mask (bit set of [`SRFLANDED`] etc.).
///
/// `escaping` = the orbit is unbound (eccentricity ≥ 1 — the caller
/// derives it from the orbital elements, as `save::situation` does).
pub fn situation_mask(
    landed: bool,
    splashed: bool,
    in_atmosphere: bool,
    alt_m: f64,
    escaping: bool,
) -> u8 {
    if landed {
        return SRFLANDED;
    }
    if splashed {
        return SRFSPLASHED;
    }
    if in_atmosphere {
        // KSP wiki: crossing an atmosphere on an escape trajectory is
        // In Space Low regardless of atmosphere.
        if escaping {
            return INSPACELow;
        }
        if alt_m < FLYING_ALTITUDE_THRESHOLD_M {
            FLYINGLOW
        } else {
            FLYINGHIGH
        }
    } else if alt_m < SPACE_ALTITUDE_THRESHOLD_M {
        INSPACELow
    } else {
        INSPACEHIGH
    }
}

/// The stock experiments available in situation mask `mask` (stock
/// rule: `situationMask & mask != 0`). Biome filtering is unmodelled
/// until M6 (documented in the module header).
pub fn available(mask: u8) -> impl Iterator<Item = &'static ExperimentDef> {
    science_defs::EXPERIMENTS
        .iter()
        .filter(move |e| e.situation_mask & mask != 0)
}

/// Career-science ledger. In-memory until the science UI/economy chunk
/// wires persistence (documented in the module header).
#[derive(Clone, Debug, Default, PartialEq, Resource)]
pub struct ScienceStore {
    /// Total science points banked.
    pub points: f64,
}

impl ScienceStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Spend science (tech research — M5). Returns false when the bank
    /// cannot cover `amount` (the caller checks first; this is the
    /// enforcing variant).
    pub fn spend(&mut self, amount: f64) -> bool {
        if amount <= self.points {
            self.points -= amount;
            true
        } else {
            false
        }
    }

    /// Award one completed experiment: `baseValue × multiplier`,
    /// capped at the stock `scienceCap` (simplified — documented in the
    /// module header). Returns the points gained.
    pub fn award(&mut self, exp: &ExperimentDef, multiplier: f64) -> f64 {
        let gained = (exp.base_value * multiplier).min(exp.science_cap);
        self.points += gained;
        gained
    }
}

/// Run one experiment in the current situation (M5 chunk 9 — science
/// behaviour; closes the M4 follow-up "experiments awarding through
/// ScienceStore").
///
/// Stock pipeline (simplified — the full `ScienceExperiment.cs` /
/// `ScienceService` pipeline is PC-only): the experiment must be valid
/// for the current situation (its `situationMask`; stock greys invalid
/// experiments out), then its science is banked immediately via
/// [`ScienceStore::award`]. Stock distinguishes *transmit* (immediate,
/// reduced) from *recovery* (full value on vessel recovery); this
/// collapses both into `award` — the recovery multiplier is the
/// caller's job (documented follow-up).
///
/// `situation` is the caller's [`situation_mask`] result. Returns
/// `None` when the situation is invalid, `Some(points)` on success.
pub fn collect(
    store: &mut ScienceStore,
    exp: &ExperimentDef,
    situation: u8,
    multiplier: f64,
) -> Option<f64> {
    if exp.situation_mask & situation == 0 {
        return None;
    }
    Some(store.award(exp, multiplier))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collect_gates_on_situation_and_awards() {
        let mut store = ScienceStore::new();
        // surfaceSample: mask 3 (SRFLANDED | SRFSPLASHED), base 30, cap 40.
        let sample = science_defs::by_id("surfaceSample").unwrap();
        // Invalid situation (flying low): no points, None.
        assert!(collect(&mut store, sample, FLYINGLOW, 1.0).is_none());
        assert_eq!(store.points, 0.0);
        // Valid situation (landed): 30 × 1.0 = 30 (under the 40 cap).
        let gained = collect(&mut store, sample, SRFLANDED, 1.0).unwrap();
        assert_eq!(gained, 30.0);
        assert_eq!(store.points, 30.0);
        // Multiplier applies and the cap binds: 30 × 2 = 60 → 40.
        let gained2 = collect(&mut store, sample, SRFLANDED, 2.0).unwrap();
        assert_eq!(gained2, 40.0);
        assert_eq!(store.points, 70.0);
    }

    #[test]
    fn collect_valid_everywhere_experiment() {
        let mut store = ScienceStore::new();
        // crewReport: mask 63 — valid in every situation class.
        let report = science_defs::by_id("crewReport").unwrap();
        assert_eq!(report.situation_mask, 63);
        for sit in [
            SRFLANDED,
            SRFSPLASHED,
            FLYINGLOW,
            FLYINGHIGH,
            INSPACELow,
            INSPACEHIGH,
        ] {
            assert!(
                collect(&mut store, report, sit, 1.0).is_some(),
                "crewReport rejected in situation bit {sit}"
            );
        }
        assert!(store.points > 0.0);
    }

    #[test]
    fn situation_mask_cases() {
        // Surface beats everything.
        assert_eq!(situation_mask(true, false, true, 500.0, false), SRFLANDED);
        assert_eq!(
            situation_mask(false, true, false, -10.0, false),
            SRFSPLASHED
        );
        // Atmosphere corridors split at 18 km.
        assert_eq!(
            situation_mask(false, false, true, 10_000.0, false),
            FLYINGLOW
        );
        assert_eq!(
            situation_mask(false, false, true, 18_000.0, false),
            FLYINGHIGH
        );
        assert_eq!(
            situation_mask(false, false, true, 60_000.0, false),
            FLYINGHIGH
        );
        // Space corridors split at 250 km.
        assert_eq!(
            situation_mask(false, false, false, 100_000.0, false),
            INSPACELow
        );
        assert_eq!(
            situation_mask(false, false, false, 250_000.0, false),
            INSPACEHIGH
        );
        // Escape trajectory inside an atmosphere => In Space Low (KSP
        // wiki rule), regardless of altitude.
        assert_eq!(
            situation_mask(false, false, true, 10_000.0, true),
            INSPACELow
        );
        // ...but the rule does not apply outside an atmosphere (the
        // altitude split governs there).
        assert_eq!(
            situation_mask(false, false, false, 300_000.0, true),
            INSPACEHIGH
        );
    }

    #[test]
    fn availability_filters_by_mask() {
        // Landed on the surface: surface-capable experiments only.
        let landed: Vec<&str> = available(SRFLANDED).map(|e| e.id).collect();
        assert!(landed.contains(&"surfaceSample"), "mask 3 & 1 != 0");
        assert!(landed.contains(&"crewReport"), "mask 63 & 1 != 0");
        assert!(
            !landed.contains(&"infraredTelescope"),
            "mask 32 & 1 == 0 — space-only"
        );
        // Any situation: every stock experiment is available somewhere.
        assert_eq!(available(63).count(), science_defs::EXPERIMENTS.len());
        // Space-high only: the space-only experiments.
        let high: Vec<&str> = available(INSPACEHIGH).map(|e| e.id).collect();
        assert!(high.contains(&"infraredTelescope"));
        assert!(high.contains(&"magnetometer"));
    }

    #[test]
    fn award_caps_at_the_stock_science_cap() {
        let mut s = ScienceStore::new();
        let crew = science_defs::by_id("crewReport").unwrap(); // base 5, cap 5
        assert_eq!(s.award(crew, 1.0), 5.0);
        assert_eq!(s.award(crew, 3.0), 5.0, "capped at scienceCap");
        let goo = science_defs::by_id("mysteryGoo").unwrap(); // base 10, cap 13
        assert_eq!(s.award(goo, 2.0), 13.0, "capped at scienceCap");
        assert_eq!(s.points, 23.0); // 5 + 5 + 13
        // Multipliers below 1 pass through (documented simplified award).
        let mut s2 = ScienceStore::new();
        assert_eq!(s2.award(crew, 0.5), 2.5);
    }
}
