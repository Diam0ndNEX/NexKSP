#!/usr/bin/env python3
"""Generate crates/nksp-sim/src/part_stats.rs from game-data-index/parts.json.

The 1:1 clone must use the stock KSP1 part numbers, not wiki approximations.
This reads the parsed GameData index and emits Rust constants for the parts
the simulation templates use. Regenerate after any parts.json change:

    py tools/parse_gamedata.py game-data
    py tools/gen_part_stats.py
"""
import json
import os

PARTS_JSON = "game-data-index/parts.json"
OUT = "crates/nksp-sim/src/part_stats.rs"

# (rust const name, part name in GameData, what it is)
STACK = [
    ("MK1_POD", "mk1pod_v2", "Mk1 Command Pod"),
    ("RELIANT", "liquidEngine_v2", 'LV-T30 "Reliant"'),
    ("SKIPPER", "engineLargeSkipper_v2", 'RE-I5 "Skipper"'),
    ("POODLE", "liquidEngine2-2_v2", 'RE-L10 "Poodle"'),
    ("MAST", "liquidEngineMainsail_v2", 'RE-M3 "Mainsail"'),
    ("WOLFHOUND", "LiquidEngineRE-J10", 'RE-J10 "Wolfhound"'),
    ("CHEETAH", "LiquidEngineLV-T91", 'LV-T91 "Cheetah"'),
    ("X200_32", "Rockomax32_BW", "Rockomax X200-32"),
    ("JUMBO_64", "Rockomax64_BW", "Rockomax Jumbo-64"),
    ("S3_14400", "Size3LargeTank", "Kerbodyne S3-14400 Fuel Tank"),
    ("S3_7200", "Size3MediumTank", "Kerbodyne S3-7200 Fuel Tank"),
    ("S3_3600", "Size3SmallTank", "Kerbodyne S3-3600 Fuel Tank"),
    ("TD18", "Decoupler_1p5", "TD-18 Decoupler"),
    ("MK16", "parachuteSingle", "Mk16 Parachute"),
    ("TAILFIN", "tailfin", "Tail Fin"),
]


def isp_from_curve(part):
    """atmosphereCurve keys: key 0 = vacuum Isp, key 1 = sea-level Isp
    (empirically confirmed across 20+ stock engines)."""
    me = part["module_fields"].get("ModuleEngines") or part["module_fields"].get(
        "ModuleEnginesFX"
    )
    if not me:
        return None
    curve = None
    for b in me.get("_blocks", []):
        if b["type"] == "atmosphereCurve":
            curve = b["fields"].get("key")
            break
    if not curve:
        return None
    vals = {}
    for entry in curve if isinstance(curve, list) else [curve]:
        bits = entry.split()
        if len(bits) == 2:
            vals[float(bits[0])] = float(bits[1])
    vac = vals.get(0.0)
    sl = vals.get(1.0)
    return (sl, vac)


def rust_str(s):
    return '"' + s.replace("\\", "\\\\").replace('"', '\\"') + '"'


def main():
    parts = json.load(open(PARTS_JSON, encoding="utf-8"))
    by_name = {}
    for p in parts:
        by_name.setdefault(p["name"], p)

    lines = [
        "//! Real KSP1 part statistics, generated from the stock GameData",
        "//! (game-data-index/parts.json) by tools/gen_part_stats.py.",
        "//! Regenerate: py tools/parse_gamedata.py && py tools/gen_part_stats.py",
        "",
        "#[derive(Clone, Copy, Debug)]",
        "pub struct EngineStats {",
        '    pub name: &\'static str,',
        "    pub dry_mass_t: f64,",
        "    pub max_thrust_n: f64,",
        "    pub sl_isp_s: f64,",
        "    pub vac_isp_s: f64,",
        "}",
        "",
        "#[derive(Clone, Copy, Debug)]",
        "pub struct TankStats {",
        '    pub name: &\'static str,',
        "    pub dry_mass_t: f64,",
        "    pub propellant_kg: f64,",
        "}",
        "",
        "#[derive(Clone, Copy, Debug)]",
        "pub struct PodStats {",
        '    pub name: &\'static str,',
        "    pub dry_mass_t: f64,",
        "}",
        "",
    ]

    for const, part_name, label in STACK:
        p = by_name.get(part_name)
        if p is None:
            print(f"WARN: part {part_name} not found")
            continue
        mass = float(p["mass"] or 0.0)
        if part_name in ("mk1pod_v2",):
            lines.append(
                f"pub const {const}: PodStats = PodStats {{ name: {rust_str(label)}, dry_mass_t: {mass} }};"
            )
        elif isp_from_curve(p):
            me = p["module_fields"].get("ModuleEngines") or p["module_fields"].get(
                "ModuleEnginesFX"
            )
            thrust_n = float(me.get("maxThrust")) * 1000.0
            sl, vac = isp_from_curve(p)
            lines.append(
                f"pub const {const}: EngineStats = EngineStats {{ name: {rust_str(label)}, "
                f"dry_mass_t: {mass}, max_thrust_n: {thrust_n}, "
                f"sl_isp_s: {sl}, vac_isp_s: {vac} }};"
            )
        else:
            lf = ox = 0.0
            for r in p["resources"]:
                amt = float(r.get("amount", 0) or 0)
                if r.get("name") == "LiquidFuel":
                    lf = amt
                elif r.get("name") == "Oxidizer":
                    ox = amt
            lines.append(
                f"pub const {const}: TankStats = TankStats {{ name: {rust_str(label)}, "
                f"dry_mass_t: {mass}, propellant_kg: {lf + ox} }};"
            )
        print(f"  {const} <- {part_name} ({label})")

    with open(OUT, "w", encoding="utf-8", newline="\n") as fh:
        fh.write("\n".join(lines) + "\n")
    print(f"wrote {OUT}")


if __name__ == "__main__":
    main()