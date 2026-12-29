#!/usr/bin/env python3
"""Generate crates/nksp-sim/src/catalog.rs from game-data-index/parts.json.

The full stock parts catalog for the VAB (M3): every part KSP1's vehicle
builder lists, with the fields the editor and the sim need — category,
cost, tech node, dry mass, fuel capacities, engine spec, and the pod/
decoupler/parachute flags.

This is ADDITIVE to part_stats.rs (the 15 hand-picked template constants):
part_stats stays as-is; catalog.rs is the complete list the VAB browses.

Duplicates: some parts exist in both the base game and an expansion with
the same internal name; the first occurrence in parts.json order wins
(base-game copies load first).

Regenerate after any parts.json change:

    py tools/parse_gamedata.py game-data
    py tools/gen_catalog.py
"""
import json

PARTS_JSON = "game-data-index/parts.json"
OUT = "crates/nksp-sim/src/catalog.rs"

# Module names that mark a part's role (verified against the parsed index).
POD_MODULES = {"ModuleCommand", "ModuleCockpit"}
DECOUPLER_MODULES = {
    "ModuleDecouple",
    "ModuleDecoupler",
    "ModuleRadialDecoupler",
    "ModuleStackDecoupler",  # defensive; harmless if absent
}
CHUTE_MODULES = {"ModuleParachute"}
ENGINE_MODULES = ("ModuleEngines", "ModuleEnginesFX")


def engine_spec(part):
    """(thrust_n, sl_isp, vac_isp) from ModuleEngines[FX] + atmosphereCurve.

    atmosphereCurve convention (confirmed across 20+ stock engines):
    key 0 = vacuum Isp, key 1 = sea-level Isp.
    """
    for mod in ENGINE_MODULES:
        me = part["module_fields"].get(mod)
        if not me:
            continue
        thrust = me.get("maxThrust")
        if thrust is None:
            continue
        curve = None
        for b in me.get("_blocks", []):
            if b["type"] == "atmosphereCurve":
                curve = b["fields"].get("key")
                break
        vals = {}
        if curve:
            entries = curve if isinstance(curve, list) else [curve]
            for entry in entries:
                bits = str(entry).split()
                if len(bits) >= 2:
                    try:
                        vals[float(bits[0])] = float(bits[1])
                    except ValueError:
                        pass
        sl = vals.get(1.0)
        vac = vals.get(0.0)
        if sl is None or vac is None:
            continue
        return (float(thrust) * 1000.0, sl, vac)
    return None


def fuel_caps(part):
    """(LiquidFuel+Oxidizer kg, MonoPropellant kg) from maxAmount fields."""
    lf = ox = mono = 0.0
    for r in part.get("resources", []):
        name = r.get("name")
        try:
            amt = float(r.get("maxAmount") or 0)
        except (TypeError, ValueError):
            amt = 0.0
        if name == "LiquidFuel":
            lf += amt
        elif name == "Oxidizer":
            ox += amt
        elif name == "MonoPropellant":
            mono += amt
    return lf + ox, mono


def rust_str(s):
    return '"' + str(s).replace("\\", "\\\\").replace('"', '\\"') + '"'


def main():
    parts = json.load(open(PARTS_JSON, encoding="utf-8"))

    # The VAB lists parts with a category; dedupe by internal name
    # (first occurrence wins — base-game copies come first in file order).
    seen = {}
    for p in parts:
        if not p.get("category"):
            continue
        if p["name"] not in seen:
            seen[p["name"]] = p

    entries = []
    n_engines = n_pods = n_decouplers = n_chutes = 0
    for p in seen.values():
        mods = set(p.get("modules") or [])
        es = engine_spec(p)
        fuel, mono = fuel_caps(p)
        is_pod = bool(mods & POD_MODULES)
        is_dec = bool(mods & DECOUPLER_MODULES)
        is_chute = bool(mods & CHUTE_MODULES)
        n_engines += es is not None
        n_pods += is_pod
        n_decouplers += is_dec
        n_chutes += is_chute

        cost = float(p.get("cost") or 0.0)
        mass = float(p.get("mass") or 0.0) * 1000.0  # KSP cfg masses are tons; the field is kg.
        title = p.get("title") or p["name"]
        tech = p.get("tech") or ""

        eng = (
            f"Some(EngineSpec {{ thrust_n: {es[0]}, sl_isp_s: {es[1]}, "
            f"vac_isp_s: {es[2]} }})"
            if es
            else "None"
        )
        entries.append(
            f"    CatalogPart {{ name: {rust_str(p['name'])}, "
            f"title: {rust_str(title)}, category: {rust_str(p['category'])}, "
            f"tech: {rust_str(tech)}, cost: {cost}, mass_kg: {mass}, "
            f"fuel_kg: {fuel}, mono_kg: {mono}, engine: {eng}, "
            f"is_pod: {str(is_pod).lower()}, is_decoupler: {str(is_dec).lower()}, "
            f"is_chute: {str(is_chute).lower()} }},"
        )

    lines = [
        "//! The complete stock KSP1 parts catalog, generated from the stock",
        "//! GameData (game-data-index/parts.json) by tools/gen_catalog.py.",
        "//! Regenerate: py tools/parse_gamedata.py && py tools/gen_catalog.py",
        "//!",
        "//! This is the VAB's parts list (M3): every part KSP1's vehicle",
        "//! builder shows, with category/cost/tech/mass/fuel/engine data.",
        "//! Additive to part_stats.rs (the hand-picked template constants),",
        "//! which stays as-is.",
        "",
        "/// Engine characteristics from the part's ModuleEngines[FX] module",
        "/// (atmosphereCurve: key 0 = vacuum Isp, key 1 = sea-level Isp).",
        "#[derive(Clone, Copy, Debug)]",
        "pub struct EngineSpec {",
        "    pub thrust_n: f64,",
        "    pub sl_isp_s: f64,",
        "    pub vac_isp_s: f64,",
        "}",
        "",
        "/// One catalog part — the data-driven equivalent of a KSP part .cfg",
        "/// entry, limited to the fields the VAB and sim need.",
        "#[derive(Clone, Copy, Debug)]",
        "pub struct CatalogPart {",
        "    /// Internal part name (the catalog id; KSP's `part = <name>`).",
        "    pub name: &'static str,",
        "    /// Display title (KSP `title`, may be an #autoLOC key).",
        "    pub title: &'static str,",
        "    /// KSP category (Aero, FuelTank, Engine, Pods, ...).",
        "    pub category: &'static str,",
        "    /// Tech node required (\"\" = starting tech; \"Unresearcheable\"",
        "    /// = not in the tree).",
        "    pub tech: &'static str,",
        "    /// Purchase cost, funds.",
        "    pub cost: f64,",
        "    /// Dry mass, kg.",
        "    pub mass_kg: f64,",
        "    /// LiquidFuel + Oxidizer capacity, kg.",
        "    pub fuel_kg: f64,",
        "    /// MonoPropellant capacity, kg.",
        "    pub mono_kg: f64,",
        "    /// Engine spec, if the part is an engine.",
        "    pub engine: Option<EngineSpec>,",
        "    /// Manned/ probe command part (ModuleCommand/ModuleCockpit).",
        "    pub is_pod: bool,",
        "    /// Decoupler (ModuleDecouple family).",
        "    pub is_decoupler: bool,",
        "    /// Parachute (ModuleParachute).",
        "    pub is_chute: bool,",
        "}",
        "",
        f"/// Number of catalog entries.",
        f"pub const CATALOG_COUNT: usize = {len(entries)};",
        "",
        "/// The full catalog, in parts.json order (stable, reproducible).",
        f"pub const CATALOG: [CatalogPart; CATALOG_COUNT] = [",
    ]
    lines.extend(entries)
    lines.append("];")
    lines.append("")
    lines.append("/// Look up a catalog part by its internal name.")
    lines.append("pub fn by_name(name: &str) -> Option<&'static CatalogPart> {")
    lines.append("    CATALOG.iter().find(|p| p.name == name)")
    lines.append("}")
    lines.append("")
    # Tests travel with the generated file so regeneration keeps them.
    lines.extend(
        """#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_matches_the_generated_index() {
        // 506 deduped stock parts (base-game copies win over expansion
        // duplicates) — regenerated 2026-12-29 from the user's GameData.
        assert_eq!(CATALOG_COUNT, 506);
        assert_eq!(CATALOG.len(), CATALOG_COUNT);
    }

    #[test]
    fn spot_checks_against_the_template_constants() {
        // The catalog must agree with part_stats.rs (same source data).
        let mast = by_name("liquidEngineMainsail_v2").unwrap();
        let e = mast.engine.unwrap();
        assert_eq!(e.thrust_n, crate::part_stats::MAST.max_thrust_n);
        assert_eq!(e.sl_isp_s, crate::part_stats::MAST.sl_isp_s);
        assert_eq!(e.vac_isp_s, crate::part_stats::MAST.vac_isp_s);
        assert_eq!(mast.mass_kg, crate::part_stats::MAST.dry_mass_t * 1000.0);

        let wh = by_name("LiquidEngineRE-J10").unwrap();
        assert_eq!(
            wh.engine.unwrap().thrust_n,
            crate::part_stats::WOLFHOUND.max_thrust_n
        );
        let ch = by_name("LiquidEngineLV-T91").unwrap();
        assert_eq!(
            ch.engine.unwrap().thrust_n,
            crate::part_stats::CHEETAH.max_thrust_n
        );

        assert_eq!(
            by_name("Size3LargeTank").unwrap().fuel_kg,
            crate::part_stats::S3_14400.propellant_kg
        );
        assert_eq!(
            by_name("Size3MediumTank").unwrap().fuel_kg,
            crate::part_stats::S3_7200.propellant_kg
        );
        assert_eq!(
            by_name("Size3SmallTank").unwrap().fuel_kg,
            crate::part_stats::S3_3600.propellant_kg
        );
        assert_eq!(
            by_name("Rockomax32_BW").unwrap().fuel_kg,
            crate::part_stats::X200_32.propellant_kg
        );
        assert_eq!(
            by_name("Rockomax64_BW").unwrap().fuel_kg,
            crate::part_stats::JUMBO_64.propellant_kg
        );

        let pod = by_name("mk1pod_v2").unwrap();
        assert_eq!(pod.mass_kg, crate::part_stats::MK1_POD.dry_mass_t * 1000.0);
        assert!(pod.is_pod);
        assert!(by_name("Decoupler_1p5").unwrap().is_decoupler);
        assert!(by_name("parachuteSingle").unwrap().is_chute);
        assert_eq!(
            by_name("tailfin").unwrap().mass_kg,
            crate::part_stats::TAILFIN.dry_mass_t * 1000.0
        );
    }

    #[test]
    fn every_entry_is_well_formed() {
        for p in CATALOG.iter() {
            assert!(!p.name.is_empty());
            assert!(!p.category.is_empty());
            assert!(p.cost >= 0.0, "{} cost", p.name);
            assert!(p.mass_kg >= 0.0, "{} mass", p.name);
            assert!(p.fuel_kg >= 0.0, "{} fuel", p.name);
            assert!(p.mono_kg >= 0.0, "{} mono", p.name);
            if let Some(e) = p.engine {
                assert!(e.thrust_n > 0.0, "{} thrust", p.name);
                assert!(e.sl_isp_s > 0.0 && e.vac_isp_s > 0.0, "{} isp", p.name);
            }
        }
    }

    #[test]
    fn lookup_by_name() {
        assert!(by_name("liquidEngineMainsail_v2").is_some());
        assert!(by_name("definitely_not_a_part").is_none());
    }
}""".splitlines()
    )

    with open(OUT, "w", encoding="utf-8", newline="\n") as fh:
        fh.write("\n".join(lines) + "\n")

    print(f"wrote {OUT}")
    print(f"  entries:        {len(entries)}")
    print(f"  with engines:   {n_engines}")
    print(f"  pods:           {n_pods}")
    print(f"  decouplers:     {n_decouplers}")
    print(f"  parachutes:     {n_chutes}")


if __name__ == "__main__":
    main()