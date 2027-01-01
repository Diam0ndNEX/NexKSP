//! `nksp-sim` — the deterministic simulation core of NexKSP.
//!
//! No Bevy, no rendering, no window: orbits, atmosphere, vessels, staging.
//! Everything here is headless and unit-testable. The Bevy shell lives in
//! `nksp-app` and only reads from / writes to this crate.
//!
//! Ground rules (see PLAN.md §5):
//! - All positions/velocities in `f64`, SI units (meters, seconds).
//! - Fixed-timestep integration; no frame-rate dependence.
//! - Determinism: no HashMap iteration in physics paths, seeded RNG only.

pub mod atmo;
pub mod asteroids;
pub mod bodies;
pub mod career;
pub mod catalog;
pub mod contract_defs;
pub mod contracts;
pub mod designs;
pub mod docking;
pub mod eva;
pub mod flight;
pub mod gear;
pub mod heating;
pub mod kerbal;
pub mod landing;
pub mod maneuver;
pub mod orbit;
pub mod parachutes;
pub mod part_stats;
pub mod rails;
pub mod recovery;
pub mod save;
pub mod science;
pub mod science_defs;
pub mod sfs;
pub mod tech;
pub mod tech_tree;
pub mod thermal;
pub mod tracking;
pub mod trait_defs;
pub mod vab;
pub mod vessel;

/// Kerbin — the starter body. Constants decoded 1:1 from the user's KSP1
/// install (sharedassets9.assets + decompiled Assembly-CSharp.dll); see
/// bodies.rs for the full derivation and the `atmo` module for the
/// machine-generated atmosphere model (tools/gen_atmo_rs.py).
pub mod kerbin {
    /// Mean radius, meters (decoded).
    pub const RADIUS_M: f64 = 600_000.0;
    /// Standard gravitational parameter (GM), m^3/s^2.
    /// Decoded: Radius² · GeeASL · g0 = 3.5316e12 exactly.
    pub const MU: f64 = 3.5316e12;
    /// Surface gravity, m/s^2 (decoded GeeASL · g0 = 9.81).
    pub const SURFACE_G: f64 = 9.81;
    /// Top of atmosphere, meters — at/above this, P = T = ρ = 0 (decoded
    /// `atmosphereDepth`). The real pressure/temperature model lives in
    /// the `atmo` module (serialized stock FloatCurves).
    pub const ATMO_TOP_M: f64 = 70_000.0;
    /// Sidereal day, seconds (Kerbin spins a 6-hour day).
    pub const DAY_S: f64 = 21_600.0;
    /// Sphere-of-influence radius, meters (patched-conic boundary).
    pub const SOI_M: f64 = 84_159_286.0;
}

/// Standard gravity, m/s².
pub const G0: f64 = 9.80665;

/// Air density at altitude `alt_m` over Kerbin using the stock model.
///
/// Returns 0.0 at/above the top of atmosphere (70 km).
pub fn atmosphere_density(alt_m: f64) -> f64 {
    atmosphere_density_body(alt_m, &crate::bodies::KERBIN)
}

/// Air density (kg/m³) at altitude `alt_m` above `body` — the stock model
/// decoded from `CelestialBody` (decompiled): pressure and temperature come
/// from the body's serialized FloatCurves (Unity AnimationCurve,
/// ClampForever) and density follows the ideal-gas chain
/// `GetDensity(P, T) = P · 1000 · M / (R · T)`. Returns 0.0 for airless
/// bodies and at/above the atmosphere depth.
pub fn atmosphere_density_body(alt_m: f64, body: &crate::bodies::Body) -> f64 {
    match body.atmo {
        Some(spec) => crate::atmo::density(spec, alt_m),
        None => 0.0,
    }
}

/// Circular orbital speed at radius `r_m` around a body with parameter `mu`.
pub fn circular_speed(r_m: f64, mu: f64) -> f64 {
    (mu / r_m).sqrt()
}

/// Orbital period of a circular orbit at radius `r_m` around body `mu`.
pub fn circular_period(r_m: f64, mu: f64) -> f64 {
    2.0 * std::f64::consts::PI * (r_m.powi(3) / mu).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kerbin_low_orbit_speed_is_about_2_3_km_s() {
        // KSP rule of thumb: ~2.2-2.3 km/s for low Kerbin orbit.
        let v = circular_speed(kerbin::RADIUS_M + 70_000.0, kerbin::MU);
        assert!((v - 2_260.0).abs() < 60.0, "got {v} m/s");
    }

    #[test]
    fn surface_gravity_matches_mu_over_r_squared() {
        let g = kerbin::MU / kerbin::RADIUS_M.powi(2);
        assert!((g - kerbin::SURFACE_G).abs() < 0.02, "got {g} m/s^2");
    }

    #[test]
    fn atmosphere_fades_with_altitude_and_caps_at_top() {
        assert!(atmosphere_density(0.0) > 1.2);
        assert!(atmosphere_density(20_000.0) < atmosphere_density(5_000.0));
        assert_eq!(atmosphere_density(kerbin::ATMO_TOP_M), 0.0);
        assert_eq!(atmosphere_density(kerbin::ATMO_TOP_M + 1.0), 0.0);
    }
}
