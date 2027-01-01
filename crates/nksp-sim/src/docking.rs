//! NexKSP — Phase 1 #3: docking & rendezvous.
//!
//! Stock KSP's rendezvous is two vessels matching orbits, closing
//! gently, and joining through docking ports; the merged vessel keeps
//! flying as one ship. This module is the sim core of that loop:
//!
//! - [`relative_motion`] — chaser/target distance, closing speed and
//!   the full relative velocity vector.
//! - [`try_dock`] — gentle-contact check (range + closing speed) and
//!   the merge: parts concatenate, stage numbers of the target are
//!   remapped past the chaser's, and the merged velocity is the
//!   mass-weighted (momentum-conserving) blend.
//! - [`rendezvous_target`] — the passive target craft the app places
//!   in a circular equatorial orbit (pod + Clamp-O-Tron, no engine:
//!   pure orbit mechanics).
//!
//! ## Documented approximations (v1)
//!
//! - **Contact model**: the planar model carries no 3D port
//!   orientation, so docking is judged on the vessels' reference
//!   points (position vectors) — proximity + gentle closing speed
//!   stand in for port-to-port alignment. There is no physical
//!   collision: vessels that miss simply pass through each other.
//! - **Merge state**: the merged vessel keeps the chaser's
//!   name/pid/staging and reference position; only the velocity is
//!   blended (momentum conservation along the docking axis).
//! - **Target persistence**: the app does not persist the target
//!   across saves (the save format carries one vessel); re-place it
//!   from the tracking station.
//! - **Stages**: the target's stage numbers are remapped past the
//!   chaser's maximum so both stacks keep distinct presses.

use crate::bodies::KERBIN;
use crate::flight::VesselState;
use crate::vessel::Vessel;

/// Docking range, m — reference-point proximity that counts as
/// contact. Stock's soft-dock capture is ~0.5 m at the port; the
/// planar model has no port offset, so a more forgiving radius stands
/// in (documented approximation).
pub const DOCK_RANGE_M: f64 = 3.0;

/// Maximum closing speed, m/s — faster contact bounces off (no dock).
/// Stock soft docks tolerate roughly 0.5–2 m/s depending on the port.
pub const DOCK_MAX_CLOSING_MS: f64 = 2.0;

/// Default target placement: circular orbit altitude, m.
pub const TARGET_ALTITUDE_M: f64 = 120_000.0;

/// Default target placement: downrange distance from the pad, m.
pub const TARGET_DOWNRANGE_M: f64 = 25_000.0;

/// A part is a docking port by name (stock titles contain
/// "Docking Port"/"Clamp-O-Tron"; internal names contain "dock").
/// `PartDef` carries no category, so name matching is the only
/// signal — the same documented approach as flag/wheel detection.
pub fn is_docking_part(name: &str) -> bool {
    let n = name.to_lowercase();
    n.contains("dock") || n.contains("clamp-o-tron")
}

/// Index of the first docking port aboard, if any.
pub fn docking_port_index(v: &Vessel) -> Option<usize> {
    v.parts.iter().position(|p| is_docking_part(&p.def.name))
}

/// The chaser's motion relative to the target.
#[derive(Clone, Copy, Debug)]
pub struct RelativeMotion {
    /// Reference-point distance, m.
    pub distance_m: f64,
    /// Closing speed, m/s — positive = approaching, negative =
    /// separating.
    pub closing_speed_ms: f64,
    /// Full relative velocity (target − chaser), m/s.
    pub relative_velocity: [f64; 3],
}

fn norm3(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

/// Relative motion of `chaser` with respect to `target`.
pub fn relative_motion(chaser: &VesselState, target: &VesselState) -> RelativeMotion {
    let d = [
        target.pos[0] - chaser.pos[0],
        target.pos[1] - chaser.pos[1],
        target.pos[2] - chaser.pos[2],
    ];
    let rv = [
        target.vel[0] - chaser.vel[0],
        target.vel[1] - chaser.vel[1],
        target.vel[2] - chaser.vel[2],
    ];
    let distance = norm3(d);
    // d/dt|d| = (d·rv)/|d|; closing speed is its negation.
    let closing_speed_ms = if distance > 1e-9 {
        -(d[0] * rv[0] + d[1] * rv[1] + d[2] * rv[2]) / distance
    } else {
        0.0
    };
    RelativeMotion {
        distance_m: distance,
        closing_speed_ms,
        relative_velocity: rv,
    }
}

/// The outcome of a docking attempt.
#[derive(Clone, Debug)]
pub enum DockOutcome {
    /// Contact made: the merged vessel + its state vector.
    Docked { merged: Vessel, state: VesselState },
    /// One of the vessels carries no docking port.
    NoPort,
    /// Outside [`DOCK_RANGE_M`].
    TooFar { distance_m: f64 },
    /// In range but closing faster than [`DOCK_MAX_CLOSING_MS`].
    TooFast { closing_speed_ms: f64 },
}

/// Merge `target`'s parts onto `chaser` (momentum-conserving).
///
/// The merged vessel keeps the chaser's name/pid/staging/reference
/// position; the target's stage numbers are remapped past the
/// chaser's maximum so both stacks keep distinct presses; the merged
/// velocity is the mass-weighted blend of the two.
pub fn merge(
    chaser: &Vessel,
    chaser_state: &VesselState,
    target: &Vessel,
    target_state: &VesselState,
) -> (Vessel, VesselState) {
    let m_c = chaser.mass_kg();
    let m_t = target.mass_kg();
    let total = m_c + m_t;
    let chaser_max = chaser
        .parts
        .iter()
        .flat_map(|p| [p.drop_stage, p.burn_stage])
        .flatten()
        .max()
        .unwrap_or(0);
    let mut parts = chaser.parts.clone();
    for p in &target.parts {
        let mut q = p.clone();
        q.drop_stage = q.drop_stage.map(|s| s + chaser_max);
        q.burn_stage = q.burn_stage.map(|s| s + chaser_max);
        parts.push(q);
    }
    let merged = Vessel {
        name: chaser.name.clone(),
        pid: chaser.pid.clone(),
        parts,
        next_stage: chaser.next_stage,
        throttle: chaser.throttle,
        atm_ratio: chaser.atm_ratio,
        landed: chaser.landed,
        splashed: chaser.splashed,
        destroyed: chaser.destroyed,
    };
    let vel = if total > 0.0 {
        [
            (m_c * chaser_state.vel[0] + m_t * target_state.vel[0]) / total,
            (m_c * chaser_state.vel[1] + m_t * target_state.vel[1]) / total,
            (m_c * chaser_state.vel[2] + m_t * target_state.vel[2]) / total,
        ]
    } else {
        chaser_state.vel
    };
    let state = VesselState {
        pos: chaser_state.pos,
        vel,
        pitch: chaser_state.pitch,
        pitch_rate: chaser_state.pitch_rate,
    };
    (merged, state)
}

/// Attempt to dock `chaser` onto `target`: both need a docking port,
/// the reference points must be within [`DOCK_RANGE_M`], and the
/// closing speed must not exceed [`DOCK_MAX_CLOSING_MS`].
pub fn try_dock(
    chaser: &Vessel,
    chaser_state: &VesselState,
    target: &Vessel,
    target_state: &VesselState,
) -> DockOutcome {
    if docking_port_index(chaser).is_none() || docking_port_index(target).is_none() {
        return DockOutcome::NoPort;
    }
    let rm = relative_motion(chaser_state, target_state);
    if rm.distance_m > DOCK_RANGE_M {
        return DockOutcome::TooFar {
            distance_m: rm.distance_m,
        };
    }
    if rm.closing_speed_ms > DOCK_MAX_CLOSING_MS {
        return DockOutcome::TooFast {
            closing_speed_ms: rm.closing_speed_ms,
        };
    }
    let (merged, state) = merge(chaser, chaser_state, target, target_state);
    DockOutcome::Docked { merged, state }
}

/// The passive rendezvous target: an "Nex-Target" craft (Mk1 pod +
/// Clamp-O-Tron, no engine) in a circular equatorial orbit at
/// `altitude_m`, phased `downrange_m` along the surface from the pad
/// (the pad sits at angle 0; downrange is +Y, the same direction the
/// launch attitude pitches toward).
pub fn rendezvous_target(altitude_m: f64, downrange_m: f64) -> (Vessel, VesselState) {
    let vessel = crate::vab::build_vessel(
        "Nex-Target",
        &[
            crate::vab::VabPartSpec {
                name: "dockingPort2",
                stage: crate::vab::PASSIVE,
            },
            crate::vab::VabPartSpec {
                name: "mk1pod_v2",
                stage: crate::vab::PASSIVE,
            },
        ],
    )
    .expect("catalog parts resolve");
    let rad = KERBIN.radius_m + altitude_m;
    let a = downrange_m / KERBIN.radius_m;
    let vc = (KERBIN.mu / rad).sqrt();
    let state = VesselState {
        pos: [rad * a.cos(), rad * a.sin(), 0.0],
        vel: [-vc * a.sin(), vc * a.cos(), 0.0],
        pitch: 0.0,
        pitch_rate: 0.0,
    };
    (vessel, state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vessel::{Part, PartDef};

    fn part(name: &'static str, mass: f64) -> Part {
        crate::vessel::part(
            PartDef {
                name,
                mass_dry_kg: mass,
                fuel_kg: 0.0,
                length_m: 0.5,
                radius_m: 0.5,
                engine: None,
                drag_cd: 1.0,
                drag_area_m2: 0.5,
                lift_area_m2: 0.0,
            },
            None,
            None,
        )
    }

    /// Pod + docking port, 150 kg, port on top.
    fn docked_vessel(name: &str) -> Vessel {
        Vessel::new(
            name,
            vec![part("Mk1 Command Pod", 100.0), part("dockingPort2", 50.0)],
        )
    }

    #[test]
    fn docking_part_detection() {
        assert!(is_docking_part("dockingPort2"));
        assert!(is_docking_part("Clamp-O-Tron Docking Port"));
        assert!(is_docking_part("mk2DockingPort"));
        assert!(!is_docking_part("Mk1 Command Pod"));
        assert!(!is_docking_part("Rockomax Jumbo-64"));
        let v = docked_vessel("T");
        assert_eq!(docking_port_index(&v), Some(1));
        let plain = Vessel::new("P", vec![part("Mk1 Command Pod", 100.0)]);
        assert_eq!(docking_port_index(&plain), None);
    }

    #[test]
    fn relative_motion_geometry() {
        let chaser = VesselState {
            pos: [6.0e5, 0.0, 0.0],
            vel: [3.0, 2200.0, 0.0],
            pitch: 0.0,
            pitch_rate: 0.0,
        };
        let target = VesselState {
            pos: [6.0e5 + 100.0, 0.0, 0.0],
            vel: [1.0, 2200.0, 0.0],
            pitch: 0.0,
            pitch_rate: 0.0,
        };
        let rm = relative_motion(&chaser, &target);
        assert!((rm.distance_m - 100.0).abs() < 1e-9);
        // d·rv = 100·(1−3) = −200 → closing = +2 m/s (approaching).
        assert!((rm.closing_speed_ms - 2.0).abs() < 1e-9);
        // Separating: the chaser falls behind the target along the
        // line (chaser radial velocity below the target's).
        let chaser2 = VesselState {
            vel: [-1.0, 2200.0, 0.0],
            ..chaser
        };
        let rm2 = relative_motion(&chaser2, &target);
        assert!(rm2.closing_speed_ms < 0.0);
    }

    #[test]
    fn try_dock_merges_on_gentle_contact() {
        let chaser = docked_vessel("Chaser");
        let target = docked_vessel("Target");
        let cs = VesselState {
            pos: [6.7e5, 0.0, 0.0],
            vel: [0.5, 2200.0, 0.0],
            pitch: 0.0,
            pitch_rate: 0.0,
        };
        let ts = VesselState {
            pos: [6.7e5 + 2.0, 0.0, 0.0],
            vel: [0.0, 2200.0, 0.0],
            pitch: 0.0,
            pitch_rate: 0.0,
        };
        match try_dock(&chaser, &cs, &target, &ts) {
            DockOutcome::Docked { merged, state } => {
                assert_eq!(merged.parts.len(), 4);
                assert!((merged.mass_kg() - 300.0).abs() < 1e-9);
                assert_eq!(merged.pid, chaser.pid);
                assert_eq!(merged.name, "Chaser");
                // Momentum blend: (150·0.5 + 150·0)/300 = 0.25.
                assert!((state.vel[0] - 0.25).abs() < 1e-9);
                assert!((state.vel[1] - 2200.0).abs() < 1e-9);
            }
            other => panic!("expected Docked, got {other:?}"),
        }
    }

    #[test]
    fn try_dock_rejections() {
        let chaser = docked_vessel("Chaser");
        let target = docked_vessel("Target");
        let cs = VesselState {
            pos: [6.7e5, 0.0, 0.0],
            vel: [0.5, 2200.0, 0.0],
            pitch: 0.0,
            pitch_rate: 0.0,
        };
        // Too far (closing is gentle, but range fails first).
        let ts = VesselState {
            pos: [6.7e5 + 50.0, 0.0, 0.0],
            vel: [0.0, 2200.0, 0.0],
            pitch: 0.0,
            pitch_rate: 0.0,
        };
        assert!(matches!(
            try_dock(&chaser, &cs, &target, &ts),
            DockOutcome::TooFar { .. }
        ));
        // Too fast: closing = −(2·(−5.5))/2 = 5.5 > 2.
        let ts2 = VesselState {
            pos: [6.7e5 + 2.0, 0.0, 0.0],
            vel: [-5.0, 2200.0, 0.0],
            pitch: 0.0,
            pitch_rate: 0.0,
        };
        assert!(matches!(
            try_dock(&chaser, &cs, &target, &ts2),
            DockOutcome::TooFast { .. }
        ));
        // No port aboard the target.
        let plain = Vessel::new("Plain", vec![part("Mk1 Command Pod", 100.0)]);
        assert!(matches!(
            try_dock(&chaser, &cs, &plain, &ts),
            DockOutcome::NoPort
        ));
    }

    #[test]
    fn merge_remaps_target_stages() {
        let mut chaser = docked_vessel("Chaser");
        chaser.parts[0].burn_stage = Some(1);
        chaser.parts[1].drop_stage = Some(1);
        let mut target = docked_vessel("Target");
        target.parts[0].burn_stage = Some(1);
        target.parts[1].drop_stage = Some(2);
        let cs = VesselState::default();
        let ts = VesselState::default();
        let (merged, _) = merge(&chaser, &cs, &target, &ts);
        // chaser_max = 1 → the target's stages shift by +1; the
        // chaser's own assignments are untouched.
        assert_eq!(merged.parts[0].burn_stage, Some(1));
        assert_eq!(merged.parts[1].drop_stage, Some(1));
        assert_eq!(merged.parts[2].burn_stage, Some(2));
        assert_eq!(merged.parts[3].drop_stage, Some(3));
    }

    #[test]
    fn rendezvous_target_is_a_stable_circular_orbit() {
        let (v, s) = rendezvous_target(120_000.0, 25_000.0);
        assert_eq!(v.name, "Nex-Target");
        assert!(
            docking_port_index(&v).is_some(),
            "the target carries a port"
        );
        let el = crate::orbit::elements_from_state(s.pos, s.vel, KERBIN.mu);
        assert!(el.e < 0.01, "circular orbit, e = {}", el.e);
        let peri = crate::orbit::periapsis_alt_m(&el, &KERBIN);
        assert!((peri - 120_000.0).abs() < 1.0, "periapsis {peri} m");
        // Phasing: the target sits 25 km downrange of the pad along
        // the surface (angle = downrange/R).
        let a = s.pos[1].atan2(s.pos[0]);
        assert!((a * KERBIN.radius_m - 25_000.0).abs() < 1.0);
    }
}
