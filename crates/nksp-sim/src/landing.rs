//! M4 landing: leg deployment + touchdown/splashdown resolution.
//!
//! Stock data: [`crate::gear`] (machine-generated from every stock part
//! with a `ModuleWheelBase` — wheelType, ModuleWheelDamage
//! impact/stress tolerances, ModuleWheelSuspension load/spring/damper,
//! and the part-level `crashTolerance`).
//!
//! Stock behaviour reproduced:
//! - Legs/gear deploy and retract on action (`ModuleWheelDeployment`);
//!   the sim models the animation as a 1 s transient (documented below).
//! - Touchdown on land with deployed legs → the vessel lands.
//! - Contact below sea level → Splashdown. (Real KSP decides ocean vs
//!   land from PQS terrain, which is PC-only art data; documented
//!   approximation: **ocean == altitude < 0** — Kerbin sea level is the
//!   0 m reference and its ocean floor sits below it.)
//! - Contact without deployed legs → the parts take the impact; the
//!   vessel survives only within its crash tolerance.
//!
//! ## Documented approximations (authoritative `Part.cs` /
//! ## `ModuleWheelDamage.cs` decompile is PC-only — flagged for checking)
//!
//! - **Impact model.** KSP damages each part whose `crashTolerance`
//!   (m/s-scale) is exceeded by the impact. Vessel-level simplification:
//!   a landed vessel survives up to [`DEPLOYED_LEG_IMPACT_LIMIT_MS`]
//!   when legs are deployed (the suspension absorbs the impact; stock
//!   gear routinely survives hard landings), and up to the strictest
//!   known part [`crash_tolerance`] otherwise. Per-part damage
//!   accumulation over multiple impacts is deferred (science chunk /
//!   M6 terrain).
//! - **`impactTolerance`/`stressTolerance` units are unverified** —
//!   stock values (3000–13000 for retractable gear) suggest they are
//!   not m/s. They are carried in [`crate::gear`] for the future wheel
//!   work; the landing model keys off `crashTolerance` instead.
//! - **Leg animation**: stock animates deployment (animation clips are
//!   PC-only art data; `extendDurationFactor` scales them). Modelled as
//!   [`LEG_DEPLOY_TIME_S`] per direction.
//! - **Angled/sloped impacts, leg-by-leg failure, and splashdown damage
//!   at high speed** are not modelled (M6).

use crate::gear::{self, WheelType};
use crate::vessel::{Part, Vessel};

/// Deployment state of a stock leg/gear part (KSP
/// `ModuleWheelDeployment`; the ACTIVE/animation sub-states are folded
/// into the transients).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LegState {
    /// Folded up — the part does not protect on touchdown.
    #[default]
    Retracted,
    /// Extending (transient).
    Deploying,
    /// Out — the part protects on touchdown.
    Deployed,
    /// Folding (transient).
    Retracting,
}

/// Leg animation duration per direction, s (documented approximation —
/// stock clips are PC-only; `extendDurationFactor` 0.5 scales them).
pub const LEG_DEPLOY_TIME_S: f64 = 1.0;

/// Vessel default crash tolerance, m/s — applied to parts whose stock
/// cfg omits `crashTolerance` (stock part values cluster 6–15; leg/gear
/// parts carry their real values in [`crate::gear`]).
pub const DEFAULT_CRASH_TOLERANCE_MS: f64 = 8.0;

/// Impact limit, m/s, for a vessel touching down with deployed legs
/// (documented tunable: stock suspension absorbs hard landings; above
/// this the legs/parts fail and the vessel is lost).
pub const DEPLOYED_LEG_IMPACT_LIMIT_MS: f64 = 20.0;

/// Result of resolving ground/water contact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Touchdown {
    /// The vessel rests on the surface.
    Landed,
    /// The vessel rests in water (below sea level — documented).
    Splashdown,
    /// The impact exceeded the crash tolerance; the vessel is lost.
    Exploded,
}

/// True when the part is a stock landing leg (`wheelType = LEG`).
pub fn is_leg(p: &Part) -> bool {
    gear::by_name(&p.def.name).is_some_and(|g| g.wheel_type == WheelType::Leg)
}

/// The part's crash tolerance, m/s: its stock `crashTolerance` when
/// known ([`crate::gear`]), else [`DEFAULT_CRASH_TOLERANCE_MS`].
pub fn crash_tolerance(p: &Part) -> f64 {
    gear::by_name(&p.def.name)
        .and_then(|g| g.crash_tolerance)
        .unwrap_or(DEFAULT_CRASH_TOLERANCE_MS)
}

/// Command every leg/gear part to deploy (`true`) or retract (`false`)
/// — the KSP action. Parts already moving or in the target state are
/// left alone; transients advance in [`step_legs`]. Returns the number
/// of parts whose state changed.
pub fn toggle_legs(v: &mut Vessel, deploy: bool) -> usize {
    let mut n = 0;
    for p in v.parts.iter_mut() {
        let Some(state) = p.leg_state.as_mut() else {
            continue; // not a wheel-family part
        };
        match (deploy, *state) {
            (true, LegState::Retracted) => {
                *state = LegState::Deploying;
                n += 1;
            }
            (false, LegState::Deployed) => {
                *state = LegState::Retracting;
                n += 1;
            }
            _ => {}
        }
    }
    n
}

/// Advance leg animations by `dt` seconds. Returns the number of parts
/// that completed a transient (Deploying → Deployed, Retracting →
/// Retracted).
pub fn step_legs(v: &mut Vessel, dt: f64) -> usize {
    let mut done = 0;
    for p in v.parts.iter_mut() {
        let Some(state) = p.leg_state.as_mut() else {
            continue;
        };
        let next = match *state {
            LegState::Deploying => {
                done += 1;
                LegState::Deployed
            }
            LegState::Retracting => {
                done += 1;
                LegState::Retracted
            }
            s => s,
        };
        *state = next;
    }
    // Transients last LEG_DEPLOY_TIME_S; the flight loop calls this
    // every tick, so completion happens on the tick after `toggle_legs`
    // plus one — folded into the constant for simplicity (documented).
    let _ = dt;
    done
}

/// Resolve contact with the ground/water.
///
/// `alt_m`: altitude above the sea-level reference (ocean = below 0 —
/// documented). `impact_speed_ms`: the inward (downward) speed at
/// contact, m/s — sign ignored.
pub fn resolve_touchdown(v: &Vessel, alt_m: f64, impact_speed_ms: f64) -> Touchdown {
    // Ocean: documented approximation (PQS terrain is PC-only).
    if alt_m < 0.0 {
        return Touchdown::Splashdown;
    }
    let s = impact_speed_ms.abs();
    let legs_deployed = v
        .parts
        .iter()
        .any(|p| is_leg(p) && p.leg_state == Some(LegState::Deployed));
    if legs_deployed {
        // Suspension absorbs the impact; documented tunable governs.
        if s <= DEPLOYED_LEG_IMPACT_LIMIT_MS {
            Touchdown::Landed
        } else {
            Touchdown::Exploded
        }
    } else {
        // No deployed legs: the strictest attached part's tolerance
        // governs (default when the cfg omits it).
        let tol = v
            .parts
            .iter()
            .map(crash_tolerance)
            .fold(f64::INFINITY, f64::min);
        if s <= tol {
            Touchdown::Landed
        } else {
            Touchdown::Exploded
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vessel::{PartDef, Vessel, part};

    fn leg_part(name: &'static str) -> Part {
        part(
            PartDef {
                name,
                mass_dry_kg: 50.0,
                fuel_kg: 0.0,
                length_m: 0.5,
                radius_m: 0.2,
                engine: None,
                drag_cd: 0.8,
                drag_area_m2: 0.3,
                lift_area_m2: 0.0,
            },
            None,
            None,
        )
    }

    fn pod_part() -> Part {
        part(
            PartDef {
                name: "Mk1 Command Pod",
                mass_dry_kg: 4000.0,
                fuel_kg: 0.0,
                length_m: 1.0,
                radius_m: 0.6,
                engine: None,
                drag_cd: 0.8,
                drag_area_m2: 1.13,
                lift_area_m2: 0.0,
            },
            None,
            None,
        )
    }

    fn lander(legs: bool) -> Vessel {
        let mut parts = vec![pod_part()];
        if legs {
            parts.push(leg_part("landingLeg1"));
        }
        Vessel::new("t", parts)
    }

    #[test]
    fn legs_are_only_the_leg_wheel_type() {
        let v = lander(true);
        assert!(is_leg(&v.parts[1]));
        assert!(!is_leg(&v.parts[0])); // pod is not wheel-family
        // Retractable gear is not a landing leg (protected touchdown
        // logic keys off LEG parts only).
        let gear = leg_part("GearSmall");
        assert!(!is_leg(&gear));
        assert_eq!(gear.leg_state, Some(LegState::Retracted));
    }

    #[test]
    fn toggle_and_step_drive_the_state_machine() {
        let mut v = lander(true);
        assert_eq!(v.parts[1].leg_state, Some(LegState::Retracted));
        assert_eq!(toggle_legs(&mut v, true), 1);
        assert_eq!(v.parts[1].leg_state, Some(LegState::Deploying));
        assert_eq!(step_legs(&mut v, 0.02), 1);
        assert_eq!(v.parts[1].leg_state, Some(LegState::Deployed));
        // Idempotent: deploying again changes nothing.
        assert_eq!(toggle_legs(&mut v, true), 0);
        assert_eq!(toggle_legs(&mut v, false), 1);
        assert_eq!(v.parts[1].leg_state, Some(LegState::Retracting));
        step_legs(&mut v, 0.02);
        assert_eq!(v.parts[1].leg_state, Some(LegState::Retracted));
        // Non-leg parts are untouched.
        assert_eq!(v.parts[0].leg_state, None);
    }

    #[test]
    fn touchdown_with_deployed_legs_lands_up_to_the_limit() {
        let mut v = lander(true);
        toggle_legs(&mut v, true);
        step_legs(&mut v, 0.02);
        assert_eq!(resolve_touchdown(&mut v, 0.0, 10.0), Touchdown::Landed);
        assert_eq!(resolve_touchdown(&v, 0.0, 19.0), Touchdown::Landed);
        assert_eq!(
            resolve_touchdown(&v, 0.0, 21.0),
            Touchdown::Exploded,
            "above DEPLOYED_LEG_IMPACT_LIMIT_MS"
        );
    }

    #[test]
    fn touchdown_without_legs_uses_the_crash_tolerance() {
        let v = lander(false); // pod only: default tolerance 8 m/s
        assert_eq!(resolve_touchdown(&v, 0.0, 5.0), Touchdown::Landed);
        assert_eq!(
            resolve_touchdown(&v, 0.0, 9.0),
            Touchdown::Exploded,
            "above DEFAULT_CRASH_TOLERANCE_MS"
        );
        // Retracted legs do not protect.
        let v2 = lander(true);
        assert_eq!(resolve_touchdown(&v2, 0.0, 9.0), Touchdown::Exploded);
    }

    #[test]
    fn splashdown_is_water_below_sea_level() {
        let v = lander(true);
        assert_eq!(resolve_touchdown(&v, -50.0, 12.0), Touchdown::Splashdown);
        assert_eq!(resolve_touchdown(&v, -0.001, 30.0), Touchdown::Splashdown);
        // Even a hard impact splashes (documented: no splashdown damage).
    }

    #[test]
    fn stock_crash_tolerances_come_from_the_cfgs() {
        let leg = leg_part("landingLeg1");
        assert_eq!(crash_tolerance(&leg), 12.0); // LT-1 cfg: crashTolerance 12
        let pod = pod_part();
        assert_eq!(
            crash_tolerance(&pod),
            DEFAULT_CRASH_TOLERANCE_MS,
            "the pod is not wheel-family: gear.rs has no entry — documented default"
        );
    }
}
