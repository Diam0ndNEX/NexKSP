//! M2 — Keplerian orbital mechanics for `nksp-sim`.
//!
//! Classical two-body orbit propagation around a single central body:
//! Keplerian elements <-> state vectors, Kepler-equation solving, and the
//! derived quantities the UI needs (apoapsis, periapsis, period).
//!
//! Frame convention: body-centered inertial, +Z = north pole of the central
//! body's equator, +X = reference direction. All values f64, SI units
//! (meters, seconds).
//!
//! Scope note: elliptical orbits only (0 <= e < 1). Hyperbolic/parabolic
//! propagation arrives with maneuver planning (later M2 chunk); `propagate`
//! guards `e < 1`.

use crate::bodies::Body;

const TWO_PI: f64 = 2.0 * std::f64::consts::PI;

/// Classical Keplerian elements at an epoch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Elements {
    /// Semi-major axis, meters.
    pub a_m: f64,
    /// Eccentricity (0 = circular).
    pub e: f64,
    /// Inclination, radians.
    pub inc_rad: f64,
    /// Longitude of ascending node, radians.
    pub lan_rad: f64,
    /// Argument of periapsis, radians.
    pub argp_rad: f64,
    /// Mean anomaly at `epoch_s`, radians.
    pub m0_rad: f64,
    /// Epoch of `m0_rad`, seconds (game time).
    pub epoch_s: f64,
}

/// Position/velocity state vector in a body-centered inertial frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StateVec {
    /// Position, meters.
    pub pos: [f64; 3],
    /// Velocity, meters/second.
    pub vel: [f64; 3],
}

/// Mean motion, rad/s.
pub fn mean_motion(a_m: f64, mu: f64) -> f64 {
    (mu / (a_m * a_m * a_m)).sqrt()
}

/// Orbital period, seconds (elliptical orbits only).
pub fn period(a_m: f64, mu: f64) -> f64 {
    TWO_PI / mean_motion(a_m, mu)
}

/// Apoapsis radius, meters.
pub fn apoapsis_m(el: &Elements) -> f64 {
    el.a_m * (1.0 + el.e)
}

/// Periapsis radius, meters.
pub fn periapsis_m(el: &Elements) -> f64 {
    el.a_m * (1.0 - el.e)
}

/// Apoapsis altitude above a body's surface, meters.
pub fn apoapsis_alt_m(el: &Elements, body: &Body) -> f64 {
    apoapsis_m(el) - body.radius_m
}

/// Periapsis altitude above a body's surface, meters.
pub fn periapsis_alt_m(el: &Elements, body: &Body) -> f64 {
    periapsis_m(el) - body.radius_m
}

/// Build a circular, equatorial element set (tests + later "circularize" helper).
pub fn circular_equatorial(a_m: f64, epoch_s: f64, m0_rad: f64) -> Elements {
    Elements {
        a_m,
        e: 0.0,
        inc_rad: 0.0,
        lan_rad: 0.0,
        argp_rad: 0.0,
        m0_rad,
        epoch_s,
    }
}

/// Orbital elements of a moon around Kerbin (e = 0 by wiki data).
///
/// Propagate with `propagate(&moon_elements(&MUN), KERBIN.mu, t)`.
pub fn moon_elements(moon: &Body) -> Elements {
    Elements {
        a_m: moon.orbit_a_m,
        e: 0.0,
        inc_rad: moon.orbit_inc_rad,
        lan_rad: 0.0,
        argp_rad: 0.0,
        m0_rad: moon.orbit_m0_rad,
        epoch_s: 0.0,
    }
}

/// Solve Kepler's equation M = E - e*sin(E) for the eccentric anomaly E.
///
/// Newton-Raphson from the `M + e*sin(M)` starter; converges for e < ~0.9.
/// `e == 0` short-circuits to `E = M`.
pub fn solve_kepler(m_rad: f64, e: f64) -> f64 {
    if e.abs() < 1e-12 {
        return m_rad;
    }
    let mut m = m_rad.rem_euclid(TWO_PI);
    if m > std::f64::consts::PI {
        m -= TWO_PI;
    }
    let mut ecc_anom = m + e * m.sin();
    for _ in 0..60 {
        let f = ecc_anom - e * ecc_anom.sin() - m;
        let fp = 1.0 - e * ecc_anom.cos();
        let delta = f / fp;
        ecc_anom -= delta;
        if delta.abs() < 1e-13 {
            break;
        }
    }
    ecc_anom
}

/// Propagate a Keplerian orbit to game time `t_s` around a body with `mu`.
///
/// Panics if `e >= 1` (hyperbolic/parabolic not yet supported).
pub fn propagate(el: &Elements, mu: f64, t_s: f64) -> StateVec {
    assert!(
        el.e < 1.0,
        "hyperbolic/parabolic propagation not implemented (e = {})",
        el.e
    );
    let n = mean_motion(el.a_m, mu);
    let m = el.m0_rad + n * (t_s - el.epoch_s);
    let big_e = solve_kepler(m, el.e);

    let sqrt_1me2 = (1.0 - el.e * el.e).sqrt();
    // True anomaly from eccentric anomaly.
    let nu = f64::atan2(sqrt_1me2 * big_e.sin(), big_e.cos() - el.e);
    let r = el.a_m * (1.0 - el.e * big_e.cos());
    let p = el.a_m * (1.0 - el.e * el.e);
    let v_mag = (mu / p).sqrt(); // = mu / h

    // Position: standard closed form via argument of latitude u = argp + nu.
    let u = nu + el.argp_rad;
    let (sin_o, cos_o) = el.lan_rad.sin_cos();
    let (sin_i, cos_i) = el.inc_rad.sin_cos();
    let cos_u = u.cos();
    let sin_u = u.sin();
    let pos = [
        r * (cos_o * cos_u - sin_o * sin_u * cos_i),
        r * (sin_o * cos_u + cos_o * sin_u * cos_i),
        r * sin_u * sin_i,
    ];

    // Velocity: perifocal components (-sin(nu), e + cos(nu)) * sqrt(mu/p),
    // rotated by the argp-based (not u-based) matrix.
    let vp_x = -v_mag * nu.sin();
    let vp_y = v_mag * (el.e + nu.cos());
    let (sin_w, cos_w) = el.argp_rad.sin_cos();
    let vel = [
        vp_x * (cos_o * cos_w - sin_o * sin_w * cos_i)
            + vp_y * (-cos_o * sin_w - sin_o * cos_w * cos_i),
        vp_x * (sin_o * cos_w + cos_o * sin_w * cos_i)
            + vp_y * (-sin_o * sin_w + cos_o * cos_w * cos_i),
        vp_x * (sin_w * sin_i) + vp_y * (cos_w * sin_i),
    ];
    StateVec { pos, vel }
}

/// Recover Keplerian elements from a state vector (orbit determination).
///
/// `m0_rad` is the mean anomaly *at this state* — set `epoch_s` on the
/// returned elements to the state's time. Degenerate cases: e ~ 0 leaves
/// argp/lan arbitrary (0); equatorial i ~ 0 leaves lan arbitrary (0).
pub fn elements_from_state(pos: [f64; 3], vel: [f64; 3], mu: f64) -> Elements {
    let dot = |a: &[f64; 3], b: &[f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let cross = |a: &[f64; 3], b: &[f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let norm = |v: &[f64; 3]| dot(v, v).sqrt();

    let r = norm(&pos);
    let v2 = dot(&vel, &vel);
    let h = cross(&pos, &vel);
    let h_norm = norm(&h);
    let r_dot_v = dot(&pos, &vel);

    // Eccentricity vector.
    let e_vec = [
        ((v2 - mu / r) * pos[0] - r_dot_v * vel[0]) / mu,
        ((v2 - mu / r) * pos[1] - r_dot_v * vel[1]) / mu,
        ((v2 - mu / r) * pos[2] - r_dot_v * vel[2]) / mu,
    ];
    let e = norm(&e_vec);

    // Semi-major axis from vis-viva (elliptical only).
    let energy = 0.5 * v2 - mu / r;
    let a_m = -mu / (2.0 * energy);

    // Inclination and node vector.
    let inc_rad = (h[2] / h_norm).clamp(-1.0, 1.0).acos();
    let n_vec = cross(&[0.0, 0.0, 1.0], &h); // z_hat x h -> points to ascending node
    let n_norm = norm(&n_vec);
    let lan_rad = if n_norm > 1e-9 {
        n_vec[1].atan2(n_vec[0])
    } else {
        0.0
    };

    // Argument of periapsis.
    let argp_rad = if e > 1e-9 {
        if n_norm > 1e-9 {
            let mut w = (dot(&n_vec, &e_vec) / (n_norm * e)).clamp(-1.0, 1.0).acos();
            if e_vec[2] < 0.0 {
                w = TWO_PI - w;
            }
            w
        } else {
            // Equatorial: lan is forced to 0, so argp must carry the full
            // angle from +X to periapsis — otherwise the orientation is
            // lost and propagation rebuilds the orbit rotated.
            e_vec[1].atan2(e_vec[0]).rem_euclid(TWO_PI)
        }
    } else {
        0.0
    };

    // True anomaly.
    let nu = if e > 1e-9 {
        let mut nv = (dot(&e_vec, &pos) / (e * r)).clamp(-1.0, 1.0).acos();
        if r_dot_v < 0.0 {
            nv = TWO_PI - nv;
        }
        nv
    } else if inc_rad.abs() > 1e-9 {
        // Circular inclined orbit: argument of latitude measured from the
        // node vector (argp is returned as 0, so nu == u here).
        let cos_u = dot(&n_vec, &pos) / (n_norm * r);
        let sin_u = dot(&cross(&n_vec, &pos), &h) / (n_norm * h_norm * r);
        sin_u.atan2(cos_u).rem_euclid(TWO_PI)
    } else {
        // Equatorial circular: angle from +X to position.
        pos[1].atan2(pos[0]).rem_euclid(TWO_PI)
    };

    // Eccentric anomaly -> mean anomaly.
    let big_e = if e > 1e-12 {
        f64::atan2((1.0 - e * e).sqrt() * nu.sin(), e + nu.cos())
    } else {
        nu
    };
    let m0 = (big_e - e * big_e.sin()).rem_euclid(TWO_PI);

    Elements {
        a_m,
        e,
        inc_rad,
        lan_rad,
        argp_rad,
        m0_rad: m0,
        epoch_s: 0.0,
    }
}

/// KSP's sphere-of-influence radius formula: r_SOI = a * (mu2/mu1)^(2/5).
///
/// Used for patched-conic switching between a primary and secondary body.
pub fn soi_radius(a_m: f64, mu_primary: f64, mu_secondary: f64) -> f64 {
    a_m * (mu_secondary / mu_primary).powf(0.4)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bodies::{KERBIN, MINMUS, MUN};
    use crate::kerbin;

    #[test]
    fn kepler_solver_circular_and_elliptical() {
        // e = 0: E == M.
        let m = 1.234;
        assert!((solve_kepler(m, 0.0) - m).abs() < 1e-12);
        // e = 0.6: verify M = E - e sin E after solving.
        let e = 0.6;
        for m in [-2.5, -0.3, 0.7, 2.9] {
            let big_e = solve_kepler(m, e);
            let residual = big_e - e * big_e.sin() - m.rem_euclid(TWO_PI);
            assert!(
                residual.abs() < 1e-9 || (residual.abs() - TWO_PI).abs() < 1e-9,
                "m={m} residual={residual}"
            );
        }
    }

    #[test]
    fn circular_orbit_returns_to_start_after_one_period() {
        let el = circular_equatorial(700_000.0 + kerbin::RADIUS_M, 0.0, 0.0);
        let t_period = period(el.a_m, kerbin::MU);
        let s0 = propagate(&el, kerbin::MU, 0.0);
        let s1 = propagate(&el, kerbin::MU, t_period);
        for i in 0..3 {
            assert!((s0.pos[i] - s1.pos[i]).abs() < 1.0, "pos[{i}] drifted");
            assert!((s0.vel[i] - s1.vel[i]).abs() < 1e-3, "vel[{i}] drifted");
        }
    }

    #[test]
    fn state_to_elements_roundtrip() {
        // Elliptical, inclined orbit — the hard case.
        let el = Elements {
            a_m: 900_000.0,
            e: 0.2,
            inc_rad: 0.5,
            lan_rad: 1.1,
            argp_rad: 2.2,
            m0_rad: 0.4,
            epoch_s: 100.0,
        };
        let state = propagate(&el, kerbin::MU, 5_000.0);
        let recovered = elements_from_state(state.pos, state.vel, kerbin::MU);
        assert!(
            (recovered.a_m - el.a_m).abs() < 1e-3,
            "a: {}",
            recovered.a_m
        );
        assert!((recovered.e - el.e).abs() < 1e-6, "e: {}", recovered.e);
        assert!(
            (recovered.inc_rad - el.inc_rad).abs() < 1e-6,
            "i: {}",
            recovered.inc_rad
        );
        // Re-propagating the recovered elements must reproduce the state.
        let mut el2 = recovered;
        el2.epoch_s = 5_000.0; // recovered m0 is referenced to this state
        let state2 = propagate(&el2, kerbin::MU, 5_000.0);
        if std::env::var("NKSP_DEBUG").is_ok() {
            println!(
                "orig  lan={} argp={} m0={}",
                el.lan_rad, el.argp_rad, el.m0_rad
            );
            println!(
                "recov lan={} argp={} m0={}",
                recovered.lan_rad, recovered.argp_rad, recovered.m0_rad
            );
            println!("state  {:?} {:?}", state.pos, state.vel);
            println!("state2 {:?} {:?}", state2.pos, state2.vel);
        }
        for i in 0..3 {
            assert!(
                (state.pos[i] - state2.pos[i]).abs() < 1.0,
                "pos[{i}] roundtrip failed"
            );
            assert!(
                (state.vel[i] - state2.vel[i]).abs() < 1e-2,
                "vel[{i}] roundtrip failed"
            );
        }
    }

    #[test]
    fn apoapsis_periapsis_identities() {
        let el = Elements {
            a_m: 800_000.0,
            e: 0.1,
            inc_rad: 0.0,
            lan_rad: 0.0,
            argp_rad: 0.0,
            m0_rad: 0.0,
            epoch_s: 0.0,
        };
        assert!((apoapsis_m(&el) - 880_000.0).abs() < 1e-6);
        assert!((periapsis_m(&el) - 720_000.0).abs() < 1e-6);
        assert!((apoapsis_alt_m(&el, &KERBIN) - 280_000.0).abs() < 1e-6);
    }

    #[test]
    fn mun_orbit_matches_wiki_numbers() {
        // Wiki-consistent set: a = 12 Mm, v = 542.5 m/s, T = 138 984 s.
        let v = crate::circular_speed(MUN.orbit_a_m, kerbin::MU);
        assert!((v - 542.5).abs() < 0.5, "mun orbital speed {v}");
        let t = period(MUN.orbit_a_m, kerbin::MU);
        assert!((t - 138_984.0).abs() < 2.0, "mun period {t}");
        // SOI formula reproduces the wiki value within 0.1%.
        let soi = soi_radius(MUN.orbit_a_m, kerbin::MU, MUN.mu);
        assert!(
            (soi - MUN.soi_m).abs() / MUN.soi_m < 1e-3,
            "mun soi formula {soi} vs {}",
            MUN.soi_m
        );
    }

    #[test]
    fn minmus_soi_formula_matches_wiki() {
        let soi = soi_radius(MINMUS.orbit_a_m, kerbin::MU, MINMUS.mu);
        assert!(
            (soi - MINMUS.soi_m).abs() / MINMUS.soi_m < 1e-3,
            "minmus soi {soi} vs {}",
            MINMUS.soi_m
        );
    }
}
