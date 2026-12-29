//! Stock KSP1 atmosphere model — ported 1:1 from the decompiled
//! `CelestialBody` (Assembly-CSharp.dll) and the serialized stock body data in
//! `KSP_x64_Data/sharedassets9.assets`. Machine-generated: `py tools/gen_atmo_rs.py`.
//!
//! Kerbin carries BOTH curves in the stock data:
//!   atmosphereUseTemperatureCurve = true, IsNormalized = false
//!   atmosphereUsePressureCurve    = true, IsNormalized = false
//! so `GetPressure`/`GetTemperature` evaluate the serialized `FloatCurve`s
//! (Unity `AnimationCurve`, ClampForever) at the altitude in metres — the
//! analytic lapse-rate branch is never taken on Kerbin. Density then follows
//! the ideal-gas chain `GetDensity(P, T) = P * 1000 * molarMass / (R * T)`.
//!
//! The Hermite evaluator below reproduces the game's own sea-level density
//! (atmDensityASL = 1.2249770558773228) to within 1e-6.

/// One serialized Unity keyframe. Serialized layout in the asset (28 bytes):
/// {f32 time, f32 value, f32 inSlope, f32 outSlope, i32 tangentMode,
///  f32 inWeight=1/3, f32 outWeight=1/3}; tangents drive the Hermite segment.
#[derive(Clone, Copy, Debug)]
pub struct Keyframe {
    pub t: f64,
    pub v: f64,
    pub in_slope: f64,
    pub out_slope: f64,
}

/// Everything `CelestialBody.GetPressure/GetTemperature/GetDensity` needs.
#[derive(Clone, Copy, Debug)]
pub struct AtmoSpec {
    pub name: &'static str,
    /// `atmosphereDepth` (m) — at/above this altitude P = T = 0.
    pub depth_m: f64,
    /// `atmosphereTemperatureSeaLevel` (K) — only used by the lapse-rate
    /// fallback branch and the derived constants; Kerbin uses the curve.
    pub t_sl_k: f64,
    /// `atmospherePressureSeaLevel` (kPa).
    pub p_sl_kpa: f64,
    /// `atmosphereMolarMass` (kg/mol).
    pub molar_mass: f64,
    /// `atmosphereAdiabaticIndex` (serialized 1.39999997615814 = f32 1.4).
    pub adiabatic_index: f64,
    /// `GeeASL` — surface gravity as a fraction of Kerbin's, used by the
    /// derived `atmosphereGasMassLapseRate` (Awake, decompiled l.285873).
    pub gee_asl: f64,
    pub temp_curve: &'static [Keyframe],
    pub press_curve: &'static [Keyframe],
}

/// Kerbin `atmosphereTemperatureCurve` — 9 keys, altitude (m) -> temperature (K).
pub const KERBIN_TEMP_CURVE: &[Keyframe] = &[
    Keyframe {
        t: 0.0,
        v: 288.1499938964844,
        in_slope: 0.0,
        out_slope: -0.008124999701976776,
    },
    Keyframe {
        t: 8815.2197265625,
        v: 216.64999389648438,
        in_slope: -0.008096967823803425,
        out_slope: 0.0,
    },
    Keyframe {
        t: 16050.3896484375,
        v: 216.64999389648438,
        in_slope: 0.0,
        out_slope: 0.0012421640567481518,
    },
    Keyframe {
        t: 25729.23046875,
        v: 228.64999389648438,
        in_slope: 0.0012374749640002847,
        out_slope: 0.00346492906101048,
    },
    Keyframe {
        t: 37879.44140625,
        v: 270.6499938964844,
        in_slope: 0.0034485498908907175,
        out_slope: 0.0,
    },
    Keyframe {
        t: 41129.23828125,
        v: 270.6499938964844,
        in_slope: 0.0,
        out_slope: -0.0034441889729350805,
    },
    Keyframe {
        t: 57440.12890625,
        v: 214.64999389648438,
        in_slope: -0.0034224248956888914,
        out_slope: -0.0024445890448987484,
    },
    Keyframe {
        t: 68797.8828125,
        v: 186.9459991455078,
        in_slope: -0.002433850895613432,
        out_slope: 0.0,
    },
    Keyframe {
        t: 70000.0,
        v: 186.9459991455078,
        in_slope: 0.0,
        out_slope: 0.0,
    },
];

/// Kerbin `atmospherePressureCurve` — 21 keys, altitude (m) -> pressure (kPa).
pub const KERBIN_PRESS_CURVE: &[Keyframe] = &[
    Keyframe {
        t: 0.0,
        v: 101.32499694824219,
        in_slope: 0.0,
        out_slope: -0.015016309916973114,
    },
    Keyframe {
        t: 1241.0250244140625,
        v: 84.02915954589844,
        in_slope: -0.012898460030555725,
        out_slope: -0.012898259796202183,
    },
    Keyframe {
        t: 2439.593017578125,
        v: 69.68138122558594,
        in_slope: -0.011078760027885437,
        out_slope: -0.011078589595854282,
    },
    Keyframe {
        t: 3597.110107421875,
        v: 57.78001022338867,
        in_slope: -0.009515482932329178,
        out_slope: -0.009515337646007538,
    },
    Keyframe {
        t: 4714.94189453125,
        v: 47.90861892700195,
        in_slope: -0.008172539994120598,
        out_slope: -0.0081724151968956,
    },
    Keyframe {
        t: 5794.4091796875,
        v: 39.72148132324219,
        in_slope: -0.007018920034170151,
        out_slope: -0.00701881293207407,
    },
    Keyframe {
        t: 6836.791015625,
        v: 32.93169021606445,
        in_slope: -0.006027969066053629,
        out_slope: -0.006027876865118742,
    },
    Keyframe {
        t: 7843.328125,
        v: 27.301090240478516,
        in_slope: -0.0051767779514193535,
        out_slope: -0.005176700185984373,
    },
    Keyframe {
        t: 8815.2197265625,
        v: 22.63205909729004,
        in_slope: -0.004445661790668964,
        out_slope: -0.004445577971637249,
    },
    Keyframe {
        t: 10786.419921875,
        v: 15.368399620056152,
        in_slope: -0.0030165279749780893,
        out_slope: -0.0030164599884301424,
    },
    Keyframe {
        t: 12101.400390625,
        v: 11.873129844665527,
        in_slope: -0.0023292729165405035,
        out_slope: -0.002329220063984394,
    },
    Keyframe {
        t: 13417.0498046875,
        v: 9.172798156738281,
        in_slope: -0.0017985940212383866,
        out_slope: -0.0017985539743676782,
    },
    Keyframe {
        t: 16678.470703125,
        v: 4.842260837554932,
        in_slope: -0.0009448537020944059,
        out_slope: -0.0009448318742215633,
    },
    Keyframe {
        t: 21143.099609375,
        v: 2.0500969886779785,
        in_slope: -0.00038940951344557106,
        out_slope: -0.0003894004912581295,
    },
    Keyframe {
        t: 26977.919921875,
        v: 0.690592885017395,
        in_slope: -0.0001252564979949966,
        out_slope: -0.00012525339843705297,
    },
    Keyframe {
        t: 33593.8203125,
        v: 0.2201734036207199,
        in_slope: -3.626877878559753e-05,
        out_slope: -3.626788020483218e-05,
    },
    Keyframe {
        t: 42081.87109375,
        v: 0.05768468976020813,
        in_slope: -9.063159268407617e-06,
        out_slope: -9.062974640983157e-06,
    },
    Keyframe {
        t: 49312.12890625,
        v: 0.01753794029355049,
        in_slope: -3.029397021236946e-06,
        out_slope: -3.02933494822355e-06,
    },
    Keyframe {
        t: 56669.94921875,
        v: 0.004591824021190405,
        in_slope: -8.827174724501674e-07,
        out_slope: -8.826996236166451e-07,
    },
    Keyframe {
        t: 62300.83984375,
        v: 0.0014970720512792468,
        in_slope: -3.0770908665544994e-07,
        out_slope: -3.077030896747601e-07,
    },
    Keyframe {
        t: 70000.0,
        v: 0.0,
        in_slope: 0.0,
        out_slope: 0.0,
    },
];

/// Decoded stock Kerbin atmosphere (sharedassets9.assets @ 551_991_848).
pub const KERBIN_ATMO: AtmoSpec = AtmoSpec {
    name: "Kerbin",
    depth_m: 70000.0,
    t_sl_k: 287.0,
    p_sl_kpa: 101.324996948242,
    molar_mass: 0.0289644002914429,
    adiabatic_index: 1.39999997615814,
    gee_asl: 1.0003416049313476,
    temp_curve: KERBIN_TEMP_CURVE,
    press_curve: KERBIN_PRESS_CURVE,
};

/// `CelestialBody.Awake()` derived constants (decompiled l.285872-285873):
/// lapse = T_SL / depth; gasMassLapse = GeeASL * g0 * M / (R * lapse).
pub fn lapse_rate(spec: &AtmoSpec) -> f64 {
    spec.t_sl_k / spec.depth_m
}

pub fn gas_mass_lapse_rate(spec: &AtmoSpec) -> f64 {
    spec.gee_asl * crate::G0 * spec.molar_mass / (8.31447 * lapse_rate(spec))
}

/// Unity `AnimationCurve.Evaluate` with ClampForever: cubic Hermite through
/// the keyframes (left segment tangent = left key's outSlope, right = right
/// key's inSlope), clamped outside [first.t, last.t].
fn eval_curve(keys: &[Keyframe], x: f64) -> f64 {
    if keys.is_empty() {
        return 0.0;
    }
    let n = keys.len();
    if x <= keys[0].t {
        return keys[0].v;
    }
    if x >= keys[n - 1].t {
        return keys[n - 1].v;
    }
    for i in 0..n - 1 {
        let (k0, k1) = (keys[i], keys[i + 1]);
        if x >= k0.t && x <= k1.t {
            let h = k1.t - k0.t;
            let s = (x - k0.t) / h;
            let s2 = s * s;
            let s3 = s2 * s;
            return (2.0 * s3 - 3.0 * s2 + 1.0) * k0.v
                + (s3 - 2.0 * s2 + s) * h * k0.out_slope
                + (-2.0 * s3 + 3.0 * s2) * k1.v
                + (s3 - s2) * h * k1.in_slope;
        }
    }
    keys[n - 1].v
}

/// `CelestialBody.GetPressure(altitude)` — kilopascals (decompiled l.285922).
/// Zero at/above `atmosphereDepth`; otherwise the pressure curve evaluated
/// at the altitude (IsNormalized = false on stock Kerbin).
pub fn pressure_kpa(spec: &AtmoSpec, alt_m: f64) -> f64 {
    if alt_m >= spec.depth_m {
        0.0
    } else {
        eval_curve(spec.press_curve, alt_m)
    }
}

/// `CelestialBody.GetPressureAtm(altitude)` (decompiled l.285984):
/// kPa * 0.009869232667160128 (= 1 / 101.325).
pub fn pressure_atm(spec: &AtmoSpec, alt_m: f64) -> f64 {
    pressure_kpa(spec, alt_m) * 0.009869232667160128
}

/// `CelestialBody.GetTemperature(altitude)` — kelvin (decompiled l.285987).
pub fn temperature_k(spec: &AtmoSpec, alt_m: f64) -> f64 {
    if alt_m >= spec.depth_m {
        0.0
    } else {
        eval_curve(spec.temp_curve, alt_m)
    }
}

/// `CelestialBody.GetDensity(P_kpa, T)` — kg/m^3 (decompiled l.286035).
pub fn density_from_pt(spec: &AtmoSpec, p_kpa: f64, t_k: f64) -> f64 {
    if p_kpa <= 0.0 || t_k <= 0.0 {
        0.0
    } else {
        p_kpa * 1000.0 * spec.molar_mass / (8.31447 * t_k)
    }
}

/// Full stock chain: `GetDensity(GetPressure(alt), GetTemperature(alt))`.
pub fn density(spec: &AtmoSpec, alt_m: f64) -> f64 {
    density_from_pt(spec, pressure_kpa(spec, alt_m), temperature_k(spec, alt_m))
}

/// `Awake()`: atmDensityASL = GetDensity(GetPressure(0), GetTemperature(0))
/// (decompiled l.285875) — the game's own sea-level density value.
pub fn sea_level_density(spec: &AtmoSpec) -> f64 {
    density_from_pt(spec, pressure_kpa(spec, 0.0), temperature_k(spec, 0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sea_level_matches_the_game_decoded_atmsl_density() {
        // The serialized blob's derived atmDensityASL (computed in Awake from
        // the curve values at alt 0: P = 101.325 kPa, T = 288.15 K). The game
        // evaluates the f32 curves in float arithmetic; this f64 chain from
        // the same f32-exact key values differs in the 9th digit — hence 1e-8.
        let rho = sea_level_density(&KERBIN_ATMO);
        assert!((rho - 1.2249770558773228).abs() < 1e-8, "rho0 = {rho}");
        assert!((pressure_kpa(&KERBIN_ATMO, 0.0) - 101.325).abs() < 1e-3);
        // f32-quantized key: f32(288.15) = 288.149993896484375, so the
        // deviation from the decimal literal is ~6e-6 — 1e-4 covers it.
        assert!((temperature_k(&KERBIN_ATMO, 0.0) - 288.15).abs() < 1e-4);
    }

    #[test]
    fn atmosphere_is_monotonic_and_vacuum_above_the_depth() {
        let mut prev = f64::MAX;
        let mut alt = 0.0;
        while alt < KERBIN_ATMO.depth_m {
            let rho = density(&KERBIN_ATMO, alt);
            assert!(rho <= prev + 1e-9, "rho rose at {alt}: {rho} > {prev}");
            prev = rho;
            alt += 500.0;
        }
        assert_eq!(pressure_kpa(&KERBIN_ATMO, KERBIN_ATMO.depth_m), 0.0);
        assert_eq!(temperature_k(&KERBIN_ATMO, KERBIN_ATMO.depth_m), 0.0);
        assert_eq!(density(&KERBIN_ATMO, KERBIN_ATMO.depth_m), 0.0);
        assert_eq!(pressure_atm(&KERBIN_ATMO, KERBIN_ATMO.depth_m + 1.0), 0.0);
    }

    #[test]
    fn curves_hit_their_keyframes_exactly() {
        for k in KERBIN_PRESS_CURVE {
            if k.t < KERBIN_ATMO.depth_m {
                assert!((pressure_kpa(&KERBIN_ATMO, k.t) - k.v).abs() < 1e-9);
            }
        }
        for k in KERBIN_TEMP_CURVE {
            if k.t < KERBIN_ATMO.depth_m {
                assert!((temperature_k(&KERBIN_ATMO, k.t) - k.v).abs() < 1e-9);
            }
        }
        // ClampForever below the first key.
        assert_eq!(pressure_kpa(&KERBIN_ATMO, -5000.0), KERBIN_PRESS_CURVE[0].v);
        assert_eq!(temperature_k(&KERBIN_ATMO, -5000.0), KERBIN_TEMP_CURVE[0].v);
    }

    #[test]
    fn derived_awake_constants_match_the_decoded_values() {
        // atmosphereGasMassLapseRate = GeeASL * g0 * M / (R * T_SL / depth)
        assert!((gas_mass_lapse_rate(&KERBIN_ATMO) - 8.33518256315239).abs() < 1e-6);
        // atmosphereTemperatureLapseRate = 287 / 70000
        assert!((lapse_rate(&KERBIN_ATMO) - 0.0041).abs() < 1e-12);
    }

    #[test]
    fn pressure_at_sea_level_is_one_atm() {
        // Engine Isp curves are evaluated in atm: stock sea level = 1.0 atm
        // (the pressure maximum — the curves' 3-atm key is unreachable).
        let p = pressure_atm(&KERBIN_ATMO, 0.0);
        assert!((p - 1.0).abs() < 1e-6, "p_atm(0) = {p}");
    }
}
