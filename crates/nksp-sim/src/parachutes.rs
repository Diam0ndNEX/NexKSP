//! M4 parachutes: arming + deployment state machine + drag contribution,
//! driven by the real stock `ModuleParachute` cfg values (machine-generated
//! `thermal::CHUTES` — stowed/semi/full drag, deployment pressures, speeds,
//! `chuteMaxTemp`).
//!
//! ## Arming (the piece that makes launch flights behave)
//!
//! Stock KSP does not auto-deploy a chute that is merely *attached*: a
//! chute **arms** only when its stage is active AND the vessel is at or
//! below `deployAltitude`, and an **armed** chute then deploys on pressure
//! (community-verified semantics — KSP forum: "a parachute on an active
//! stage will arm if the current altitude is below the altitude parameter;
//! an armed parachute will deploy if the current pressure is greater than
//! the pressure parameter"; MechJeb drives `ModuleParachute.Deploy()`
//! explicitly for the same reason). In this codebase:
//!
//! - `chute_state == None` — unarmed (or not a chute). The part keeps its
//!   own drag in `Vessel::cda()`.
//! - Arming happens in `step_parachutes` when the part's stage is active
//!   (`Part.ignited`, set by `Vessel::fire_stage` — the same flag the save
//!   format carries, so armed chutes survive save/load) AND
//!   `altitude_m <= deploy_altitude_m`.
//! - `deploy_all` (the future spacebar action) arms + semi-deploys
//!   manually, bypassing the stage/altitude gates (player agency).
//!
//! Without this, a Mk16 riding a slow-climbing launcher semi-deploys in
//! the first seconds (alt < 1000 m, v < 500 m/s), fully deploys below
//! 120 m/s, and its 500 m² of drag anchors the rocket at ~2 km apex —
//! the exact regression the arming model fixes (templates stage their
//! chutes last, like stock `preferredStage PARACHUTESTAGE`).
//!
//! ## Documented approximations
//!
//! The decompiled `ModuleParachute.cs` lives on the PC-only dump; these
//! semantics reproduce stock behaviour with the real cfg numbers and are
//! marked for verification:
//!
//! - States: `Stowed → SemiDeployed → FullyDeployed`, plus `Cut`
//!   (overspeed auto-cut or thermal burn-through). `Cut` is terminal —
//!   re-deployment is not modelled.
//! - Speed fields (`deployment_speed`, `semi_deployment_speed`,
//!   `auto_cut_speed`) are interpreted as km/s → ×1000 m/s. (Cfg values
//!   0.12/0.5/0.5 → 120/500/500 m/s — produces KSP-like deployment
//!   envelopes; flagged in `thermal.rs` until the decompile is checked.)
//! - Drag values are used directly as Cd·A in m² (Mk16 full = 500 m² gives
//!   a ~11 m/s terminal speed for a 4 t capsule at sea level — KSP-safe).
//!   While deployed, the chute REPLACES the part's own drag contribution
//!   (KSP's `ModuleDragModifier` cubes override the part drag cube);
//!   stowed/cut/unarmed parts keep their own drag. Stock also ramps drag
//!   over the deployment animation; the instant switch is an
//!   approximation.
//! - Thermal cut: when the part temperature exceeds `chute_max_temp_k`
//!   (650 K Mk16 / 1100 K Mk12-R / 1600 K Mk25) the canopy burns through →
//!   `Cut`. Part temperatures come from `heating.rs`, so re-entry heating
//!   can destroy parachutes exactly like stock.

use crate::thermal::{self, ChuteSpec};
use crate::vessel::Vessel;

/// Deployment state of a stock parachute (KSP `deploymentStates`,
/// simplified: no ACTIVE/animation sub-states). `None` in
/// `Part.chute_state` means unarmed (or not a chute).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ChuteState {
    /// Armed, packaged.
    #[default]
    Stowed,
    /// Half out: `semiDeployedDrag`.
    SemiDeployed,
    /// Fully out: `fullyDeployedDrag`.
    FullyDeployed,
    /// Cut/retracted (overspeed auto-cut or thermal burn-through).
    Cut,
}

/// Speed-gate unit: cfg speeds are interpreted as km/s (see module docs).
const SPEED_UNIT: f64 = 1000.0;

/// Drag area (m²) a chute contributes in `state`. Stowed/Cut/unarmed
/// callers keep the part's own drag (see `Vessel::cda`).
pub fn chute_cda(spec: &ChuteSpec, state: ChuteState) -> f64 {
    match state {
        ChuteState::Stowed => spec.stowed_drag,
        ChuteState::SemiDeployed => spec.semi_drag,
        ChuteState::FullyDeployed => spec.full_drag,
        ChuteState::Cut => spec.stowed_drag,
    }
}

/// Advance every stock parachute on `v` one tick. Returns the number of
/// state changes (arming counts).
///
/// `pressure_atm`: local static pressure, atm. `altitude_m`: altitude above
/// the surface, m. `speed`: airspeed, m/s. Part temperatures (thermal cut)
/// are read from the parts themselves (`heating.rs` keeps them current).
pub fn step_parachutes(v: &mut Vessel, pressure_atm: f64, altitude_m: f64, speed: f64) -> usize {
    let mut changes = 0;
    for p in v.parts.iter_mut() {
        let Some(spec) = thermal::chute_by_name(&p.def.name) else {
            continue;
        };
        // Arm when the stage is active (ignited) below the deploy altitude.
        if p.chute_state.is_none() {
            if p.ignited && altitude_m <= spec.deploy_altitude_m {
                p.chute_state = Some(ChuteState::Stowed);
                changes += 1;
            } else {
                continue; // unarmed: keeps the part's own drag
            }
        }
        let cur = p.chute_state.unwrap_or(ChuteState::Stowed);
        let next = next_state(spec, cur, pressure_atm, altitude_m, speed, p.temperature_k);
        if next != cur {
            p.chute_state = Some(next);
            changes += 1;
        }
    }
    changes
}

fn next_state(
    spec: &ChuteSpec,
    cur: ChuteState,
    pressure_atm: f64,
    altitude_m: f64,
    speed: f64,
    temp_k: f64,
) -> ChuteState {
    // Thermal cut outranks everything: the canopy burns through.
    if spec.chute_max_temp_k > 0.0 && temp_k > spec.chute_max_temp_k {
        return ChuteState::Cut;
    }
    match cur {
        ChuteState::Cut => ChuteState::Cut, // terminal (documented)
        ChuteState::Stowed => {
            if pressure_atm >= spec.min_pressure_atm
                && altitude_m <= spec.deploy_altitude_m
                && speed <= spec.semi_deployment_speed * SPEED_UNIT
            {
                ChuteState::SemiDeployed
            } else {
                ChuteState::Stowed
            }
        }
        ChuteState::SemiDeployed => {
            if speed > spec.auto_cut_speed * SPEED_UNIT {
                ChuteState::Cut
            } else if speed <= spec.deployment_speed * SPEED_UNIT {
                ChuteState::FullyDeployed
            } else {
                ChuteState::SemiDeployed
            }
        }
        ChuteState::FullyDeployed => {
            if speed > spec.auto_cut_speed * SPEED_UNIT {
                ChuteState::Cut
            } else {
                ChuteState::FullyDeployed
            }
        }
    }
}

/// Force-arm + semi-deploy every chute (the spacebar action). Manual
/// deployment bypasses the stage/altitude gates (player agency); the speed
/// gates still apply on subsequent ticks. Returns the number changed.
pub fn deploy_all(v: &mut Vessel) -> usize {
    let mut n = 0;
    for p in v.parts.iter_mut() {
        if thermal::chute_by_name(&p.def.name).is_none() {
            continue;
        }
        match p.chute_state {
            None => {
                p.chute_state = Some(ChuteState::Stowed);
                n += 1;
            }
            Some(ChuteState::Stowed) => {
                p.chute_state = Some(ChuteState::SemiDeployed);
                n += 1;
            }
            _ => {}
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vessel::{PartDef, part};

    fn chute_part() -> crate::vessel::Part {
        part(
            PartDef {
                name: "Mk16 Parachute",
                mass_dry_kg: 100.0,
                fuel_kg: 0.0,
                length_m: 0.5,
                radius_m: 0.4,
                engine: None,
                drag_cd: 0.8,
                drag_area_m2: 1.13,
                lift_area_m2: 0.0,
            },
            None,
            None,
        )
    }

    fn pod_part() -> crate::vessel::Part {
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

    /// Simulate the chute's stage being activated (fire_stage sets
    /// `ignited` on burn_stage parts; the chute carries no engine).
    fn arm_stage(p: &mut crate::vessel::Part) {
        p.ignited = true;
    }

    #[test]
    fn chutes_start_unarmed_and_arm_on_stage_activation() {
        let mut v = Vessel::new("t", vec![chute_part(), pod_part()]);
        // Fresh parts: no chute is armed, the pod is not even a chute.
        assert_eq!(v.parts[0].chute_state, None);
        assert_eq!(v.parts[1].chute_state, None);
        // Stage activation below the deploy altitude arms the chute. The
        // arming tick also runs the state machine, so keep the speed above
        // the semi gate (600 > 500 m/s) to observe the armed-but-Stowed
        // state.
        arm_stage(&mut v.parts[0]);
        step_parachutes(&mut v, 1.0, 800.0, 600.0);
        assert_eq!(v.parts[0].chute_state, Some(ChuteState::Stowed));
        // An unactivated stage never arms, however low the vessel is.
        let mut v2 = Vessel::new("t", vec![chute_part()]);
        step_parachutes(&mut v2, 1.0, 100.0, 10.0);
        assert_eq!(v2.parts[0].chute_state, None);
        // Arming also requires being at/below the deploy altitude.
        let mut v3 = Vessel::new("t", vec![chute_part()]);
        arm_stage(&mut v3.parts[0]);
        step_parachutes(&mut v3, 1.0, 5000.0, 10.0);
        assert_eq!(v3.parts[0].chute_state, None);
    }

    #[test]
    fn deployment_gates_and_transitions() {
        let mut v = Vessel::new("t", vec![chute_part()]);
        arm_stage(&mut v.parts[0]);
        // Arm below the deploy altitude (speed above the semi gate keeps
        // the arming tick at Stowed).
        step_parachutes(&mut v, 1.0, 800.0, 600.0);
        assert_eq!(v.parts[0].chute_state, Some(ChuteState::Stowed));
        // Pressure gate: too thin → stays stowed.
        step_parachutes(&mut v, 0.01, 800.0, 300.0);
        assert_eq!(v.parts[0].chute_state, Some(ChuteState::Stowed));
        // Adequate pressure + sub-500 m/s below 1 km: semi-deploys.
        step_parachutes(&mut v, 1.0, 800.0, 300.0);
        assert_eq!(v.parts[0].chute_state, Some(ChuteState::SemiDeployed));
        // Slow below 120 m/s: fully deploys.
        step_parachutes(&mut v, 1.0, 800.0, 100.0);
        assert_eq!(v.parts[0].chute_state, Some(ChuteState::FullyDeployed));
        // The real cfg drag value is what the vessel now accounts for.
        let spec = thermal::chute_by_name("Mk16 Parachute").unwrap();
        assert_eq!(chute_cda(spec, ChuteState::FullyDeployed), 500.0);
    }

    #[test]
    fn manual_deploy_bypasses_gates() {
        let mut v = Vessel::new("t", vec![chute_part()]);
        // Vacuum-ish, high, fast: every automatic gate fails.
        // First call arms, second semi-deploys.
        assert_eq!(deploy_all(&mut v), 1);
        assert_eq!(v.parts[0].chute_state, Some(ChuteState::Stowed));
        assert_eq!(deploy_all(&mut v), 1);
        assert_eq!(v.parts[0].chute_state, Some(ChuteState::SemiDeployed));
    }

    #[test]
    fn overspeed_cuts_the_chute() {
        let mut v = Vessel::new("t", vec![chute_part()]);
        arm_stage(&mut v.parts[0]);
        step_parachutes(&mut v, 1.0, 800.0, 300.0); // semi
        step_parachutes(&mut v, 1.0, 800.0, 600.0); // > 500 m/s auto-cut
        assert_eq!(v.parts[0].chute_state, Some(ChuteState::Cut));
        // Cut is terminal.
        step_parachutes(&mut v, 1.0, 800.0, 50.0);
        assert_eq!(v.parts[0].chute_state, Some(ChuteState::Cut));
    }

    #[test]
    fn thermal_cut_burns_the_canopy() {
        let mut v = Vessel::new("t", vec![chute_part()]);
        arm_stage(&mut v.parts[0]);
        v.parts[0].temperature_k = 700.0; // > chuteMaxTemp 650 K
        step_parachutes(&mut v, 1.0, 800.0, 100.0);
        assert_eq!(v.parts[0].chute_state, Some(ChuteState::Cut));
    }

    #[test]
    fn fully_deployed_terminal_speed_is_ksp_safe() {
        // Mk16 (CdA 500 m²) under a 4 t capsule: v_term = sqrt(2mg/(ρ·CdA))
        // ≈ 11.4 m/s at sea level. Integrate the descent; splashdown must be
        // gentle (KSP-safe landing speeds are single-digit to ~15 m/s).
        let mut v = Vessel::new("t", vec![chute_part(), pod_part()]);
        arm_stage(&mut v.parts[0]);
        step_parachutes(&mut v, 1.0, 800.0, 300.0); // stowed → semi
        step_parachutes(&mut v, 1.0, 800.0, 100.0); // semi → full
        assert_eq!(v.parts[0].chute_state, Some(ChuteState::FullyDeployed));

        let rho = 1.225;
        let cda_total = v.cda();
        let m = v.mass_kg();
        let mut vel = 100.0; // downward, m/s
        let mut alt = 800.0;
        let dt = 0.02;
        for _ in 0..20_000 {
            let f_drag = 0.5 * rho * vel * vel * cda_total; // opposes descent
            let a = 9.81 - f_drag / m;
            vel += a * dt;
            if vel < 0.0 {
                vel = 0.0;
            }
            alt -= vel * dt;
            if alt <= 0.0 {
                break;
            }
        }
        assert!(vel < 15.0, "landing speed {vel:.1} m/s");
        assert!(alt <= 0.0, "never touched down");
    }
}
