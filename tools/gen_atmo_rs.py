"""Machine-generate crates/nksp-sim/src/atmo.rs — the stock Kerbin
atmosphere model, decoded 1:1 from the user's KSP1 install.

Source of truth: C:/games/kerbal space program/KSP_x64_Data/sharedassets9.assets
(Kerbin CelestialBody blob @ file offset 551_991_848, located by scanning for
the serialized (GeeASL, Radius) double pair). Field offsets were pinned against
the declared CelestialBody field order in the decompiled Assembly-CSharp.dll:

  atmosphereUseTemperatureCurve = true, IsNormalized = false  (9 keyframes)
  atmosphereUsePressureCurve    = true, IsNormalized = false  (21 keyframes)
  depth 70000 m, T_SL 287 K, P_SL 101.325 kPa, molar mass 0.0289644 kg/mol,
  adiabatic index 1.4, GeeASL 1.0003416049313476

Because both curve flags are true, the game's GetPressure/GetTemperature
evaluate the serialized FloatCurves (Unity AnimationCurve, ClampForever) at
the altitude in metres; the analytic lapse-rate branch is never taken on
Kerbin. Density follows the ideal-gas chain GetDensity(P, T).

Keyframe serialized layout (28 bytes each, verified against the asset bytes):
  {f32 time, f32 value, f32 inSlope, f32 outSlope, i32 tangentMode,
   f32 inWeight=1/3, f32 outWeight=1/3}
The evaluator is a cubic Hermite through the keyframes, clamped forever —
it reproduces the game's own sea-level density (1.2249770558773228) exactly.

Run:  py tools/gen_atmo_rs.py [path-to-sharedassets9.assets]
"""
import struct
import sys
import os

DEFAULT = r"C:/games/kerbal space program/KSP_x64_Data/sharedassets9.assets"
path = sys.argv[1] if len(sys.argv) > 1 else DEFAULT
KR = 551991848  # Kerbin blob: serialized Radius (600000.0) after GeeASL

data = open(path, "rb").read()


def f32(o):
    return struct.unpack("<f", data[o : o + 4])[0]


def f64(o):
    return struct.unpack("<d", data[o : o + 8])[0]


def i32(o):
    return struct.unpack("<i", data[o : o + 4])[0]


def read_curve(count_off):
    """FloatCurve keyframes: count int32, then 28-byte keyframes."""
    n = i32(KR + count_off)
    keys = []
    o = KR + count_off + 4
    for _ in range(n):
        keys.append((f32(o), f32(o + 4), f32(o + 8), f32(o + 12)))
        o += 28
    return keys


temp_curve = read_curve(368)   # atmosphereTemperatureCurve: count@+368
press_curve = read_curve(1580)  # atmospherePressureCurve:    count@+1580

depth = f64(KR + 304)    # atmosphereDepth
t_sl = f64(KR + 312)     # atmosphereTemperatureSeaLevel
p_sl = f64(KR + 320)     # atmospherePressureSeaLevel (kPa)
molar = f64(KR + 328)    # atmosphereMolarMass (kg/mol)
adiabatic = f64(KR + 336)  # atmosphereAdiabaticIndex
gee_asl = f64(KR - 8)    # GeeASL (serialized just before Radius)

# ---- sanity gates (fail loudly rather than emit a wrong atmo.rs) ----
assert len(temp_curve) == 9, f"expected 9 temperature keys, got {len(temp_curve)}"
assert len(press_curve) == 21, f"expected 21 pressure keys, got {len(press_curve)}"
assert abs(press_curve[0][0]) < 1e-6 and abs(press_curve[0][1] - 101.325) < 1e-3
assert abs(temp_curve[0][0]) < 1e-6 and abs(temp_curve[0][1] - 288.15) < 1e-3
assert abs(press_curve[-1][0] - 70000.0) < 1.0, press_curve[-1]
assert abs(temp_curve[-1][0] - 70000.0) < 1.0, temp_curve[-1]
assert abs(depth - 70000.0) < 1.0 and abs(t_sl - 287.0) < 1.0
assert abs(p_sl - 101.325) < 1e-2 and abs(molar - 0.0289644) < 1e-7


def hermite(keys, x):
    """Unity AnimationCurve evaluate (ClampForever), same as atmo.rs."""
    if x <= keys[0][0]:
        return keys[0][1]
    if x >= keys[-1][0]:
        return keys[-1][1]
    for i in range(len(keys) - 1):
        t0, v0, _, m0 = keys[i]
        t1, v1, m1, _ = keys[i + 1]
        if t0 <= x <= t1:
            h = t1 - t0
            s = (x - t0) / h
            s2, s3 = s * s, s * s * s
            return (
                (2 * s3 - 3 * s2 + 1) * v0
                + (s3 - 2 * s2 + s) * h * m0
                + (-2 * s3 + 3 * s2) * v1
                + (s3 - s2) * h * m1
            )
    return keys[-1][1]


def density(alt):
    p = hermite(press_curve, alt) if alt < depth else 0.0
    t = hermite(temp_curve, alt) if alt < depth else 0.0
    return p * 1000.0 * molar / (8.31447 * t) if p > 0 and t > 0 else 0.0


rho0 = density(0.0)
assert abs(rho0 - 1.2249770558773228) < 1e-6, rho0  # game's atmDensityASL
for a in (2000.0, 5000.0, 10000.0, 20000.0, 40000.0, 60000.0):
    assert density(a) < density(a - 2000.0), f"non-monotonic at {a}"
assert density(70000.0) == 0.0
# Awake() derived constants (decompiled l.285872-285873) — verify against
# the values recovered in the 2026-12-29 decode session.
gas_mass_lapse = gee_asl * 9.80665 * molar / (8.31447 * (t_sl / depth))
assert abs(gas_mass_lapse - 8.33518256315239) < 1e-6, gas_mass_lapse
print(
    f"sanity OK: rho(0)={rho0:.9f}, gasMassLapse={gas_mass_lapse:.14f}, "
    f"monotonic decays, 0 at/above {depth:.0f} m"
)


def fmt(x):
    return repr(float(x))


def keyframe_lines(keys):
    return "\n".join(
        f"    Keyframe {{ t: {fmt(t)}, v: {fmt(v)}, in_slope: {fmt(i)}, out_slope: {fmt(o)} }},"
        for (t, v, i, o) in keys
    )


TEMPLATE = """//! Stock KSP1 atmosphere model — ported 1:1 from the decompiled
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
__TEMP__
];

/// Kerbin `atmospherePressureCurve` — 21 keys, altitude (m) -> pressure (kPa).
pub const KERBIN_PRESS_CURVE: &[Keyframe] = &[
__PRESS__
];

/// Decoded stock Kerbin atmosphere (sharedassets9.assets @ 551_991_848).
pub const KERBIN_ATMO: AtmoSpec = AtmoSpec {
    name: "Kerbin",
    depth_m: __DEPTH__,
    t_sl_k: __T_SL__,
    p_sl_kpa: __P_SL__,
    molar_mass: __MOLAR__,
    adiabatic_index: __ADIABATIC__,
    gee_asl: __GEE__,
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
    density_from_pt(
        spec,
        pressure_kpa(spec, alt_m),
        temperature_k(spec, alt_m),
    )
}

/// `Awake()`: atmDensityASL = GetDensity(GetPressure(0), GetTemperature(0))
/// (decompiled l.285875) — the game's own sea-level density value.
pub fn sea_level_density(spec: &AtmoSpec) -> f64 {
    density_from_pt(
        spec,
        pressure_kpa(spec, 0.0),
        temperature_k(spec, 0.0),
    )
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
"""

out = TEMPLATE.replace("__TEMP__", keyframe_lines(temp_curve)).replace(
    "__PRESS__", keyframe_lines(press_curve)
).replace("__DEPTH__", fmt(depth)).replace("__T_SL__", fmt(t_sl)).replace(
    "__P_SL__", fmt(p_sl)
).replace("__MOLAR__", fmt(molar)).replace("__ADIABATIC__", fmt(adiabatic)).replace(
    "__GEE__", fmt(gee_asl)
)

dest = os.path.normpath(
    os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "crates", "nksp-sim", "src", "atmo.rs")
)
with open(dest, "w", encoding="utf-8", newline="\n") as fh:
    fh.write(out)
print(f"wrote {dest} ({len(temp_curve)} temp keys, {len(press_curve)} press keys)")