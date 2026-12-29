//! Kerbol-system body constants (M2).
//!
//! Sources: KSP wiki (kerbalspaceprogram.fandom.com) body pages, cross-checked
//! for internal consistency (orbital period vs semi-major axis vs SOI formula).
//! Note: the fandom Mun infobox lists SMA 11 400 000 m, but its own period
//! (138 984 s), orbital velocity (542.5 m/s) and SOI (2 429 559.1 m) are all
//! consistent with **12 000 000 m** — the 11.4 Mm figure is the outlier and is
//! ignored (verified 2026-12-29).
//!
//! The user's KSP1 install (C:/games/kerbal space program) keeps stock body
//! data inside Assembly-CSharp.dll / Unity assets, not GameData .cfg files,
//! so wiki values + consistency checks are the reference until a DLL
//! decompile confirms them.

/// Static description of a celestial body.
#[derive(Clone, Copy, Debug)]
pub struct Body {
    pub name: &'static str,
    /// Mean radius, meters.
    pub radius_m: f64,
    /// Gravitational parameter (GM), m^3/s^2.
    pub mu: f64,
    /// Sphere-of-influence radius, meters (patched-conic boundary).
    pub soi_m: f64,
    /// Sidereal rotation period, seconds.
    pub rotation_period_s: f64,
    /// Surface gravity, m/s^2 (informational; consistent with mu/r^2).
    pub surface_g: f64,
    /// Orbit around the parent body (for moons): semi-major axis, m.
    pub orbit_a_m: f64,
    /// Orbital inclination relative to the parent's equator, radians.
    pub orbit_inc_rad: f64,
    /// Mean anomaly at UT 0 s, radians.
    pub orbit_m0_rad: f64,
    /// Atmosphere scale height, meters. 0 => airless body (no atmosphere).
    pub atmo_scale_height_m: f64,
    /// Sea-level air density, kg/m^3. 0 => airless.
    pub atmo_sea_level_density: f64,
    /// Top of atmosphere, meters. 0 => airless.
    pub atmo_top_m: f64,
}

/// Kerbin — homeworld. Values match the `kerbin` module in lib.rs.
pub const KERBIN: Body = Body {
    name: "Kerbin",
    radius_m: 600_000.0,
    mu: 3.5316e12,
    soi_m: 84_159_286.0,
    rotation_period_s: 21_600.0,
    surface_g: 9.81,
    orbit_a_m: 0.0, // orbits Kerbol Sun (M4+)
    orbit_inc_rad: 0.0,
    orbit_m0_rad: 0.0,
    atmo_scale_height_m: 5_000.0,
    atmo_sea_level_density: 1.225,
    atmo_top_m: 70_000.0,
};

/// Mun — Kerbin's moon. Wiki-consistent values (see module docs).
/// Airless (KSP: no atmosphere).
pub const MUN: Body = Body {
    name: "Mun",
    radius_m: 200_000.0,
    mu: 6.5138398e10,
    soi_m: 2_429_559.1,
    rotation_period_s: 138_984.38, // tidally locked to its orbit
    surface_g: 1.63,
    orbit_a_m: 12_000_000.0,
    orbit_inc_rad: 0.0,
    orbit_m0_rad: 1.98,
    atmo_scale_height_m: 0.0,
    atmo_sea_level_density: 0.0,
    atmo_top_m: 0.0,
};

/// Minmus — Kerbin's distant, low-gravity moon. Airless (KSP: no atmosphere).
pub const MINMUS: Body = Body {
    name: "Minmus",
    radius_m: 60_000.0,
    mu: 1.7658e9,
    soi_m: 2_247_428.4,
    rotation_period_s: 40_400.0,
    surface_g: 0.491,
    orbit_a_m: 47_000_000.0,
    orbit_inc_rad: 0.10471975511965977, // 6 degrees
    orbit_m0_rad: 0.94,
    atmo_scale_height_m: 0.0,
    atmo_sea_level_density: 0.0,
    atmo_top_m: 0.0,
};

/// All bodies relevant so far, in order of progression.
pub const PROGRESSION: [&Body; 3] = [&KERBIN, &MUN, &MINMUS];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_gravity_consistent_with_mu_and_radius() {
        for b in [&KERBIN, &MUN, &MINMUS] {
            let g = b.mu / (b.radius_m * b.radius_m);
            assert!(
                (g - b.surface_g).abs() / b.surface_g < 0.01,
                "{}: computed {g} vs published {}",
                b.name,
                b.surface_g
            );
        }
    }

    #[test]
    fn soi_values_match_laplace_formula() {
        // KSP computes SOI = a * (mu_sec/mu_prim)^(2/5); wiki values should
        // agree within 0.1% for both moons.
        let mun_soi = MUN.orbit_a_m * (MUN.mu / KERBIN.mu).powf(0.4);
        assert!((mun_soi - MUN.soi_m).abs() / MUN.soi_m < 1e-3);
        let minmus_soi = MINMUS.orbit_a_m * (MINMUS.mu / KERBIN.mu).powf(0.4);
        assert!((minmus_soi - MINMUS.soi_m).abs() / MINMUS.soi_m < 1e-3);
    }
}