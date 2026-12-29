//! M2 — maneuver planning: Hohmann transfers, phase angles, impulsive burns.
//!
//! Everything here is pure math on `orbit` types — no vessel, no frames
//! beyond the body-centered inertial convention of `orbit.rs`.
//!
//! Conventions:
//! - Hohmann plans assume coplanar circular orbits, r2 > r1, prograde.
//! - "Phase angle" φ = θ_target − θ_departure_point (the target leads the
//!   departure point by φ). A Hohmann arrival happens half a transfer later,
//!   at θ_dep + π, so the target must satisfy
//!   φ_req = π − n_target·t_transfer (mod 2π) at the departure instant.
//! - Node components follow the KSP navball frame: prograde (velocity
//!   direction), normal (angular-momentum direction), radial-in (toward the
//!   body center).

use crate::orbit::{self, Elements, StateVec};

const TWO_PI: f64 = 2.0 * std::f64::consts::PI;

/// Hohmann transfer between coplanar circular orbits (r2 > r1).
#[derive(Clone, Copy, Debug)]
pub struct HohmannPlan {
    /// Prograde Δv at departure (periapsis of the transfer ellipse), m/s.
    pub dv1_mps: f64,
    /// Prograde Δv at arrival (circularize at r2), m/s. Kerbin-centered
    /// approximation; the real moon-insertion burn depends on the SOI-entry
    /// conditions (relative-to-moon insertion is a later chunk).
    pub dv2_mps: f64,
    /// Transfer time — half the transfer ellipse's period, s.
    pub transfer_time_s: f64,
}

/// Plan a Hohmann transfer from circular orbit r1 to circular orbit r2.
pub fn hohmann_plan(r1_m: f64, r2_m: f64, mu: f64) -> HohmannPlan {
    assert!(
        r1_m > 0.0 && r2_m > r1_m,
        "need 0 < r1 < r2, got {r1_m}, {r2_m}"
    );
    let a_t = 0.5 * (r1_m + r2_m);
    let v1 = (mu / r1_m).sqrt();
    let v_peri = (mu * (2.0 / r1_m - 1.0 / a_t)).max(0.0).sqrt();
    let v2 = (mu / r2_m).sqrt();
    let v_apo = (mu * (2.0 / r2_m - 1.0 / a_t)).max(0.0).sqrt();
    HohmannPlan {
        dv1_mps: v_peri - v1,
        dv2_mps: v2 - v_apo,
        transfer_time_s: std::f64::consts::PI * (a_t.powi(3) / mu).sqrt(),
    }
}

/// Mean-anomaly angle of an orbit at time `t_s`, wrapped to [0, 2π).
///
/// For e = 0 this is the exact orbital angle; for e > 0 it is the mean
/// anomaly (a planning approximation — fine for parking orbits and moons).
/// Use [`true_angle`] when the exact "where is it" angle matters (the two
/// differ by argp for eccentric orbits).
pub fn mean_angle(el: &Elements, mu: f64, t_s: f64) -> f64 {
    let n = orbit::mean_motion(el.a_m, mu);
    (el.m0_rad + n * (t_s - el.epoch_s)).rem_euclid(TWO_PI)
}

/// Orbital angle of an equatorial orbit at time `t_s`, wrapped to [0, 2π):
/// the angle from +X to the vessel, measured in the orbital plane. Unlike
/// `mean_angle` this includes the argument of periapsis, so it is the
/// physically meaningful position angle for any eccentricity. (Moons and
/// the M2 demo orbits are equatorial, lan = 0.)
pub fn true_angle(el: &Elements, mu: f64, t_s: f64) -> f64 {
    let n = orbit::mean_motion(el.a_m, mu);
    (el.argp_rad + el.m0_rad + n * (t_s - el.epoch_s)).rem_euclid(TWO_PI)
}

/// Required target phase angle at departure: φ = π − n·t_transfer (mod 2π).
pub fn required_phase_angle(n_target_rad_s: f64, transfer_time_s: f64) -> f64 {
    (std::f64::consts::PI - n_target_rad_s * transfer_time_s).rem_euclid(TWO_PI)
}

/// Time of the next departure window.
///
/// `phase_now` is the current φ (target angle minus departure-point angle),
/// `phase_req` the required value. The relative phase drifts at
/// `n_target − n_vessel`; returns the first t ≥ t_now where φ ≡ φ_req (mod 2π).
pub fn next_departure_time(
    t_now: f64,
    phase_now: f64,
    phase_req: f64,
    n_target_rad_s: f64,
    n_vessel_rad_s: f64,
) -> f64 {
    let dn = n_target_rad_s - n_vessel_rad_s;
    if dn.abs() < 1e-15 {
        return t_now; // phases never drift apart — depart now (or never)
    }
    let delta = (phase_req - phase_now).rem_euclid(TWO_PI);
    let dt = delta / dn;
    if dt >= 0.0 {
        t_now + dt
    } else {
        t_now + dt + TWO_PI / dn.abs()
    }
}

/// KSP navball-style velocity frame at a state vector.
///
/// Returns (prograde, normal, radial_in): prograde along the velocity,
/// normal along the orbit angular momentum, radial_in toward the body
/// center. The three form a right-handed orthonormal triad.
pub fn velocity_frame(pos: [f64; 3], vel: [f64; 3]) -> ([f64; 3], [f64; 3], [f64; 3]) {
    let dot = |a: &[f64; 3], b: &[f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let cross = |a: &[f64; 3], b: &[f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let norm = |v: &[f64; 3]| dot(v, v).sqrt();
    let v_n = norm(&vel);
    let prograde = [vel[0] / v_n, vel[1] / v_n, vel[2] / v_n];
    let h = cross(&pos, &vel);
    let h_n = norm(&h);
    let normal = [h[0] / h_n, h[1] / h_n, h[2] / h_n];
    // normal ⊥ prograde, both unit => cross is unit; points from the
    // position toward the body center (verified by the orthogonality test).
    let radial_in = cross(&normal, &prograde);
    (prograde, normal, radial_in)
}

/// A maneuver node: impulsive Δv at game time `ut_s`, expressed in the
/// navball frame at the burn instant.
#[derive(Clone, Copy, Debug, Default)]
pub struct ManeuverNode {
    /// Execution time (game seconds).
    pub ut_s: f64,
    /// Prograde component, m/s.
    pub prograde: f64,
    /// Normal component (+along angular momentum), m/s.
    pub normal: f64,
    /// Radial-in component (+toward the body center), m/s.
    pub radial_in: f64,
}

/// Δv vector of a node, in the inertial frame of the burn state.
pub fn node_dv_vector(state: &StateVec, node: &ManeuverNode) -> [f64; 3] {
    let (p, n, r) = velocity_frame(state.pos, state.vel);
    [
        node.prograde * p[0] + node.normal * n[0] + node.radial_in * r[0],
        node.prograde * p[1] + node.normal * n[1] + node.radial_in * r[1],
        node.prograde * p[2] + node.normal * n[2] + node.radial_in * r[2],
    ]
}

/// Apply an impulsive Δv to an orbit: propagate to `t_burn`, add the burn,
/// re-determine elements (epoch set to `t_burn`).
///
/// Panics (via `orbit::propagate`) if the pre-burn orbit is unbound; the
/// post-burn orbit may be unbound (e ≥ 1) — callers must not re-propagate
/// it on rails until hyperbolic rails exist.
pub fn apply_burn_to_elements(el: &Elements, mu: f64, t_burn: f64, dv: [f64; 3]) -> Elements {
    let st = orbit::propagate(el, mu, t_burn);
    let vel = [st.vel[0] + dv[0], st.vel[1] + dv[1], st.vel[2] + dv[2]];
    let mut el2 = orbit::elements_from_state(st.pos, vel, mu);
    el2.epoch_s = t_burn;
    el2
}

/// Apply a maneuver node at its execution time.
pub fn apply_node(el: &Elements, mu: f64, node: &ManeuverNode) -> Elements {
    let st = orbit::propagate(el, mu, node.ut_s);
    let state = StateVec {
        pos: st.pos,
        vel: st.vel,
    };
    let dv = node_dv_vector(&state, node);
    apply_burn_to_elements(el, mu, node.ut_s, dv)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bodies::{KERBIN, MUN};
    use crate::orbit;

    const MU: f64 = KERBIN.mu;
    const R_LKO: f64 = 680_000.0; // 80 km parking orbit
    const R_MUN: f64 = MUN.orbit_a_m; // 12 Mm

    fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
        let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
        (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
    }

    #[test]
    fn hohmann_known_answers() {
        // Hand-computed via vis-viva: dv1 ≈ 856.4 m/s, dv2 ≈ 364.8 m/s,
        // t_transfer ≈ 26 689 s for 680 km -> 12 Mm around Kerbin.
        let p = hohmann_plan(R_LKO, R_MUN, MU);
        assert!((p.dv1_mps - 856.4).abs() < 3.0, "dv1 = {}", p.dv1_mps);
        assert!((p.dv2_mps - 364.8).abs() < 3.0, "dv2 = {}", p.dv2_mps);
        assert!(
            (p.transfer_time_s - 26_689.0).abs() < 20.0,
            "t = {}",
            p.transfer_time_s
        );
    }

    #[test]
    fn phase_angle_schedules_departure() {
        let p = hohmann_plan(R_LKO, R_MUN, MU);
        let n_mun = orbit::mean_motion(R_MUN, MU);
        let n_v = orbit::mean_motion(R_LKO, MU);
        let phase_req = required_phase_angle(n_mun, p.transfer_time_s);
        // World state at t = 0: vessel at angle 0, Mun at its wiki M0.
        let phase_now = MUN.orbit_m0_rad.rem_euclid(TWO_PI);
        let t_dep = next_departure_time(0.0, phase_now, phase_req, n_mun, n_v);
        // The wait must be short (phases nearly aligned) and positive.
        assert!(t_dep > 0.0 && t_dep < 5_000.0, "t_dep = {t_dep}");
        // At t_dep the phase must match the requirement.
        let phase_at = (phase_now + (n_mun - n_v) * t_dep).rem_euclid(TWO_PI);
        let err = (phase_at - phase_req).abs();
        let err = err.min((err + TWO_PI).abs()).min((err - TWO_PI).abs());
        assert!(err < 1e-6, "phase error {err}");
    }

    #[test]
    fn hohmann_arrival_meets_mun() {
        // Full planning chain: park at 680 km (angle 0 at t = 0), wait for
        // the departure window, burn, coast half a transfer, and check the
        // arrival point is essentially at Mun.
        let park = orbit::circular_equatorial(R_LKO, 0.0, 0.0);
        let p = hohmann_plan(R_LKO, R_MUN, MU);
        let n_mun = orbit::mean_motion(R_MUN, MU);
        let n_v = orbit::mean_motion(R_LKO, MU);
        let phase_req = required_phase_angle(n_mun, p.transfer_time_s);
        let t_dep = next_departure_time(0.0, MUN.orbit_m0_rad, phase_req, n_mun, n_v);
        let node = ManeuverNode {
            ut_s: t_dep,
            prograde: p.dv1_mps,
            ..Default::default()
        };
        let transfer = apply_node(&park, MU, &node);
        // The transfer must be bound and reach ~Mun's orbital radius.
        assert!(transfer.e < 1.0, "e = {}", transfer.e);
        let apo = orbit::apoapsis_m(&transfer);
        assert!((apo - R_MUN).abs() / R_MUN < 0.01, "apo = {apo}");
        // Coast to arrival; compare with Mun's position.
        let t_arr = t_dep + p.transfer_time_s;
        let st = orbit::propagate(&transfer, MU, t_arr);
        let mun = orbit::propagate(&orbit::moon_elements(&MUN), KERBIN.mu, t_arr);
        let d = dist(st.pos, mun.pos);
        assert!(
            d < 200_000.0,
            "arrival {d:.0} m from Mun (SOI {} m)",
            MUN.soi_m
        );
        // Arrival speed relative to Mun is small (that gap is the insertion
        // burn, dv2).
        let dv = [
            st.vel[0] - mun.vel[0],
            st.vel[1] - mun.vel[1],
            st.vel[2] - mun.vel[2],
        ];
        let v_rel = (dv[0] * dv[0] + dv[1] * dv[1] + dv[2] * dv[2]).sqrt();
        assert!(v_rel < 500.0, "v_rel = {v_rel}");
    }

    #[test]
    fn prograde_burn_raises_apoapsis() {
        // Circular 100 km orbit; +100 m/s prograde: the burn point becomes
        // periapsis and apoapsis rises by a vis-viva-computable amount.
        let r = 700_000.0;
        let el = orbit::circular_equatorial(r, 0.0, 0.0);
        let node = ManeuverNode {
            ut_s: 0.0,
            prograde: 100.0,
            ..Default::default()
        };
        let el2 = apply_node(&el, MU, &node);
        let v = (MU / r).sqrt() + 100.0;
        let a2 = 1.0 / (2.0 / r - v * v / MU);
        let ra2 = 2.0 * a2 - r;
        assert!(
            (orbit::apoapsis_m(&el2) - ra2).abs() < 1.0,
            "ra = {}",
            orbit::apoapsis_m(&el2)
        );
        assert!(
            (orbit::periapsis_m(&el2) - r).abs() < 1.0,
            "rp = {}",
            orbit::periapsis_m(&el2)
        );
        assert!(el2.e > 0.05, "e = {}", el2.e);
    }

    #[test]
    fn true_angle_includes_argp_mean_angle_does_not() {
        // A circular orbit with argp != 0: the position angle is argp + nu,
        // while mean_angle excludes argp. At the epoch they differ by argp.
        // (For e > 0, true_angle carries an O(e) equation-of-center error
        // vs the exact position angle — negligible for the near-circular
        // parking orbits it is used on.)
        let mut el = orbit::circular_equatorial(700_000.0, 100.0, 0.5);
        el.argp_rad = 1.0;
        let ta = true_angle(&el, MU, 100.0);
        let ma = mean_angle(&el, MU, 100.0);
        let diff = (ta - ma + TWO_PI).rem_euclid(TWO_PI);
        assert!(
            (diff - 1.0).abs() < 1e-12 || (diff - 1.0 - TWO_PI).abs() < 1e-12,
            "ta - argp should equal ma, diff = {diff}"
        );
        // And true_angle tracks the propagated position angle exactly (e = 0).
        let st = orbit::propagate(&el, MU, 1_000.0);
        let pos_ang = st.pos[1].atan2(st.pos[0]).rem_euclid(TWO_PI);
        let err = (true_angle(&el, MU, 1_000.0) - pos_ang).abs();
        let err = err.min((err + TWO_PI).abs()).min((err - TWO_PI).abs());
        assert!(err < 1e-9, "true_angle vs position angle: {err}");
    }

    #[test]
    fn velocity_frame_is_orthonormal() {
        let pos = [700_000.0, 0.0, 0.0];
        let vel = [0.0, 2_246.0, 0.0];
        let (p, n, r) = velocity_frame(pos, vel);
        // prograde = +Y, normal = +Z, radial_in = -X (toward the center).
        assert!((p[1] - 1.0).abs() < 1e-12);
        assert!((n[2] - 1.0).abs() < 1e-12);
        assert!((r[0] + 1.0).abs() < 1e-12, "radial_in = {r:?}");
    }
}
