//! NexKSP — Phase 1 #5: EVA (kerbal spacewalks).
//!
//! Stock KSP's EVA: a kerbal climbs out of a command pod, jetpacks
//! (MNSI), walks/clambers on the surface, and re-boards. Stock's
//! `KerbalEVA` is a full FSM PartModule (clamber paths, visor
//! states, …); this v1 models the kerbal as a lightweight point
//! entity with its own state vector:
//!
//! - [`EvaKerbal`] — position/velocity, thrust tilt, jetpack fuel.
//! - [`launch_eva`] — spawns the kerbal from a vessel's command pod
//!   (inherits the vessel velocity + a small radial hop).
//! - [`eva_step`] — gravity, jetpack thrust (W/S tilts the thrust
//!   direction), atmospheric drag, ground contact, fuel burn.
//! - [`can_board`] — re-board when near the vessel and slow.
//!
//! ## Documented approximations (v1)
//!
//! - The kerbal is an abstracted point entity — no crew/suit model,
//!   no walking/clambering FSM; jetpack flight stands in for
//!   locomotion. Body mass is a documented constant.
//! - Any command pod enables EVA (no crew-capacity accounting);
//!   pod detection is name-based (`PartDef` carries no category —
//!   the same approach as dock/flag detection).
//! - The jetpack is an MNSI-class stand-in (thrust/Isp/fuel are
//!   documented constants, not stock-cfg values).
//! - The kerbal is not persisted across saves (like the rendezvous
//!   target).

use crate::vessel::Vessel;

/// Kerbal body mass, kg (documented constant).
pub const KERBAL_MASS_KG: f64 = 70.0;
/// Jetpack thrust, N. Stock's EVA jetpack stats are code-driven (the
/// `evaJetpack` part carries only propellant — no ModuleEngine), so
/// this is a documented constant tuned so the jetpack climbs a 70 kg
/// kerbal (thrust > weight ≈ 687 N), matching the stock feel.
pub const EVA_THRUST_N: f64 = 1200.0;
/// Jetpack specific impulse, s (documented approximation).
pub const EVA_ISP_S: f64 = 250.0;
/// Jetpack fuel capacity, kg (monopropellant).
pub const EVA_FUEL_KG: f64 = 6.0;
/// Standard gravity, m/s².
const G0: f64 = 9.80665;
/// Boarding range from the vessel reference point, m.
pub const BOARD_RANGE_M: f64 = 5.0;
/// Boarding maximum relative speed, m/s.
pub const BOARD_MAX_REL_MS: f64 = 3.0;
/// Launch hop, m/s radially outward.
const EVA_HOP_MS: f64 = 2.0;
/// Spawn offset from the vessel reference point, m.
const EVA_SPAWN_OFFSET_M: f64 = 2.0;
/// Tilt rate, rad/s (W/S command).
const EVA_TILT_RATE: f64 = 1.5;
/// Maximum thrust tilt from local vertical, rad.
const EVA_TILT_MAX: f64 = 1.2;
/// Kerbal + suit drag cross-section, m² (Cd ≈ 1 folded in).
const EVA_CDA_M2: f64 = 0.6;

fn norm3(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// An EVA'd kerbal.
#[derive(Clone, Copy, Debug)]
pub struct EvaKerbal {
    pub pos: [f64; 3],
    pub vel: [f64; 3],
    /// Thrust direction tilt from local vertical, rad (W/S steers).
    pub tilt: f64,
    /// Jetpack fuel remaining, kg.
    pub fuel_kg: f64,
    /// Jetpack engaged (Space toggles).
    pub jetpack_on: bool,
}

impl EvaKerbal {
    /// Total mass, kg (body + remaining fuel).
    pub fn mass_kg(&self) -> f64 {
        KERBAL_MASS_KG + self.fuel_kg
    }
}

/// True if the vessel carries a command pod (the EVA source).
/// Name-based — `PartDef` carries no category.
pub fn has_pod(v: &Vessel) -> bool {
    v.parts.iter().any(|p| {
        let t = p.def.name.to_lowercase();
        t.contains("pod") || t.contains("cupola") || t.contains("command")
    })
}

/// Launch the kerbal from `vessel`: spawns just outside the hull,
/// inheriting the vessel velocity plus a small radial hop. `None`
/// when the vessel carries no command pod.
pub fn launch_eva(vessel: &Vessel, vpos: [f64; 3], vvel: [f64; 3]) -> Option<EvaKerbal> {
    if !has_pod(vessel) {
        return None;
    }
    let r = norm3(vpos);
    if r < 1e-9 {
        return None;
    }
    let up = [vpos[0] / r, vpos[1] / r, vpos[2] / r];
    Some(EvaKerbal {
        pos: [
            vpos[0] + up[0] * EVA_SPAWN_OFFSET_M,
            vpos[1] + up[1] * EVA_SPAWN_OFFSET_M,
            vpos[2] + up[2] * EVA_SPAWN_OFFSET_M,
        ],
        vel: [
            vvel[0] + up[0] * EVA_HOP_MS,
            vvel[1] + up[1] * EVA_HOP_MS,
            vvel[2] + up[2] * EVA_HOP_MS,
        ],
        tilt: 0.0,
        fuel_kg: EVA_FUEL_KG,
        jetpack_on: false,
    })
}

/// Advance the kerbal one tick: gravity, jetpack (thrust along the
/// tilted radial), atmospheric drag, ground contact, fuel burn.
///
/// `tilt_cmd` in −1..1 (W/S) steers the thrust direction; `jetpack`
/// is the engaged state (Space toggles). Fixed `dt` (the app calls
/// this at the same 50 Hz rate as [`crate::flight::step`]).
pub fn eva_step(
    k: &mut EvaKerbal,
    tilt_cmd: f64,
    jetpack: bool,
    body: &crate::bodies::Body,
    dt: f64,
) {
    k.jetpack_on = jetpack;
    // Tilt steering (W/S).
    k.tilt = (k.tilt + tilt_cmd * EVA_TILT_RATE * dt).clamp(-EVA_TILT_MAX, EVA_TILT_MAX);

    let r = norm3(k.pos);
    if r < 1e-9 {
        return;
    }
    let up = [k.pos[0] / r, k.pos[1] / r, k.pos[2] / r];
    let m = k.mass_kg();

    // Gravity: F = −m·μ/r³·r.
    let kg = body.mu / (r * r * r);
    let mut force = [-kg * m * k.pos[0], -kg * m * k.pos[1], -kg * m * k.pos[2]];

    // Jetpack: thrust along the radial tilted by `tilt` about the
    // crossrange (z) axis; burns monopropellant.
    if k.jetpack_on && k.fuel_kg > 0.0 {
        let ct = k.tilt.cos();
        let st = k.tilt.sin();
        let tdir = [up[0] * ct - up[1] * st, up[0] * st + up[1] * ct, up[2]];
        let mdot = EVA_THRUST_N / (EVA_ISP_S * G0);
        k.fuel_kg -= (mdot * dt).min(k.fuel_kg);
        force[0] += EVA_THRUST_N * tdir[0];
        force[1] += EVA_THRUST_N * tdir[1];
        force[2] += EVA_THRUST_N * tdir[2];
    }

    // Drag against the relative wind.
    let alt = r - body.radius_m;
    let rho = crate::atmosphere_density_body(alt, body);
    let v_len = norm3(k.vel);
    if rho > 0.0 && v_len > 1e-6 {
        let drag = 0.5 * rho * v_len * v_len * EVA_CDA_M2;
        force[0] -= drag * k.vel[0] / v_len;
        force[1] -= drag * k.vel[1] / v_len;
        force[2] -= drag * k.vel[2] / v_len;
    }

    // Semi-implicit Euler.
    k.vel[0] += force[0] / m * dt;
    k.vel[1] += force[1] / m * dt;
    k.vel[2] += force[2] / m * dt;
    k.pos[0] += k.vel[0] * dt;
    k.pos[1] += k.vel[1] * dt;
    k.pos[2] += k.vel[2] * dt;

    // Ground contact: rest on the surface — cancel the inward radial
    // velocity and damp the tangential slide (the kerbal stands).
    let r2 = norm3(k.pos);
    if r2 > 1e-9 && r2 < body.radius_m {
        let s = body.radius_m / r2;
        k.pos[0] *= s;
        k.pos[1] *= s;
        k.pos[2] *= s;
        let up2 = [
            k.pos[0] / body.radius_m,
            k.pos[1] / body.radius_m,
            k.pos[2] / body.radius_m,
        ];
        let vr = dot3(k.vel, up2);
        if vr < 0.0 {
            k.vel[0] -= vr * up2[0];
            k.vel[1] -= vr * up2[1];
            k.vel[2] -= vr * up2[2];
        }
        // Tangential damping: the kerbal comes to a stand.
        let damp = (1.0 - 5.0 * dt).max(0.0);
        let vr2 = dot3(k.vel, up2);
        let tx = k.vel[0] - vr2 * up2[0];
        let ty = k.vel[1] - vr2 * up2[1];
        let tz = k.vel[2] - vr2 * up2[2];
        k.vel[0] = vr2 * up2[0] + tx * damp;
        k.vel[1] = vr2 * up2[1] + ty * damp;
        k.vel[2] = vr2 * up2[2] + tz * damp;
    }
}

/// True if the kerbal can re-board `vessel` (near and slow).
pub fn can_board(k: &EvaKerbal, vpos: [f64; 3], vvel: [f64; 3]) -> bool {
    let d = norm3([k.pos[0] - vpos[0], k.pos[1] - vpos[1], k.pos[2] - vpos[2]]);
    let rv = norm3([k.vel[0] - vvel[0], k.vel[1] - vvel[1], k.vel[2] - vvel[2]]);
    d <= BOARD_RANGE_M && rv <= BOARD_MAX_REL_MS
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bodies::KERBIN;
    use crate::vessel::{PartDef, part};

    fn pod_vessel() -> Vessel {
        Vessel::new(
            "podship",
            vec![part(
                PartDef {
                    name: "Mk1 Command Pod",
                    mass_dry_kg: 450.0,
                    fuel_kg: 0.0,
                    length_m: 1.0,
                    radius_m: 0.6,
                    engine: None,
                    drag_cd: 0.8,
                    drag_area_m2: 0.66,
                    lift_area_m2: 0.0,
                },
                None,
                None,
            )],
        )
    }

    fn tank_vessel() -> Vessel {
        Vessel::new(
            "tanker",
            vec![part(
                PartDef {
                    name: "Rockomax Jumbo-64",
                    mass_dry_kg: 3250.0,
                    fuel_kg: 7200.0,
                    length_m: 6.0,
                    radius_m: 1.875,
                    engine: None,
                    drag_cd: 0.5,
                    drag_area_m2: 3.14,
                    lift_area_m2: 0.0,
                },
                None,
                None,
            )],
        )
    }

    #[test]
    fn pod_detection_is_name_based() {
        assert!(has_pod(&pod_vessel()));
        assert!(!has_pod(&tank_vessel()));
    }

    #[test]
    fn launch_eva_inherits_velocity_and_hops() {
        let v = pod_vessel();
        let vpos = [KERBIN.radius_m, 0.0, 0.0];
        let vvel = [0.0, 100.0, 0.0];
        let k = launch_eva(&v, vpos, vvel).expect("pod vessel launches");
        // Spawned 2 m radially outward, velocity = vessel + 2 m/s hop.
        assert!((k.pos[0] - (KERBIN.radius_m + 2.0)).abs() < 1e-9);
        assert!((k.vel[0] - 2.0).abs() < 1e-9);
        assert!((k.vel[1] - 100.0).abs() < 1e-9);
        assert!((k.fuel_kg - EVA_FUEL_KG).abs() < 1e-9);
        // No pod → no EVA.
        assert!(launch_eva(&tank_vessel(), vpos, vvel).is_none());
    }

    #[test]
    fn jetpack_climbs_and_burns_fuel() {
        let mk = || EvaKerbal {
            pos: [KERBIN.radius_m + 1000.0, 0.0, 0.0],
            vel: [0.0, 0.0, 0.0],
            tilt: 0.0,
            fuel_kg: EVA_FUEL_KG,
            jetpack_on: false,
        };
        let dt = 0.02;
        // Free-fall reference.
        let mut ff = mk();
        for _ in 0..50 {
            eva_step(&mut ff, 0.0, false, &KERBIN, dt);
        }
        assert!(ff.vel[0] < 0.0, "gravity pulls down, got {}", ff.vel[0]);
        // Jetpack from the same falling state: slows the descent and
        // burns fuel.
        let mut k = mk();
        let fuel0 = k.fuel_kg;
        for _ in 0..50 {
            eva_step(&mut k, 0.0, true, &KERBIN, dt);
        }
        assert!(
            k.vel[0] > ff.vel[0],
            "the jetpack slows the fall: {} vs {}",
            k.vel[0],
            ff.vel[0]
        );
        assert!(k.fuel_kg < fuel0, "the jetpack burns fuel");
        // From rest the jetpack climbs (thrust > weight).
        let mut up = mk();
        for _ in 0..100 {
            eva_step(&mut up, 0.0, true, &KERBIN, dt);
        }
        assert!(
            up.vel[0] > 0.0,
            "the jetpack climbs from rest: {}",
            up.vel[0]
        );
    }

    #[test]
    fn ground_contact_rests_the_kerbal() {
        let mut k = EvaKerbal {
            pos: [KERBIN.radius_m + 10.0, 0.0, 0.0],
            vel: [0.0, 30.0, 0.0],
            tilt: 0.0,
            fuel_kg: EVA_FUEL_KG,
            jetpack_on: false,
        };
        // Fall for 10 s: the kerbal lands and rests on the surface.
        for _ in 0..500 {
            eva_step(&mut k, 0.0, false, &KERBIN, 0.02);
        }
        let alt = norm3(k.pos) - KERBIN.radius_m;
        assert!(alt.abs() < 0.5, "rests on the surface, alt = {alt}");
        assert!(
            norm3(k.vel) < 1.0,
            "comes to a stand, |v| = {}",
            norm3(k.vel)
        );
    }

    #[test]
    fn boarding_requires_near_and_slow() {
        let vpos = [KERBIN.radius_m + 70_000.0, 0.0, 0.0];
        let vvel = [0.0, 2200.0, 0.0];
        let mut k = EvaKerbal {
            pos: [vpos[0] + 2.0, 0.0, 0.0],
            vel: vvel,
            tilt: 0.0,
            fuel_kg: 1.0,
            jetpack_on: false,
        };
        assert!(can_board(&k, vpos, vvel));
        // Far away.
        k.pos = [vpos[0] + 50.0, 0.0, 0.0];
        assert!(!can_board(&k, vpos, vvel));
        // Near but fast.
        k.pos = [vpos[0] + 2.0, 0.0, 0.0];
        k.vel = [0.0, 2210.0, 0.0];
        assert!(!can_board(&k, vpos, vvel));
    }
}
