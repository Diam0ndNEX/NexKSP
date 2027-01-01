//! M4 re-entry heating: convective + radiative part temperatures,
//! heat-shield ablation, and damage above each part's stock `maxTemp`.
//!
//! Model (KSP-scale approximation; every constant documented + tunable until
//! the decompiled `Part.cs` thermal code can be checked on the PC — the
//! decompiled dump lives on the Windows box only):
//!
//! ```text
//! convective flux   q_c = K_CONV · ρ · v³                [W/m²]
//! radiative flux    q_r = ε·σ·(T⁴ − T_amb⁴)              [W/m²]
//! temperature       dT/dt = (q_c − q_r) / THERMAL_INERTIA
//! damage            T > max_temp_k:
//!                   damage += DAMAGE_RATE·(T−max)/max·dt;  damage ≥ 1 → destroyed
//! heat shields      while ablator mass > 0 and q_c exceeds what radiation can
//!                   shed at the clamp temperature, T is pinned at
//!                   ABLATION_TEMP_FRAC·max_temp and the excess flux ablates
//!                   mass: dm/dt = ABLATION_RATE·excess[W/m²]·1e-6·dt
//! ```
//!
//! The ρ·v³ convective scaling is KSP's famous re-entry law (heating grows
//! with the cube of airspeed). K_CONV is tuned so that (a) sea-level max-Q
//! (~300 m/s at ρ ≈ 1.2) keeps parts below their ~2000 K thresholds —
//! rockets don't melt on the pad — and (b) re-entry at ≥ 1700 m/s below
//! ~20 km exceeds them — unshielded capsules burn up. Both match observed
//! KSP behaviour. Replace with decompiled constants when PC access returns.
//!
//! Per-part `max_temp_k` / `emissivity` are the real cfg values
//! (machine-generated `thermal.rs`, 556/564 parts have maxTemp).

use crate::thermal;

/// Stefan-Boltzmann constant, W/(m²·K⁴).
pub const STEFAN_BOLTZMANN: f64 = 5.670_374_419e-8;

/// Convective heating coefficient: q_c = K_CONV·ρ·v³. Tuning rationale in the
/// module docs (max-Q vs re-entry discrimination).
pub const K_CONV: f64 = 0.007;

/// Effective thermal mass per unit skin area, kg/m² (documented
/// approximation — stock `skinMassPerUnit` values are code-side, PC-only).
pub const SKIN_MASS_PER_AREA: f64 = 2.0;

/// Specific heat capacity, J/(kg·K) — aluminium-ish stock default.
pub const HEAT_CAPACITY: f64 = 900.0;

/// Thermal inertia, J/(m²·K): divides the net flux into dT/dt.
pub const THERMAL_INERTIA: f64 = SKIN_MASS_PER_AREA * HEAT_CAPACITY;

/// Damage rate: damage per second at T = 2×maxTemp (scales linearly above).
pub const DAMAGE_RATE: f64 = 1.0;

/// Heat shields pin temperature at this fraction of maxTemp while ablator lasts.
pub const ABLATION_TEMP_FRAC: f64 = 0.75;

/// Ablation rate: kg of shield mass per (MW/m² of excess flux) per second.
pub const ABLATION_RATE: f64 = 0.5;

/// Ambient/rest temperature new parts start at, K (Kerbin sea-level standard).
pub const AMBIENT_K: f64 = 288.0;

/// Outcome of one heating tick.
#[derive(Clone, Debug, Default)]
pub struct ThermalReport {
    /// Highest part temperature after the tick, K.
    pub max_part_temp_k: f64,
    /// Indices of parts whose damage reached 1.0 (destroyed) this tick.
    pub destroyed: Vec<usize>,
    /// Shield ablator mass lost this tick, kg.
    pub ablated_kg: f64,
}

/// Advance part temperatures by `dt` seconds given local air density `rho`
/// (kg/m³), airspeed `v_rel` (m/s), and ambient temperature `t_amb_k`.
///
/// Takes a part slice (not a whole `Vessel`) so tests can drive it directly.
/// Destroyed parts are reported by index; removal is the caller's job (it
/// interacts with staging indices).
pub fn step_thermal(
    parts: &mut [crate::vessel::Part],
    rho: f64,
    v_rel: f64,
    t_amb_k: f64,
    dt: f64,
) -> ThermalReport {
    let mut rep = ThermalReport::default();
    let q_conv = K_CONV * rho * v_rel * v_rel * v_rel;

    for (i, p) in parts.iter_mut().enumerate() {
        let th = thermal::by_name(&p.def.name);
        let max_t = th.map_or(thermal::DEFAULT_MAX_TEMP_K, |t| t.max_temp_k);
        let eps = th.map_or(thermal::DEFAULT_EMISSIVITY, |t| t.emissivity);
        let shielded = th.map_or(false, |t| t.is_heat_shield) && p.shield_mass_kg > 0.0;

        let t = p.temperature_k;
        let q_rad = eps * STEFAN_BOLTZMANN * (t.powi(4) - t_amb_k.powi(4));

        if shielded {
            let t_clamp = max_t * ABLATION_TEMP_FRAC;
            // Can radiation at the clamp temperature shed the convective flux?
            let q_rad_clamp = eps * STEFAN_BOLTZMANN * (t_clamp.powi(4) - t_amb_k.powi(4));
            if q_conv > q_rad_clamp && t >= t_clamp - 1.0 {
                // Pinned at the clamp: the excess flux ablates shield mass.
                let excess = q_conv - q_rad_clamp;
                let dm = (ABLATION_RATE * excess * 1.0e-6 * dt).min(p.shield_mass_kg);
                p.shield_mass_kg -= dm;
                rep.ablated_kg += dm;
                p.temperature_k = t_clamp;
            } else {
                p.temperature_k = t + (q_conv - q_rad) * dt / THERMAL_INERTIA;
            }
        } else {
            p.temperature_k = t + (q_conv - q_rad) * dt / THERMAL_INERTIA;
        }

        if p.temperature_k > max_t {
            let over = (p.temperature_k - max_t) / max_t;
            p.damage += DAMAGE_RATE * over * dt;
            if p.damage >= 1.0 {
                rep.destroyed.push(i);
            }
        }
        if p.temperature_k > rep.max_part_temp_k {
            rep.max_part_temp_k = p.temperature_k;
        }
    }
    rep
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A part NOT in the stock thermal table: defaults (maxTemp 2000 K,
    /// emissivity 0.8) apply — that is what makes the known-answer maths
    /// below exact.
    fn test_part(name: &'static str, mass_kg: f64) -> crate::vessel::Part {
        let def = crate::vessel::PartDef {
            name,
            mass_dry_kg: mass_kg,
            fuel_kg: 0.0,
            length_m: 1.0,
            radius_m: 0.5,
            engine: None,
            drag_cd: 0.5,
            drag_area_m2: 1.0,
            lift_area_m2: 0.0,
        };
        crate::vessel::part(def, None, None)
    }

    /// Known answer: constant flux must converge to the radiative
    /// equilibrium T = (q_c/(ε·σ) + T_amb⁴)^(1/4).
    #[test]
    fn radiative_equilibrium_known_answer() {
        let rho = 0.001;
        let v = 3000.0;
        let t_amb: f64 = 288.0;
        let q_c = K_CONV * rho * v * v * v;
        let eps = thermal::DEFAULT_EMISSIVITY;
        let t_eq = ((q_c / (eps * STEFAN_BOLTZMANN)) + t_amb.powi(4)).powf(0.25);

        let mut parts = vec![test_part("TestPart", 100.0)];
        // 120 s at 50 Hz: the near-equilibrium time constant is ~4 s.
        for _ in 0..6000 {
            step_thermal(&mut parts, rho, v, t_amb, 0.02);
        }
        let t = parts[0].temperature_k;
        let err = (t - t_eq).abs() / t_eq;
        assert!(
            err < 0.01,
            "T = {t:.1} K, equilibrium {t_eq:.1} K (err {err:.3})"
        );
        // ...and the equilibrium must sit below the default maxTemp, i.e. no damage.
        assert!(parts[0].damage == 0.0, "unexpected damage at equilibrium");
    }

    /// The convective term scales as v³: doubling airspeed octuples the
    /// initial heating rate (radiation is negligible at low T).
    #[test]
    fn convective_heating_scales_as_v_cubed() {
        let rho = 0.01;
        let mut a = vec![test_part("TestPart", 100.0)];
        let mut b = vec![test_part("TestPart", 100.0)];
        step_thermal(&mut a, rho, 1000.0, 288.0, 0.02);
        step_thermal(&mut b, rho, 2000.0, 288.0, 0.02);
        let dta = a[0].temperature_k - AMBIENT_K;
        let dtb = b[0].temperature_k - AMBIENT_K;
        let ratio = dtb / dta;
        assert!(
            (ratio - 8.0).abs() < 0.01,
            "dT ratio = {ratio:.4}, expected 8"
        );
    }

    /// Re-entry at 20 km (ρ ≈ 0.1, v ≈ 1700 m/s): an unshielded part burns
    /// up; a HeatShield1 pins its temperature and ablates instead.
    #[test]
    fn reentry_unshielded_burns_shielded_survives() {
        let rho = 0.1;
        let v = 1700.0;
        let t_amb = 250.0; // ~20 km air temperature

        // Unshielded: destroyed within 60 s.
        let mut bare = vec![test_part("TestPart", 100.0)];
        let mut destroyed_seen = false;
        for _ in 0..3000 {
            let rep = step_thermal(&mut bare, rho, v, t_amb, 0.02);
            if !rep.destroyed.is_empty() {
                destroyed_seen = true;
                break;
            }
        }
        assert!(destroyed_seen, "unshielded part survived re-entry");
        assert!(bare[0].temperature_k > thermal::DEFAULT_MAX_TEMP_K);

        // Shielded: HeatShield1 (real cfg maxTemp/emissivity from thermal.rs).
        let th = thermal::by_name("HeatShield1").expect("HeatShield1 in table");
        let mut shielded = vec![test_part("HeatShield1", 500.0)];
        assert!(
            shielded[0].shield_mass_kg > 0.0,
            "shield initialised with ablator"
        );
        let mut any_ablation = false;
        for _ in 0..3000 {
            let rep = step_thermal(&mut shielded, rho, v, t_amb, 0.02);
            assert!(rep.destroyed.is_empty(), "shielded part destroyed");
            if rep.ablated_kg > 0.0 {
                any_ablation = true;
            }
        }
        assert!(any_ablation, "shield never ablated");
        assert!(
            shielded[0].temperature_k <= th.max_temp_k + 1.0,
            "temperature {:.0} K above maxTemp {:.0} K",
            shielded[0].temperature_k,
            th.max_temp_k
        );
        assert!(shielded[0].shield_mass_kg < 250.0, "ablator never consumed");
    }

    /// When the ablator runs out the shield stops protecting: temperature
    /// breaks the clamp and damage accumulates → destruction.
    ///
    /// Uses a steeper entry (ρ 0.3, 2000 m/s) because HeatShield1's real
    /// stock maxTemp (3300 K) exceeds the radiative equilibrium (~2950 K)
    /// of the gentler 20 km case — there the shield survives depletion by
    /// design, which is itself correct KSP behaviour.
    #[test]
    fn shield_depletion_exposes_the_part() {
        let rho = 0.3;
        let v = 2000.0;
        let t_amb = 250.0;
        let mut shielded = vec![test_part("HeatShield1", 500.0)];
        let th = thermal::by_name("HeatShield1").unwrap();
        // 100 s: ablation consumes the 250 kg ablator in ~33 s, then the
        // exposed part burns through its 3300 K limit within seconds.
        let mut destroyed_seen = false;
        for _ in 0..5000 {
            let rep = step_thermal(&mut shielded, rho, v, t_amb, 0.02);
            if !rep.destroyed.is_empty() {
                destroyed_seen = true;
                break;
            }
        }
        assert!(destroyed_seen, "part survived shield depletion");
        assert_eq!(shielded[0].shield_mass_kg, 0.0);
        assert!(
            shielded[0].temperature_k > th.max_temp_k,
            "exposed part stayed under maxTemp"
        );
    }
}
