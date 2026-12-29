//! M4 vessel recovery.
//!
//! Stock KSP: the Tracking Station's **Recover** removes a vessel and
//! pays funds (scaled by part cost), science (experiments aboard) and
//! crew experience. Recovery is available for any built vessel —
//! pre-launch ones simply pay nothing.
//!
//! ## Documented approximations
//!
//! - **No economy/experience yet**: [`RecoveryReport::funds`] is 0
//!   until the economy chunk (M5+) lands; stock recovery funds scale
//!   with part `cost`/`entryCost` (present in the catalog for 506
//!   parts — wiring is the economy chunk's job).
//! - **No experiments aboard yet**: `science_gained` is 0 until
//!   experiment parts gain behaviour; [`crate::science::ScienceStore`]
//!   is the bank they will feed.
//! - KSP's recover UI (Tracking Station) is app-side and out of scope
//!   for the sim crate.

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
}
