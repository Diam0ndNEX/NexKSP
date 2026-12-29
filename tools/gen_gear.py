"""Machine-generate crates/nksp-sim/src/gear.rs — stock landing-leg /
retractable-gear / wheel specs decoded 1:1 from the copied GameData cfgs.

Source of truth: game-data-index/parts.json (tools/parse_gamedata.py output)
— every part whose modules include `ModuleWheelBase`. Per part we keep the
values the M4 landing chunk needs:

  - wheelType            (ModuleWheelBase — LEG / FREE / FIXED)
  - impactTolerance      (ModuleWheelDamage)
  - stressTolerance      (ModuleWheelDamage)
  - maximumLoad          (ModuleWheelSuspension)
  - springRatio/damperRatio (ModuleWheelSuspension)
  - crashTolerance       (part-level cfg key — read from the raw cfg file
                          via the recorded path; KSP's per-part impact
                          threshold, the anchor for the landing model)

Run from the repo root after parse_gamedata.py:  py tools/gen_gear.py
"""
import json
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
PARTS_JSON = os.path.join(ROOT, "game-data-index", "parts.json")
GAMEDATA = os.path.join(ROOT, "game-data")
OUT = os.path.join(ROOT, "crates", "nksp-sim", "src", "gear.rs")


def f(val, default=0.0):
    try:
        return float(str(val).strip())
    except (TypeError, ValueError):
        return default


def crash_tolerance_from_cfg(rel_path):
    """Read the part-level `crashTolerance` from the raw cfg (parts.json
    does not carry it). The recorded path starts with `game-data/` (repo-
    root relative); fall back to a game-data-relative join otherwise.
    Returns None when the cfg omits the key (KSP then falls back to the
    engine default — landing.rs documents 8.0)."""
    if not rel_path:
        return None
    candidates = []
    if rel_path.startswith("game-data/"):
        candidates.append(os.path.join(ROOT, rel_path))
    candidates.append(os.path.join(GAMEDATA, rel_path))
    cfg_path = next((c for c in candidates if os.path.isfile(c)), None)
    if cfg_path is None:
        return None
    with open(cfg_path, encoding="utf-8-sig", errors="replace") as fh:
        text = fh.read()
    m = re.search(r"^\s*crashTolerance\s*=\s*([-+0-9.eE]+)", text, re.M)
    return float(m.group(1)) if m else None


def wheel_type_enum(wt):
    wt = (wt or "").strip().upper()
    return {"LEG": "Leg", "FREE": "Free", "FIXED": "Fixed"}.get(wt, "Other")


def main():
    with open(PARTS_JSON, encoding="utf-8") as fh:
        data = json.load(fh)
    parts = data["parts"] if isinstance(data, dict) and "parts" in data else data

    rows = []
    for p in parts:
        modules = p.get("modules") or []
        if "ModuleWheelBase" not in modules:
            continue
        mf = p.get("module_fields") or {}
        base = mf.get("ModuleWheelBase") or {}
        susp = mf.get("ModuleWheelSuspension") or {}
        dmg = mf.get("ModuleWheelDamage") or {}
        rows.append(
            {
                "name": p["name"],
                "wheel_type": wheel_type_enum(base.get("wheelType")),
                "impact_tolerance": f(dmg.get("impactTolerance")),
                "stress_tolerance": f(dmg.get("stressTolerance")),
                "max_load": f(susp.get("maximumLoad")),
                "spring_ratio": f(susp.get("springRatio")),
                "damper_ratio": f(susp.get("damperRatio")),
                "crash_tolerance": crash_tolerance_from_cfg(p.get("path")),
            }
        )

    rows.sort(key=lambda r: r["name"])

    lines = []
    a = lines.append
    a('//! Machine-generated from the stock GameData by `tools/gen_gear.py` —')
    a('//! do not hand-edit. Regenerate: `py tools/parse_gamedata.py game-data &&')
    a('//! py tools/gen_gear.py`.')
    a('//!')
    a('//! Stock landing-leg / retractable-gear / wheel specs (every part with a')
    a('//! `ModuleWheelBase`). The M4 landing chunk consumes the LEG entries; the')
    a('//! rest are kept for the future rover/wheel work. `crash_tolerance` is')
    a('//! None when the cfg omits `crashTolerance` (landing.rs then applies the')
    a('//! documented engine-default fallback).')
    a('')
    a('#[derive(Clone, Copy, Debug, PartialEq, Eq)]')
    a('pub enum WheelType {')
    a('    /// Fixed/telescoping landing leg (`wheelType = LEG`).')
    a('    Leg,')
    a('    /// Free-steering retractable gear (`wheelType = FREE`).')
    a('    Free,')
    a('    /// Fixed non-retracting gear (`wheelType = FIXED`).')
    a('    Fixed,')
    a('    /// Anything else (future wheel families).')
    a('    Other,')
    a('}')
    a('')
    a('/// One stock wheel-family part, decoded 1:1 from its cfg.')
    a('#[derive(Clone, Copy, Debug, PartialEq)]')
    a('pub struct GearSpec {')
    a("    pub name: &'static str,")
    a('    pub wheel_type: WheelType,')
    a('    /// ModuleWheelDamage.impactTolerance (units pending the')
    a('    /// ModuleWheelDamage.cs decompile — PC-only; see landing.rs).')
    a('    pub impact_tolerance: f64,')
    a('    /// ModuleWheelDamage.stressTolerance.')
    a('    pub stress_tolerance: f64,')
    a('    /// ModuleWheelSuspension.maximumLoad.')
    a('    pub max_load: f64,')
    a('    pub spring_ratio: f64,')
    a('    pub damper_ratio: f64,')
    a('    /// Part-level `crashTolerance` (m/s, KSP impact threshold);')
    a('    /// None = cfg omits it.')
    a('    pub crash_tolerance: Option<f64>,')
    a('}')
    a('')
    a(f'/// {len(rows)} stock wheel-family parts.')
    a('pub const GEARS: &[GearSpec] = &[')
    for r in rows:
        ct = "None" if r["crash_tolerance"] is None else f"Some({r['crash_tolerance']!r})"
        nm = r["name"]
        a('    GearSpec {')
        a(f'        name: "{nm}",')
        a(f'        wheel_type: WheelType::{r["wheel_type"]},')
        a(f'        impact_tolerance: {r["impact_tolerance"]!r},')
        a(f'        stress_tolerance: {r["stress_tolerance"]!r},')
        a(f'        max_load: {r["max_load"]!r},')
        a(f'        spring_ratio: {r["spring_ratio"]!r},')
        a(f'        damper_ratio: {r["damper_ratio"]!r},')
        a(f'        crash_tolerance: {ct},')
        a('    },')
    a('];')
    a('')
    a('/// Look up a stock wheel-family part by its cfg name.')
    a("pub fn by_name(name: &str) -> Option<&'static GearSpec> {")
    a('    GEARS.iter().find(|g| g.name == name)')
    a('}')
    a('')
    a('#[cfg(test)]')
    a('mod tests {')
    a('    use super::*;')
    a('')
    a('    #[test]')
    a(f'    fn gear_count_is_stable() {{')
    a(f'        assert_eq!(GEARS.len(), {len(rows)}, "stock wheel-family part count changed — rerun the generator on purpose");')
    a('    }')
    a('')
    a('    #[test]')
    a('    fn lt1_landing_struts_match_the_cfg() {')
    a('        let g = by_name("landingLeg1").expect("LT-1 present");')
    a('        assert_eq!(g.wheel_type, WheelType::Leg);')
    a('        assert_eq!(g.impact_tolerance, 150.0);')
    a('        assert_eq!(g.stress_tolerance, 99999999.0);')
    a('        assert_eq!(g.max_load, 20.0);')
    a('        assert_eq!(g.spring_ratio, 30.0);')
    a('        assert_eq!(g.damper_ratio, 2.2);')
    a('        assert_eq!(g.crash_tolerance, Some(12.0));')
    a('    }')
    a('')
    a('    #[test]')
    a('    fn retractable_gears_are_free_type_with_their_cfg_values() {')
    a('        // GearMedium.cfg carries the internal part name "GearSmall"')
    a('        // (Squad file-naming drift) — LY-35 Medium Landing Gear.')
    a('        let g = by_name("GearSmall").expect("LY-35 present");')
    a('        assert_eq!(g.wheel_type, WheelType::Free);')
    a('        assert_eq!(g.impact_tolerance, 3000.0);')
    a('        assert_eq!(g.stress_tolerance, 9000.0);')
    a('        assert_eq!(g.max_load, 30.0);')
    a('        assert_eq!(g.spring_ratio, 70.0);')
    a('        assert_eq!(g.damper_ratio, 7.0);')
    a('    }')
    a('')
    a('    #[test]')
    a('    fn every_leg_has_a_crash_tolerance() {')
    a('        for g in GEARS.iter().filter(|g| g.wheel_type == WheelType::Leg) {')
    a('            assert!(g.crash_tolerance.is_some(), "{} lost its crashTolerance", g.name);')
    a('        }')
    a('    }')
    a('}')
    a('')

    with open(OUT, "w", encoding="utf-8") as fh:
        fh.write("\n".join(lines))
    print(f"wrote {OUT}: {len(rows)} wheel-family parts")
    for r in rows:
        print(f"  {r['name']:<16} {r['wheel_type']:<6} impact={r['impact_tolerance']:<9} "
              f"stress={r['stress_tolerance']:<10} load={r['max_load']:<5} crash={r['crash_tolerance']}")


if __name__ == "__main__":
    sys.exit(main())