//! VAB (M3): building vessels from the stock parts catalog.
//!
//! The KSP Vehicle Assembly Builder takes a parts list and produces a
//! staged vessel. This module is the headless domain logic behind it:
//! catalog lookup, KSP-faithful stage assignment, and the build summary
//! (the VAB's mass/cost/TWR panel). The Bevy UI lands on top of this.
//!
//! # Staging model (verified against the user's KSP1 install)
//!
//! KSP numbers stages with `Part.inverseStage`, written to `.craft` files
//! as `istg`. Ground truth from the install's own craft files:
//! - `Ariane 5.craft`: Mainsail + MassiveBooster SRBs at istg=3 (they
//!   fire at liftoff — the FIRST spacebar press), radial booster
//!   decouplers + separation motors at 2 (booster separation), fairing
//!   at 1, Poodle + core decoupler at 0 (upper stage, fires LAST).
//! - `Bug-E Buggy.craft`: every non-staging part at istg=-1; the single
//!   decoupler at 0.
//!
//! So: stages are 0-based, **-1 = passive** (the part never fires), and
//! **higher numbers fire earlier** — the first press fires the
//! highest-numbered stage, stage 0 fires last. NexKSP's internal
//! `burn_stage`/`drop_stage` are 1-based press numbers (stage 1 = first
//! press); `build_vessel` converts between the two.
//!
//! Separation semantics (matching the tested `template_rocket_orbital`
//! staging): a decoupler drops at its own stage's press; every other
//! part drops when the nearest DECOUPLER ABOVE it fires (the separation
//! plane is at the decoupler — everything below falls, everything above
//! is released). Engines ignite at their own stage's press.
//!
//! # Geometry
//!
//! `PartDef` length/radius/drag are not in the catalog (they live in the
//! part `.mu` meshes + node configs — the art stage). `dimensions_for`
//! reproduces the template's tuned values for the ten E5 parts exactly
//! and falls back to documented per-category approximations for the
//! rest; .mu extraction replaces the whole table later.

use std::fmt;

use crate::catalog::{self, CatalogPart};
use crate::vessel::{EngineDef, PartDef, Vessel};

/// KSP `inverseStage` value for a part that never fires (tanks, struts,
/// pods, ...). Verified against Bug-E Buggy.craft / Ariane 5.craft.
pub const PASSIVE: i32 = -1;

/// One part in a VAB build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VabPartSpec {
    /// Internal catalog name (KSP's `part = <name>` id).
    pub name: &'static str,
    /// KSP `inverseStage`: [`PASSIVE`] (-1) = never fires; 0+ = stage
    /// group, higher numbers fire earlier (see module docs).
    pub stage: i32,
}

/// Build failure: unknown part name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VabError(pub String);

impl fmt::Display for VabError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "vab: {}", self.0)
    }
}

impl std::error::Error for VabError {}

/// Part geometry: (length_m, radius_m, drag_cd, drag_area_m2).
///
/// The ten template parts reproduce `template_rocket_orbital` exactly;
/// everything else gets documented per-category approximations until the
/// .mu mesh extraction (art stage) supplies real bounds.
fn dimensions_for(cp: &CatalogPart) -> (f64, f64, f64, f64) {
    let pi = std::f64::consts::PI;
    if let Some(t) = match cp.name {
        "liquidEngineMainsail_v2" => Some((1.6, 0.55, 0.8, pi * 0.55 * 0.55)),
        "LiquidEngineRE-J10" => Some((1.6, 0.55, 0.8, pi * 0.55 * 0.55)),
        "LiquidEngineLV-T91" => Some((1.2, 0.45, 0.8, pi * 0.45 * 0.45)),
        "Size3LargeTank" => Some((6.0, 1.875, 0.5, pi * 1.875 * 1.875)),
        "Size3MediumTank" => Some((3.0, 1.875, 0.5, pi * 1.875 * 1.875)),
        "Size3SmallTank" => Some((3.0, 1.125, 0.5, pi * 1.125 * 1.125)),
        "Decoupler_1p5" => Some((0.2, 1.875, 0.5, pi * 1.875 * 1.875)),
        "tailfin" => Some((1.0, 0.6, 1.0, 2.0)),
        "mk1pod_v2" => Some((1.0, 0.6, 0.8, 1.13)),
        "parachuteSingle" => Some((0.8, 0.6, 0.8, 0.66)),
        _ => None,
    } {
        return t;
    }
    // Per-category approximations (documented deviation; replaced by .mu
    // bounds in the art stage). Tank length scales with capacity at the
    // S3 family's rate (2400 kg/m), clamped.
    match cp.category {
        "Engine" => (1.2, 0.5, 0.8, pi * 0.5 * 0.5),
        "FuelTank" => {
            let l = (cp.fuel_kg / 2400.0).clamp(0.5, 12.0);
            let r = 0.625;
            (l, r, 0.5, pi * r * r)
        }
        "Coupling" => (0.2, 0.625, 0.5, pi * 0.625 * 0.625),
        "Pods" => (1.0, 0.6, 0.8, 1.13),
        "Utility" => (0.5, 0.5, 0.8, pi * 0.5 * 0.5),
        "Aero" => (0.5, 0.5, 1.0, 1.0),
        _ => (0.5, 0.5, 0.8, pi * 0.5 * 0.5),
    }
}

/// Phase 1 #4: wing reference area, m² — name-based (documented
/// approximation; stock derives lift from the .mu mesh, and the art
/// stage will replace this table with real bounds). Any part whose
/// title contains "Wing" lifts; the table sizes the stock families.
fn lift_area_for(cp: &CatalogPart) -> f64 {
    match cp.name {
        "airlinerMainWing" => 30.0,
        "deltaWing" => 10.0,
        "delta_small" => 4.0,
        _ => {
            let t = cp.title.to_lowercase();
            if t.contains("wing") {
                // Winglets and connectors are small; everything else
                // (structural/swept wings) gets a generic planform.
                if t.contains("winglet") || t.contains("connector") {
                    1.5
                } else {
                    6.0
                }
            } else {
                0.0
            }
        }
    }
}

/// Build a vessel from catalog parts.
///
/// `specs` is in **VAB placement order: root (top) first**, then each
/// part attached below the previous one — exactly how the KSP VAB builds
/// (place the pod, then attach downward). The returned [`Vessel`] holds
/// parts bottom-to-top, like [`template_rocket_orbital`].
///
/// Tanks start full; engines are unlit; `next_stage` starts at 1.
pub fn build_vessel(vessel_name: &str, specs: &[VabPartSpec]) -> Result<Vessel, VabError> {
    // Resolve catalog parts (fail before mutating anything).
    let mut resolved: Vec<(&'static CatalogPart, i32)> = Vec::with_capacity(specs.len());
    for (i, s) in specs.iter().enumerate() {
        let cp = catalog::by_name(s.name)
            .ok_or_else(|| VabError(format!("specs[{i}]: unknown part '{}'", s.name)))?;
        resolved.push((cp, s.stage));
    }

    // KSP stage -> press number. Stages come from the staging modules
    // (engines ignite, decouplers separate); distinct values, sorted
    // descending — the highest KSP stage is press 1. (Chute stages do
    // not create presses in M3: chute deployment is M4; assign chutes
    // to existing stages or keep them passive.)
    let mut stages: Vec<i32> = resolved
        .iter()
        .filter(|(cp, st)| *st >= 0 && (cp.engine.is_some() || cp.is_decoupler))
        .map(|(_, st)| *st)
        .collect();
    stages.sort_unstable();
    stages.dedup();
    let press_of = |ksp: i32| -> Option<u32> {
        stages
            .iter()
            .position(|&s| s == ksp)
            .map(|idx| (stages.len() - idx) as u32)
    };

    // Placement order is top-first; Vessel.parts is bottom-to-top.
    resolved.reverse();
    let n = resolved.len();

    // For each bottom-to-top index, the press at which the nearest
    // DECOUPLER above it fires (None = nothing above separates it).
    // Reverse scan: at index i, `above` is the nearest decoupler above;
    // then part i itself may become the "nearest above" for lower parts.
    let mut next_deco_press: Vec<Option<u32>> = vec![None; n];
    let mut above: Option<u32> = None;
    for i in (0..n).rev() {
        next_deco_press[i] = above;
        let (cp, st) = resolved[i];
        if cp.is_decoupler && st >= 0 {
            above = press_of(st);
        }
    }

    let mut parts = Vec::with_capacity(n);
    for (i, (cp, st)) in resolved.iter().enumerate() {
        let (length, radius, cd, area) = dimensions_for(cp);
        let def = PartDef {
            // KSP's display title; fall back to the internal name.
            name: if cp.title.is_empty() {
                cp.name
            } else {
                cp.title
            },
            mass_dry_kg: cp.mass_kg,
            fuel_kg: cp.fuel_kg,
            length_m: length,
            radius_m: radius,
            engine: cp.engine.map(|e| EngineDef {
                thrust_n: e.thrust_n,
                isp_s: e.sl_isp_s,
                vac_isp_s: e.vac_isp_s,
                air_breathing: e.air_breathing,
            }),
            drag_cd: cd,
            drag_area_m2: area,
            lift_area_m2: lift_area_for(cp),
        };

        // Staging (KSP inverseStage -> internal 1-based press numbers).
        let burns = *st >= 0 && cp.engine.is_some();
        let burn_stage = if burns { press_of(*st) } else { None };
        let drop_stage = if *st >= 0 && cp.is_decoupler {
            // The decoupler drops at its own stage's press.
            press_of(*st)
        } else {
            // Everything else drops when the nearest decoupler above fires.
            next_deco_press[i]
        };

        parts.push(crate::vessel::part(def, drop_stage, burn_stage));
    }

    Ok(Vessel::new(vessel_name, parts))
}

/// The VAB's build summary: what KSP's editor panel shows (part count,
/// mass, cost, fuel, stage count, liftoff TWR).
#[derive(Clone, Copy, Debug)]
pub struct BuildSummary {
    pub part_count: usize,
    pub total_mass_kg: f64,
    pub total_cost: f64,
    pub total_fuel_kg: f64,
    /// Number of spacebar presses the staging plan uses.
    pub stage_presses: usize,
    /// Liftoff thrust-to-weight ratio (all engines, KSP's VAB figure).
    pub liftoff_twr: f64,
}

/// Summarize a build. `specs` must be the same list passed to
/// [`build_vessel`] (cost is not stored on parts — KSP computes it from
/// the catalog at build time).
pub fn summarize(specs: &[VabPartSpec], vessel: &Vessel) -> BuildSummary {
    let total_cost: f64 = specs
        .iter()
        .filter_map(|s| catalog::by_name(s.name))
        .map(|cp| cp.cost)
        .sum();
    let total_thrust: f64 = specs
        .iter()
        .filter_map(|s| catalog::by_name(s.name))
        .filter_map(|cp| cp.engine.map(|e| e.thrust_n))
        .sum();
    let total_mass: f64 = vessel
        .parts
        .iter()
        .map(|p| p.def.mass_dry_kg + p.fuel_kg)
        .sum();
    let mut stages: Vec<i32> = specs
        .iter()
        .filter_map(|s| {
            catalog::by_name(s.name).and_then(|cp| {
                (s.stage >= 0 && (cp.engine.is_some() || cp.is_decoupler)).then_some(s.stage)
            })
        })
        .collect();
    stages.sort_unstable();
    stages.dedup();
    BuildSummary {
        part_count: vessel.parts.len(),
        total_mass_kg: total_mass,
        total_cost,
        total_fuel_kg: vessel.parts.iter().map(|p| p.fuel_kg).sum(),
        stage_presses: stages.len(),
        liftoff_twr: if total_mass > 0.0 {
            total_thrust / (total_mass * crate::G0)
        } else {
            0.0
        },
    }
}

// ---------------------------------------------------------------------------
// M5 chunk 2: tech gating for the VAB part list.
// ---------------------------------------------------------------------------

/// Stock KSP: the VAB shows only parts whose `TechRequired` node is
/// unlocked. Catalog `tech` values:
/// - `""` — no TechRequired in the cfg (the 5 Prebuilt EVA/flag parts
///   and any parsed-without-field entry): available from the start.
/// - `"start"` — explicitly gated on the root node: available from the
///   start (11 stock parts).
/// - a node id — available once that node is unlocked.
/// - `"Unresearcheable"` — the PotatoComet/PotatoRoid marker: never in
///   the tree, so never available via research (documented; the exact
///   career/sandbox treatment is PC-decompile-gated).
pub fn part_unlocked(cp: &CatalogPart, state: &crate::tech::TechState) -> bool {
    match cp.tech {
        "" | "start" => true,
        "Unresearcheable" => false,
        t => state.is_unlocked(t),
    }
}

/// The VAB's part list: catalog parts whose tech is unlocked, in
/// catalog order (the UI filters/sorts as it likes).
pub fn unlocked_parts(state: &crate::tech::TechState) -> Vec<&'static CatalogPart> {
    catalog::CATALOG
        .iter()
        .filter(|cp| part_unlocked(cp, state))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tech::TechState;
    use crate::vessel::template_rocket_orbital;

    /// The E5 Mun stack from [`template_rocket_orbital`], rebuilt from
    /// the catalog in VAB placement order (root/top first) with KSP's
    /// 0-based inverseStage values (higher fires earlier):
    /// - press 1 (KSP 3): Mainsail ignition;
    /// - press 2 (KSP 2): first-stage separation + Wolfhound cluster;
    /// - press 3 (KSP 1): second separation + Wolfhound;
    /// - press 4 (KSP 0): third separation + Cheetah.
    ///
    /// The template models the Wolfhound cluster as ONE doubled part;
    /// the VAB builds it as two separate parts (same total mass/thrust,
    /// one extra part).
    fn e5_specs() -> Vec<VabPartSpec> {
        let s = |name, stage| VabPartSpec { name, stage };
        vec![
            s("mk1pod_v2", PASSIVE), // top
            s("parachuteSingle", PASSIVE),
            s("Size3SmallTank", PASSIVE),  // Cheetah stage tank
            s("LiquidEngineLV-T91", 0),    // Cheetah: press 4
            s("Decoupler_1p5", 0),         // decoupler_3: press 4
            s("Size3MediumTank", PASSIVE), // Wolfhound stage tank
            s("LiquidEngineRE-J10", 1),    // Wolfhound: press 3
            s("Decoupler_1p5", 1),         // decoupler_2: press 3
            s("Size3LargeTank", PASSIVE),  // tank_2
            s("LiquidEngineRE-J10", 2),    // cluster Wolfhound A: press 2
            s("LiquidEngineRE-J10", 2),    // cluster Wolfhound B: press 2
            s("Decoupler_1p5", 2),         // decoupler_1: press 2
            s("Size3LargeTank", PASSIVE),  // tank_1
            s("tailfin", PASSIVE),
            s("liquidEngineMainsail_v2", 3), // Mainsail: press 1
        ]
    }

    #[test]
    fn e5_from_catalog_matches_the_template() {
        let specs = e5_specs();
        let v = build_vessel("Nex-VAB", &specs).unwrap();
        let t = template_rocket_orbital("template");

        // 15 parts (the template's clustered Wolfhound is one doubled
        // part; the VAB places two).
        assert_eq!(v.parts.len(), 15);
        assert_eq!(t.parts.len(), 14);

        // Bottom-to-top order (the template's cluster is two parts here,
        // shifting the top section by one): Mainsail, fin, tank, dec,
        // WH, WH, tank, dec, WH, tank, dec, Cheetah, S3-3600, chute, pod.
        let names: Vec<&str> = v.parts.iter().map(|p| p.def.name).collect();
        assert!(names[0].contains("Mainsail"), "{:?}", names[0]);
        assert!(names[1].contains("Tail Fin"));
        assert!(names[2].contains("S3-14400"));
        assert!(names[3].contains("TD-18"));
        assert!(names[4].contains("Wolfhound"));
        assert!(names[5].contains("Wolfhound"));
        assert!(names[11].contains("Cheetah"), "{:?}", names[11]);
        assert!(names[12].contains("S3-3600"), "{:?}", names[12]);
        assert!(names[13].contains("Mk16"), "{:?}", names[13]);
        assert!(names[14].contains("Mk1 Command Pod"), "{:?}", names[14]);

        // Totals match the template exactly (same source data; cluster
        // mass/thrust split across two parts).
        let mass = |vs: &Vessel| vs.parts.iter().map(|p| p.def.mass_dry_kg).sum::<f64>();
        let fuel = |vs: &Vessel| vs.parts.iter().map(|p| p.fuel_kg).sum::<f64>();
        let thrust = |vs: &Vessel| {
            vs.parts
                .iter()
                .filter_map(|p| p.def.engine.as_ref())
                .map(|e| e.thrust_n)
                .sum::<f64>()
        };
        assert!(
            (mass(&v) - mass(&t)).abs() < 1e-9,
            "{} vs {}",
            mass(&v),
            mass(&t)
        );
        assert!((fuel(&v) - fuel(&t)).abs() < 1e-9);
        assert!((thrust(&v) - thrust(&t)).abs() < 1e-9);
        assert_eq!(fuel(&v), 39_600.0); // 2x14400 + 7200 + 3600

        // Staging: identical (burn, drop) semantics to the template.
        // Mainsail burns at press 1; both Wolfhounds burn at 2; the
        // upper Wolfhound burns at 3; Cheetah burns at 4. Decouplers
        // drop at their own presses (2, 3, 4); everything below a
        // decoupler drops when it fires; the top section never drops.
        let stage_of = |name_frag: &str| -> Vec<(Option<u32>, Option<u32>)> {
            v.parts
                .iter()
                .filter(|p| p.def.name.contains(name_frag))
                .map(|p| (p.burn_stage, p.drop_stage))
                .collect()
        };
        assert_eq!(stage_of("Mainsail"), vec![(Some(1), Some(2))]);
        assert_eq!(
            stage_of("Wolfhound"),
            vec![(Some(2), Some(3)), (Some(2), Some(3)), (Some(3), Some(4))]
        );
        assert_eq!(stage_of("Cheetah"), vec![(Some(4), None)]);
        assert_eq!(
            stage_of("TD-18"),
            vec![(None, Some(2)), (None, Some(3)), (None, Some(4))]
        );
        // Passive parts: tank_1/fin drop at the first decoupler's press;
        // the top section (S3-3600, chute, pod) never drops.
        assert_eq!(
            v.parts
                .iter()
                .filter(|p| p.def.name.contains("S3-14400"))
                .map(|p| p.drop_stage)
                .collect::<Vec<_>>(),
            vec![Some(2), Some(3)]
        );
        assert_eq!(v.parts[1].drop_stage, Some(2)); // fin
        assert_eq!(v.parts[9].drop_stage, Some(4)); // S3-7200 (dec3 above)
        assert_eq!(v.parts[10].drop_stage, Some(4)); // decoupler_3 (own press)
        assert_eq!(v.parts[11].drop_stage, None); // Cheetah: nothing above
        assert_eq!(v.parts[12].drop_stage, None); // S3-3600
        assert_eq!(v.parts[13].drop_stage, None); // chute
        assert_eq!(v.parts[14].drop_stage, None); // pod
        assert_eq!(v.next_stage, 1);
        assert!(v.parts.iter().all(|p| !p.ignited));
    }

    #[test]
    fn summary_matches_the_catalog() {
        let specs = e5_specs();
        let v = build_vessel("Nex-VAB", &specs).unwrap();
        let sum = summarize(&specs, &v);
        assert_eq!(sum.part_count, 15);
        assert_eq!(sum.stage_presses, 4);
        // Cost: straight from the catalog.
        let expected_cost: f64 = specs
            .iter()
            .map(|s| catalog::by_name(s.name).unwrap().cost)
            .sum();
        assert!((sum.total_cost - expected_cost).abs() < 1e-9);
        assert!(
            (sum.total_mass_kg
                - v.parts
                    .iter()
                    .map(|p| p.def.mass_dry_kg + p.fuel_kg)
                    .sum::<f64>())
            .abs()
                < 1e-9
        );
        // E5 lifts off with TWR well above 1.
        assert!(sum.liftoff_twr > 1.2, "twr = {}", sum.liftoff_twr);
    }

    #[test]
    fn passive_top_section_never_drops() {
        // No decouplers: nothing separates; every part is passive.
        let specs = vec![
            VabPartSpec {
                name: "mk1pod_v2",
                stage: PASSIVE,
            },
            VabPartSpec {
                name: "parachuteSingle",
                stage: PASSIVE,
            },
            VabPartSpec {
                name: "Size3SmallTank",
                stage: PASSIVE,
            },
        ];
        let v = build_vessel("Nex-SOLID", &specs).unwrap();
        assert_eq!(v.parts.len(), 3);
        assert!(
            v.parts
                .iter()
                .all(|p| p.burn_stage.is_none() && p.drop_stage.is_none())
        );
        // The small tank carries its fuel full.
        assert!(v.parts.iter().any(|p| p.fuel_kg == 3600.0));
    }

    #[test]
    fn unknown_part_is_an_error() {
        let specs = vec![VabPartSpec {
            name: "notAPart",
            stage: PASSIVE,
        }];
        let err = build_vessel("Nex-BAD", &specs).unwrap_err();
        assert!(err.to_string().contains("notAPart"), "{err}");
    }

    #[test]
    fn ksp_stage_direction_is_higher_fires_first() {
        // Two engine stages: KSP 5 (fires first -> internal 1) and KSP 2
        // (fires second -> internal 2). A gap (no stage 3/4) must not
        // shift the numbering: only DISTINCT stages create presses.
        let specs = vec![
            VabPartSpec {
                name: "mk1pod_v2",
                stage: PASSIVE,
            },
            VabPartSpec {
                name: "LiquidEngineLV-T91",
                stage: 2,
            },
            VabPartSpec {
                name: "liquidEngineMainsail_v2",
                stage: 5,
            },
        ];
        let v = build_vessel("Nex-GAP", &specs).unwrap();
        let mainsail = v
            .parts
            .iter()
            .find(|p| p.def.name.contains("Mainsail"))
            .unwrap();
        let cheetah = v
            .parts
            .iter()
            .find(|p| p.def.name.contains("Cheetah"))
            .unwrap();
        assert_eq!(mainsail.burn_stage, Some(1)); // KSP 5 = first press
        assert_eq!(cheetah.burn_stage, Some(2)); // KSP 2 = second press
    }

    #[test]
    fn tech_gating_ships_start_parts_and_hides_the_rest() {
        let st = TechState::new();
        // Start-gated parts are available from the beginning.
        let mk1 = catalog::by_name("mk1pod").unwrap();
        assert!(part_unlocked(mk1, &st), "mk1pod is TechRequired = start");
        assert_eq!(mk1.tech, "start");
        // Gated parts are not.
        let tank = catalog::by_name("fuelTankSmallFlat").unwrap();
        assert_eq!(tank.tech, "basicRocketry");
        assert!(!part_unlocked(tank, &st));
        // The potato marker is never research-available.
        let potato = catalog::by_name("PotatoRoid").unwrap();
        assert_eq!(potato.tech, "Unresearcheable");
        assert!(!part_unlocked(potato, &st));
        // unlocked_parts agrees with part_unlocked over the whole catalog.
        let list = unlocked_parts(&st);
        assert_eq!(
            list.len(),
            catalog::CATALOG
                .iter()
                .filter(|cp| part_unlocked(cp, &st))
                .count()
        );
        assert!(list.iter().any(|cp| cp.name == "mk1pod"));
        assert!(!list.iter().any(|cp| cp.name == "fuelTankSmallFlat"));
    }

    #[test]
    fn research_widens_the_vab_part_list() {
        use crate::science::ScienceStore;
        let mut st = TechState::new();
        let mut store = ScienceStore::new();
        store.points = 1000.0;
        // basicRocketry unlocks fuelTankSmallFlat (stock: it hangs off
        // basicRocketry in the tree).
        assert!(
            !unlocked_parts(&st)
                .iter()
                .any(|cp| cp.name == "fuelTankSmallFlat")
        );
        st.research("basicRocketry", &mut store).unwrap();
        assert!(
            unlocked_parts(&st)
                .iter()
                .any(|cp| cp.name == "fuelTankSmallFlat")
        );
        // engineering101 unlocks the Decoupler_1 tier (all-parents or
        // any-parent rule aside, its only parent chain reaches start).
        st.research("engineering101", &mut store).unwrap();
        let dec = catalog::by_name("Decoupler_1").unwrap();
        assert_eq!(dec.tech, "engineering101");
        assert!(part_unlocked(dec, &st));
    }
}
