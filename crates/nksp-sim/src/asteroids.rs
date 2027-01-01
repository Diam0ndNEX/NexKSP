//! NexKSP — Phase 1 #6: asteroids & comets.
//!
//! Stock KSP's asteroids: small bodies on eccentric Kerbin orbits
//! (comets are rare, highly eccentric visitors). They serve as
//! rendezvous targets for contracts and science.
//!
//! v1: an asteroid is a lightweight passive vessel — one inert
//! "asteroid" part on a Keplerian orbit, propagated by the same
//! integrator as everything else (gravity is mass-independent, so
//! the orbit is identical to any other vessel's). [`asteroid_target`]
//! places one on a configurable eccentric orbit; the tracking
//! station's PLACE ASTEROID button spawns it as the rendezvous
//! target (the [`crate::docking`] target machinery is generic — an
//! asteroid IS a target vessel).
//!
//! ## Documented approximations (v1)
//!
//! - v1 asteroids are **rendezvous/encounter targets, not docking
//!   targets**: [`crate::docking::try_dock`] requires a docking port
//!   on both sides and the asteroid carries none. Encounter =
//!   proximity ([`ENCOUNTER_RANGE_M`]); the app surfaces it on the
//!   rendezvous HUD line. Contract integration (a stock-style
//!   "asteroid rendezvous" objective) is a follow-up — the contract
//!   engine's event set has no asteroid variant yet.
//! - The orbit is equatorial/prograde (the planar model has no
//!   inclination); stock asteroids are often highly inclined.
//! - Mass/radius are documented constants, not stock part values.

use crate::bodies::KERBIN;
use crate::flight::VesselState;
use crate::vessel::{PartDef, Vessel, part};

/// Asteroid body mass, kg (documented constant — stock bodies range
/// from ~1 t (Potato/comets) to ~100 kt (class D); the v1 factory
/// uses a small representative body).
pub const ASTEROID_MASS_KG: f64 = 2500.0;
/// Asteroid part radius, m (render-size stand-in).
pub const ASTEROID_RADIUS_M: f64 = 1.2;
/// Encounter range, m — the "asteroid encounter" notification band.
pub const ENCOUNTER_RANGE_M: f64 = 100.0;

/// Build an asteroid: one inert part, no engine, no lift.
pub fn asteroid_body(name: &str) -> Vessel {
    Vessel::new(
        name,
        vec![part(
            PartDef {
                name: "Asteroid",
                mass_dry_kg: ASTEROID_MASS_KG,
                fuel_kg: 0.0,
                length_m: ASTEROID_RADIUS_M * 2.0,
                radius_m: ASTEROID_RADIUS_M,
                engine: None,
                drag_cd: 0.8,
                drag_area_m2: 3.14 * ASTEROID_RADIUS_M * ASTEROID_RADIUS_M,
                lift_area_m2: 0.0,
            },
            None,
            None,
        )],
    )
}

/// Place an asteroid on an orbit with the given periapsis altitude
/// and eccentricity (equatorial, prograde — the planar model). The
/// state starts AT periapsis (fastest, purely tangential).
pub fn asteroid_target(peri_alt_m: f64, eccentricity: f64) -> (Vessel, VesselState) {
    let vessel = asteroid_body("Asteroid");
    let r_p = KERBIN.radius_m + peri_alt_m;
    let a = r_p / (1.0 - eccentricity);
    // Vis-viva at periapsis: v² = μ(2/r − 1/a).
    let v_p = (KERBIN.mu * (2.0 / r_p - 1.0 / a)).max(0.0).sqrt();
    let state = VesselState {
        pos: [r_p, 0.0, 0.0],
        vel: [0.0, v_p, 0.0],
        pitch: 0.0,
        pitch_rate: 0.0,
    };
    (vessel, state)
}

/// True if `other` is within encounter range of `self` (reuses the
/// docking module's relative-motion geometry).
pub fn in_encounter(a: &VesselState, b: &VesselState) -> bool {
    crate::docking::relative_motion(a, b).distance_m <= ENCOUNTER_RANGE_M
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flight;

    /// Zero input (the app's ZERO_INPUT lives in the app crate; the
    /// sim-side tests build their own).
    fn zero_input() -> crate::flight::ControlInput {
        crate::flight::ControlInput {
            throttle: 0.0,
            pitch_cmd: 0.0,
            sas_target: None,
        }
    }

    fn spec_energy(s: &VesselState) -> f64 {
        let r = (s.pos[0] * s.pos[0] + s.pos[1] * s.pos[1] + s.pos[2] * s.pos[2]).sqrt();
        let v2 = s.vel[0] * s.vel[0] + s.vel[1] * s.vel[1] + s.vel[2] * s.vel[2];
        v2 / 2.0 - KERBIN.mu / r
    }

    /// Radial distance from the body centre — the orbit's altitude
    /// metric (pos[0] alone is NOT the radius once the body swings
    /// around the planet).
    fn rad(s: &VesselState) -> f64 {
        (s.pos[0] * s.pos[0] + s.pos[1] * s.pos[1] + s.pos[2] * s.pos[2]).sqrt()
    }

    #[test]
    fn circular_asteroid_orbit_holds_altitude() {
        let (mut v, mut s) = asteroid_target(200_000.0, 0.0);
        let r0 = rad(&s);
        for _ in 0..5000 {
            flight::step(&mut v, &mut s, &zero_input(), &KERBIN);
        }
        let r1 = rad(&s);
        assert!(
            (r1 - r0).abs() / r0 < 1e-3,
            "circular orbit drifts: {r0} -> {r1}"
        );
    }

    #[test]
    fn eccentric_orbit_conserves_energy_and_climbs() {
        let (mut v, mut s) = asteroid_target(150_000.0, 0.25);
        let alt0 = rad(&s) - KERBIN.radius_m;
        let e0 = spec_energy(&s);
        // Quarter period ≈ 835 s ≈ 41,786 ticks at 50 Hz; step a
        // sixth of it — the asteroid must be climbing toward apoapsis
        // with (numerically) conserved energy.
        for _ in 0..7000 {
            flight::step(&mut v, &mut s, &zero_input(), &KERBIN);
        }
        let alt1 = rad(&s) - KERBIN.radius_m;
        let e1 = spec_energy(&s);
        assert!(alt1 > alt0, "climbs toward apoapsis: {alt0} -> {alt1}");
        // Symplectic (semi-implicit) Euler: the energy error is a
        // bounded oscillation, not a secular drift — 1e-4 is a
        // generous band for 4% of an eccentric orbit.
        assert!(
            (e1 - e0).abs() / e0.abs() < 1e-4,
            "energy conserved: {e0} -> {e1}"
        );
    }

    #[test]
    fn encounter_range_and_no_dock_port() {
        let (_, mut a) = asteroid_target(150_000.0, 0.0);
        let mut b = a;
        assert!(in_encounter(&a, &b));
        b.pos = [a.pos[0] + 500.0, 0.0, 0.0];
        assert!(!in_encounter(&a, &b));
        // Documented: the asteroid carries no docking port — v1
        // asteroids are rendezvous targets only.
        let v = asteroid_body("Asteroid");
        assert!(crate::docking::docking_port_index(&v).is_none());
    }
}
