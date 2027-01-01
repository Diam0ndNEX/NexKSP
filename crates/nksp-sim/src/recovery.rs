//! M4 vessel recovery.
//!
//! Stock KSP: the Tracking Station's **Recover** removes a vessel and
//! pays funds (scaled by part cost), science (experiments aboard) and
//! crew experience. Recovery is available for any built vessel —
//! pre-launch ones simply pay nothing.
//!
//! ## Documented approximations
//!
//! - **Experiments aboard**: `science_gained` is 0 until experiment
//!   parts gain behaviour; [`crate::science::ScienceStore`] is the
//!   bank they will feed. Recovery funds themselves are the
//!   Phase 1 #2 economy — [`recover_with`] pays them.
//! - KSP's recover UI (Tracking Station) is app-side and out of scope
//!   for the sim crate.
//!
//! ## Recovery economy (Phase 1 #2)
//!
//! Stock `VesselRecovery.OnVesselRecovered` (verified 2026-12-31
//! against the decompiled Assembly-CSharp): the payout scales with
//! the vessel's part value and a recovery-site factor —
//! `landedAt` at the launch site pays 1.0, the KSC pays 0.98,
//! otherwise `lerp(0.98, 0.1, d / (R·π))` where `d` is the
//! great-circle distance from the space center. NexKSP has a single
//! launch site — the pad at (R, 0, 0) — so the KSC/runway tiers
//! collapse: within [`LAUNCH_SITE_RADIUS_M`] of the pad pays 1.0,
//! beyond it the stock distance curve. The radius stands in for
//! stock's biome check (documented approximation).

use crate::rails::RailsFlight;

/// What a recovery removed and paid.
#[derive(Clone, Debug, PartialEq)]
pub struct RecoveryReport {
    /// Name of the recovered vessel.
    pub vessel_name: String,
    /// Total mass recovered, kg (dry mass; the sim's `Vessel::mass_kg`
    /// includes residual fuel — stock recovery ignores fuel).
    pub mass_kg: f64,
    /// Science banked by the recovery (0 until experiment parts gain
    /// behaviour — documented).
    pub science_gained: f64,
    /// Funds paid (0 — no economy yet; documented).
    pub funds: f64,
}

/// Recover a vessel: report what it carried. The caller drops the
/// [`RailsFlight`] (KSP removes the vessel from the tracking station).
/// Every built vessel is recoverable (documented: pre-launch vessels
/// pay nothing, exactly as stock).
pub fn recover(f: &RailsFlight) -> RecoveryReport {
    RecoveryReport {
        vessel_name: f.vessel.name.clone(),
        mass_kg: f.vessel.mass_kg(),
        science_gained: 0.0, // experiments award nothing until they gain behaviour
        funds: 0.0,          // no economy yet
    }
}

/// Launch-site radius, m — the recovery-site factor is 1.0 inside it.
/// Stands in for stock's `landedAt` launch-site/KSC biome check
/// (documented approximation; see the module header).
pub const LAUNCH_SITE_RADIUS_M: f64 = 100.0;

/// Stock recovery-site factor (Phase 1 #2): `lerp(0.98, 0.1,
/// d / (R·π))` clamped to [0.1, 1.0] — verified 2026-12-31 against
/// the decompiled `VesselRecovery.OnVesselRecovered` (`num4`).
pub fn recovery_factor(distance_m: f64, body_radius_m: f64) -> f64 {
    let t = (distance_m / (body_radius_m * std::f64::consts::PI)).clamp(0.0, 1.0);
    (0.98 + (0.1 - 0.98) * t).clamp(0.1, 1.0)
}

/// Catalog purchase cost of one part by its [`PartDef::name`] — the
/// catalog title for VAB-built vessels, or the internal name. Stock
/// scales recovery with part value (`entryCost`); `cost` is our
/// proxy (documented). Unknown parts contribute 0.
fn part_cost_funds(def_name: &str) -> f64 {
    if let Some(cp) = crate::catalog::by_name(def_name) {
        return cp.cost;
    }
    crate::catalog::CATALOG
        .iter()
        .find(|c| c.title == def_name)
        .map_or(0.0, |c| c.cost)
}

/// Total catalog value of a vessel's parts, funds.
pub fn part_value_funds(v: &crate::vessel::Vessel) -> f64 {
    v.parts.iter().map(|p| part_cost_funds(p.def.name)).sum()
}

/// Great-circle distance (m) from the launch pad at (R, 0, 0) to the
/// vessel's position, on a body of `radius_m`.
pub fn distance_from_pad(pos: [f64; 3], radius_m: f64) -> f64 {
    let r = (pos[0] * pos[0] + pos[1] * pos[1] + pos[2] * pos[2]).sqrt();
    if r <= 0.0 {
        return 0.0;
    }
    let cos = (pos[0] / r).clamp(-1.0, 1.0);
    radius_m * cos.acos()
}

/// Recover a vessel WITH the Phase 1 #2 economy: stock-scaled funds —
/// part value × the recovery-site factor (1.0 at the pad, else the
/// stock distance curve). Science stays 0 until experiment parts gain
/// behaviour; stock also pays crew experience (no crew yet).
pub fn recover_with(f: &RailsFlight) -> RecoveryReport {
    let kerbin = crate::bodies::KERBIN;
    let d = distance_from_pad(f.state.pos, kerbin.radius_m);
    let factor = if d <= LAUNCH_SITE_RADIUS_M {
        1.0
    } else {
        recovery_factor(d, kerbin.radius_m)
    };
    let funds = part_value_funds(&f.vessel) * factor;
    RecoveryReport {
        vessel_name: f.vessel.name.clone(),
        mass_kg: f.vessel.mass_kg(),
        science_gained: 0.0,
        funds,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bodies::KERBIN;
    use crate::flight::VesselState;
    use crate::vessel::{template_rocket, template_rocket_orbital};

    #[test]
    fn recovery_reports_the_vessel_it_carrys() {
        let f = RailsFlight::new(
            template_rocket("Nex-RECOVER"),
            VesselState::on_pad(),
            &KERBIN,
        );
        let r = recover(&f);
        assert_eq!(r.vessel_name, "Nex-RECOVER");
        assert!(r.mass_kg > 0.0, "the template rocket has mass");
        assert_eq!(r.science_gained, 0.0);
        assert_eq!(r.funds, 0.0);
        // Recovery does not mutate the flight (the caller drops it).
        assert_eq!(f.vessel.name, "Nex-RECOVER");
    }

    #[test]
    fn recovery_works_mid_mission_and_on_landed_vessels() {
        // In flight (the mission template is mid-ascent when saved).
        let mut f = RailsFlight::new(
            template_rocket_orbital("Nex-MID"),
            VesselState::on_pad(),
            &KERBIN,
        );
        f.vessel.fire_stage();
        let r = recover(&f);
        assert_eq!(r.vessel_name, "Nex-MID");
        // Landed.
        let mut g = RailsFlight::new(
            template_rocket("Nex-LANDED"),
            VesselState::on_pad(),
            &KERBIN,
        );
        g.vessel.landed = true;
        let r2 = recover(&g);
        assert_eq!(r2.vessel_name, "Nex-LANDED");
        assert!(r2.mass_kg > 0.0);
    }

    // ---- Phase 1 #2 economy ----

    /// A catalog part by internal name (`roverWheel1`, 450 funds).
    fn wheel_part() -> crate::vessel::Part {
        crate::vessel::part(
            crate::vessel::PartDef {
                name: "roverWheel1",
                mass_dry_kg: 75.0,
                fuel_kg: 0.0,
                length_m: 0.3,
                radius_m: 0.25,
                engine: None,
                drag_cd: 1.0,
                drag_area_m2: 0.1,
                lift_area_m2: 0.0,
            },
            None,
            None,
        )
    }

    /// A catalog part by display title (`RFP-F Flag Flat`, 7.5 funds).
    fn flag_part() -> crate::vessel::Part {
        crate::vessel::part(
            crate::vessel::PartDef {
                name: "RFP-F Flag Flat",
                mass_dry_kg: 0.15,
                fuel_kg: 0.0,
                length_m: 0.1,
                radius_m: 0.1,
                engine: None,
                drag_cd: 1.0,
                drag_area_m2: 0.01,
                lift_area_m2: 0.0,
            },
            None,
            None,
        )
    }

    #[test]
    fn recovery_factor_follows_the_stock_curve() {
        let r = KERBIN.radius_m;
        // d = 0 → the stock KSC factor.
        assert!((recovery_factor(0.0, r) - 0.98).abs() < 1e-12);
        // d = R·π/2 → the lerp midpoint.
        let mid = recovery_factor(std::f64::consts::FRAC_PI_2 * r, r);
        assert!((mid - 0.54).abs() < 1e-12);
        // Antipodal → the stock floor.
        let far = recovery_factor(std::f64::consts::PI * r, r);
        assert!((far - 0.1).abs() < 1e-12);
        // Beyond the half-circumference stays clamped at the floor.
        assert!((recovery_factor(3.0 * std::f64::consts::PI * r, r) - 0.1).abs() < 1e-12);
    }

    #[test]
    fn distance_from_pad_is_great_circle() {
        let r = KERBIN.radius_m;
        // On the pad.
        assert!(distance_from_pad([r, 0.0, 0.0], r) < 1e-6);
        // 90° downrange.
        let q = distance_from_pad([0.0, r, 0.0], r);
        assert!((q - std::f64::consts::FRAC_PI_2 * r).abs() / r < 1e-9);
        // Antipodal.
        let a = distance_from_pad([-r, 0.0, 0.0], r);
        assert!((a - std::f64::consts::PI * r).abs() / r < 1e-9);
    }

    #[test]
    fn part_value_resolves_catalog_names_and_titles() {
        let v = crate::vessel::Vessel::new("T", vec![wheel_part(), flag_part()]);
        // 450 (by internal name) + 7.5 (by display title).
        assert!((part_value_funds(&v) - 457.5).abs() < 1e-9);
    }

    #[test]
    fn recover_with_pays_full_value_at_the_pad() {
        let v = crate::vessel::Vessel::new("Nex-PAY", vec![wheel_part(), flag_part()]);
        let f = RailsFlight::new(v, VesselState::on_pad(), &KERBIN);
        let r = recover_with(&f);
        assert_eq!(r.vessel_name, "Nex-PAY");
        // At the pad: factor 1.0 → full catalog value.
        assert!((r.funds - 457.5).abs() < 1e-9);
        assert_eq!(r.science_gained, 0.0);
    }

    #[test]
    fn recover_with_pays_the_distance_curve_away_from_the_pad() {
        let v = crate::vessel::Vessel::new("Nex-FAR", vec![wheel_part(), flag_part()]);
        let mut f = RailsFlight::new(v, VesselState::on_pad(), &KERBIN);
        // 90° downrange of the pad.
        f.state.pos = [0.0, KERBIN.radius_m, 0.0];
        let r = recover_with(&f);
        // d = R·π/2 → t = 0.5 → 457.5 × lerp(0.98, 0.1, 0.5)
        // = 457.5 × 0.54.
        assert!((r.funds - 457.5 * 0.54).abs() < 1e-6);
    }
}
