//! Vessel model: part definitions, instances, staging, and cached aggregates.
//!
//! M1 scope: rigid-body vessel, parts stacked bottom-to-top along the body
//! axis. Per-part joints/flex arrive with the VAB milestone (M3).
//!
//! Since the 1:1 scope switch (2026-12-29) the demo templates are built from
//! real stock KSP1 parts: masses, thrust and Isp come from `part_stats`
//! (generated from the user's GameData by tools/gen_part_stats.py). Part
//! geometry (length/radius/drag) is still approximate — exact values come
//! with the .mu model extraction in the art stage.

use crate::part_stats;

/// Static definition of a part — the data-driven equivalent of a KSP part `.cfg`.
#[derive(Clone, Debug)]
pub struct PartDef {
    /// Display name.
    pub name: &'static str,
    /// Dry (empty) mass, kg.
    pub mass_dry_kg: f64,
    /// Fuel capacity, kg (0 = no fuel).
    pub fuel_kg: f64,
    /// Length along the body axis, m. Parts stack end-to-end.
    pub length_m: f64,
    /// Radius, m (rendering + drag cross-section reference).
    pub radius_m: f64,
    /// Engine spec, if this part is an engine.
    pub engine: Option<EngineDef>,
    /// Drag coefficient.
    pub drag_cd: f64,
    /// Drag cross-section area, m².
    pub drag_area_m2: f64,
    /// Phase 1 #4: wing reference (planform) area, m² — 0 for
    /// non-wing parts. Lift = ½ρv²·CL(α)·A perpendicular to the
    /// velocity (see flight.rs `wing_lift_n`).
    pub lift_area_m2: f64,
}

/// Engine characteristics from the stock GameData (see part_stats).
///
/// KSP engine model (M2 approximation, to be verified against the
/// decompiled Assembly-CSharp): thrust is `maxThrust` at every altitude;
/// specific impulse varies with atmospheric pressure along the part's
/// `atmosphereCurve` (key 0 = vacuum Isp, key 1 = sea-level Isp — the
/// convention confirmed empirically across 20+ stock engines). The linear
/// SL↔vacuum interpolation below is the faithful 2-point stand-in for the
/// full curve until the exact evaluation code is recovered.
#[derive(Clone, Debug)]
pub struct EngineDef {
    /// Maximum thrust, N (KSP `maxThrust`, kN→N). Constant with altitude.
    pub thrust_n: f64,
    /// Sea-level specific impulse, s (atmosphereCurve key 1).
    pub isp_s: f64,
    /// Vacuum specific impulse, s (atmosphereCurve key 0).
    pub vac_isp_s: f64,
    /// Phase 1 #4: air-breathing (jet) engine — thrust scales with
    /// the local atmosphere (stock R.A.P.I.E.R jet mode); rockets
    /// are false.
    pub air_breathing: bool,
}

/// Runtime instance of a part.
#[derive(Clone, Debug)]
pub struct Part {
    pub def: PartDef,
    /// Current fuel, kg.
    pub fuel_kg: f64,
    /// Engine is lit (and has fuel).
    pub ignited: bool,
    /// Stage whose activation drops this part (decoupler action).
    pub drop_stage: Option<u32>,
    /// Stage whose activation ignites this engine.
    /// Engines stay attached until their own `drop_stage`.
    pub burn_stage: Option<u32>,
    /// Current temperature, K (M4 heating model; starts at ambient).
    pub temperature_k: f64,
    /// Damage accumulated above the part's stock `maxTemp`; >= 1 destroys it.
    pub damage: f64,
    /// Remaining heat-shield ablator mass, kg (0 for non-shields).
    pub shield_mass_kg: f64,
    /// Stock parachute state; `None` = unarmed (or not a chute) — chutes
    /// arm at runtime when their stage activates below the deploy
    /// altitude (`parachutes::step_parachutes`).
    pub chute_state: Option<crate::parachutes::ChuteState>,
    /// Stock leg/gear deployment state; `None` for non-wheel-family
    /// parts (`landing::step_legs` advances the transients).
    pub leg_state: Option<crate::landing::LegState>,
}

impl Part {
    /// Total mass (dry + fuel), kg.
    pub fn mass_kg(&self) -> f64 {
        self.def.mass_dry_kg + self.fuel_kg
    }
}

/// A vessel: ordered list of attached parts plus staging state.
#[derive(Clone, Debug)]
pub struct Vessel {
    pub name: String,
    /// KSP-style vessel id (32 hex chars), generated at creation and
    /// persisted across saves (KSP's `pid` field).
    pub pid: String,
    /// Parts, bottom-to-top along the body axis.
    pub parts: Vec<Part>,
    /// Next stage to fire (KSP-style: stage 1 fires first).
    pub next_stage: u32,
    /// Current throttle command, 0..=1.
    pub throttle: f64,
    /// Ambient air density / sea-level density (1.0 = sea level, 0.0 =
    /// vacuum or airless body). Set each tick by `flight::step`; drives
    /// the SL↔vacuum Isp interpolation in `consume_fuel`.
    pub atm_ratio: f64,
    /// KSP `landed`: the vessel rests on the surface (M4 landing chunk;
    /// liftoff when engine thrust exceeds local weight).
    pub landed: bool,
    /// KSP `splashed`: the vessel rests in water (recovery is a future
    /// M4 chunk).
    pub splashed: bool,
    /// The vessel was destroyed by an impact explosion (per-part
    /// heating destruction does not set this).
    pub destroyed: bool,
}

impl Vessel {
    pub fn new(name: &str, parts: Vec<Part>) -> Self {
        Self {
            name: name.to_string(),
            pid: crate::save::new_pid(),
            parts,
            next_stage: 1,
            throttle: 1.0,
            atm_ratio: 1.0,
            landed: false,
            splashed: false,
            destroyed: false,
        }
    }

    /// Total mass, kg.
    pub fn mass_kg(&self) -> f64 {
        self.parts.iter().map(Part::mass_kg).sum()
    }

    /// (height-above-base, mass) for every part, bottom-to-top.
    fn part_heights(&self) -> Vec<(f64, f64)> {
        let mut y = 0.0;
        self.parts
            .iter()
            .map(|p| {
                let c = y + p.def.length_m / 2.0;
                y += p.def.length_m;
                (c, p.mass_kg())
            })
            .collect()
    }

    /// Height of the center of mass above the vessel base, m.
    pub fn com_y(&self) -> f64 {
        let m = self.mass_kg();
        if m <= 0.0 {
            return 0.0;
        }
        self.part_heights()
            .iter()
            .map(|&(c, mi)| c * mi)
            .sum::<f64>()
            / m
    }

    /// Pitch moment of inertia about the center of mass, kg·m².
    pub fn inertia_pitch(&self) -> f64 {
        let com = self.com_y();
        self.part_heights()
            .iter()
            .map(|&(c, mi)| mi * (c - com) * (c - com))
            .sum()
    }

    /// Total drag coefficient-area (Σ Cd·A), m².
    pub fn cda(&self) -> f64 {
        self.parts
            .iter()
            .map(|p| {
                // A deployed chute replaces the part's own drag (KSP's
                // ModuleDragModifier cubes override the part drag cube).
                if let Some(state) = p.chute_state {
                    match state {
                        crate::parachutes::ChuteState::SemiDeployed
                        | crate::parachutes::ChuteState::FullyDeployed => {
                            if let Some(spec) = crate::thermal::chute_by_name(&p.def.name) {
                                return crate::parachutes::chute_cda(spec, state);
                            }
                        }
                        _ => {}
                    }
                }
                p.def.drag_cd * p.def.drag_area_m2
            })
            .sum()
    }

    /// Height of the center of pressure (drag-area-weighted), m.
    /// Stable flight requires CoP aft of (below) CoM.
    pub fn cop_y(&self) -> f64 {
        let a = self.cda();
        if a <= 0.0 {
            return self.com_y();
        }
        let mut y = 0.0;
        let mut num = 0.0;
        for p in &self.parts {
            let c = y + p.def.length_m / 2.0;
            y += p.def.length_m;
            num += p.def.drag_cd * p.def.drag_area_m2 * c;
        }
        num / a
    }

    /// Total thrust of lit engines at full throttle, N.
    pub fn thrust_n(&self) -> f64 {
        self.parts
            .iter()
            .filter(|p| p.ignited)
            .filter_map(|p| p.def.engine.as_ref())
            // Phase 1 #4: air-breathing engines breathe the local
            // atmosphere — their thrust scales with the pressure
            // ratio (stock R.A.P.I.E.R jet mode); rockets are
            // atmosphere-independent.
            .map(|e| {
                if e.air_breathing {
                    e.thrust_n * self.atm_ratio
                } else {
                    e.thrust_n
                }
            })
            .sum()
    }

    /// True while any lit engine exists (used for autopilot staging logic).
    pub fn has_thrust(&self) -> bool {
        self.thrust_n() > 0.0
    }

    /// True while an engine is actually producing thrust (lit AND throttle
    /// above zero). Used by the rails mode machine: a vessel only leaves
    /// physics flight when no engine is pushing it.
    pub fn thrusting(&self) -> bool {
        self.thrust_n() > 0.0 && self.throttle > 0.0
    }

    /// Fire the next stage: drop parts assigned to it, ignite its engines,
    /// advance the stage counter. Returns the stage that fired.
    pub fn fire_stage(&mut self) -> u32 {
        let s = self.next_stage;
        self.parts.retain(|p| p.drop_stage != Some(s));
        for p in self.parts.iter_mut() {
            if p.burn_stage == Some(s) {
                p.ignited = true;
            }
        }
        self.next_stage += 1;
        s
    }

    /// Total fuel carried by any part, kg.
    pub fn total_fuel(&self) -> f64 {
        self.parts.iter().map(|p| p.fuel_kg).sum()
    }

    /// Burn fuel for lit engines at the current throttle; flame out when the
    /// vessel runs dry. Engines draw from the vessel fuel pool bottom-to-top
    /// (KSP feed priority: tanks feed through the stack). Returns kg consumed.
    pub fn consume_fuel(&mut self, dt: f64) -> f64 {
        let g0 = crate::G0;
        // Demand from every lit engine at the current throttle. Isp is
        // interpolated SL↔vacuum by the ambient density ratio (see
        // EngineDef); airless bodies carry atm_ratio = 0 → vacuum Isp.
        let mut demand_kg = 0.0;
        for p in self.parts.iter() {
            if !p.ignited {
                continue;
            }
            if let Some(e) = p.def.engine.as_ref() {
                let isp = e.vac_isp_s + (e.isp_s - e.vac_isp_s) * self.atm_ratio;
                demand_kg += e.thrust_n * self.throttle / (isp * g0) * dt;
            }
        }
        if demand_kg <= 0.0 {
            return 0.0;
        }
        // Draw from tanks, bottom-to-top.
        let mut used = 0.0;
        for p in self.parts.iter_mut() {
            if used >= demand_kg {
                break;
            }
            if p.fuel_kg <= 0.0 {
                continue;
            }
            let burn = (demand_kg - used).min(p.fuel_kg);
            p.fuel_kg -= burn;
            used += burn;
        }
        // Flameout: vessel dry -> every lit engine dies.
        if self.total_fuel() <= 1e-9 {
            for p in self.parts.iter_mut() {
                if p.ignited && p.def.engine.is_some() {
                    p.ignited = false;
                }
            }
        }
        used
    }
}

/// Build a part instance from a definition.
pub fn part(def: PartDef, drop_stage: Option<u32>, burn_stage: Option<u32>) -> Part {
    let fuel_kg = def.fuel_kg;
    let is_shield = crate::thermal::by_name(&def.name).map_or(false, |t| t.is_heat_shield);
    // Heat shields carry ablator: half the dry mass (documented
    // approximation — the real ablator fraction lives in the decompiled
    // Part code / material configs, which are PC-only).
    let shield_mass_kg = if is_shield {
        def.mass_dry_kg * 0.5
    } else {
        0.0
    };
    let chute_state = None; // chutes arm at runtime (parachutes::step_parachutes)
    let leg_state = if crate::gear::by_name(&def.name).is_some() {
        Some(crate::landing::LegState::Retracted)
    } else {
        None
    };
    Part {
        def,
        fuel_kg,
        ignited: false,
        drop_stage,
        burn_stage,
        temperature_k: crate::heating::AMBIENT_K,
        damage: 0.0,
        shield_mass_kg,
        chute_state,
        leg_state,
    }
}

/// Engine PartDef from generated stock stats. Geometry is approximate
/// (exact values with the .mu extraction); drag follows the part class.
fn engine_part(
    name: &'static str,
    s: part_stats::EngineStats,
    length_m: f64,
    radius_m: f64,
) -> PartDef {
    PartDef {
        name,
        mass_dry_kg: s.dry_mass_t * 1000.0,
        fuel_kg: 0.0,
        length_m,
        radius_m,
        engine: Some(EngineDef {
            thrust_n: s.max_thrust_n,
            isp_s: s.sl_isp_s,
            vac_isp_s: s.vac_isp_s,
            air_breathing: false,
        }),
        drag_cd: 0.8,
        drag_area_m2: std::f64::consts::PI * radius_m * radius_m,
        lift_area_m2: 0.0,
    }
}

/// Tank PartDef from generated stock stats. Geometry is approximate;
/// radius drives the drag cross-section (Size3 tanks are 3.75 m class).
fn tank_part(
    name: &'static str,
    s: part_stats::TankStats,
    length_m: f64,
    radius_m: f64,
) -> PartDef {
    PartDef {
        name,
        mass_dry_kg: s.dry_mass_t * 1000.0,
        fuel_kg: s.propellant_kg,
        length_m,
        radius_m,
        engine: None,
        drag_cd: 0.5,
        drag_area_m2: std::f64::consts::PI * radius_m * radius_m,
        lift_area_m2: 0.0,
    }
}

/// M2 orbital demo launcher — real stock KSP1 parts (stats from
/// game-data-index/parts.json via part_stats). Selected by a staged-Δv +
/// per-stage-TWR optimizer over the real part catalog; re-tuned after the
/// atmosphere port (the decoded stock atmosphere is 1.4-2.5x denser than
/// the old exponential at 5-40 km, which costs the ascent ~150-200 m/s
/// of margin — measured: the old 3-stage E5 had 428 m/s available for
/// circularization against ~584 m/s required).
///
/// - stage 1: RE-M3 "Mainsail" + Kerbodyne S3-14400 + Tail Fin + TD-18;
/// - stage 2: 2× RE-J10 "Wolfhound" (clustered) + Kerbodyne S3-14400 + TD-18;
/// - stage 3: RE-J10 "Wolfhound" + Kerbodyne S3-7200 (ascent orbital
///   stage — dropped at stage 4);
/// - stage 4: LV-T91 "Cheetah" + Kerbodyne S3-3600 (circularization);
/// - top: Mk1 Command Pod + Mk16 parachute.
///
/// The Wolfhound (vacuum Isp 380 s) is the upper-stage workhorse: it
/// ignites around 4 km where the atmosphere interpolation already lifts
/// its effective Isp well above its 70 s sea-level figure, and by stage-3
/// ignition (~20 km) it runs at ~376 s. A SINGLE Wolfhound on stage 2
/// gives only TWR ~0.8 against the post-separation stack and lofts
/// instead of climbing (measured); the cluster restores TWR ~1.7.
///
/// The dedicated Cheetah stage carries ~2.2 km/s of vacuum Δv — about
/// 3.5x the ~0.6 km/s the apoapsis round-out burn needs — so the
/// circularization margin survives the real-atmosphere ascent penalty.
///
/// Staging plan (autopilot in the tests/demo):
/// - stage 1 ignites at liftoff;
/// - stage 2 when the first S3-14400 runs dry;
/// - stage 3 when the second S3-14400 runs dry;
/// - stage 4 when the S3-7200 runs dry (drops the ascent stage).
///
/// The bottom-up fuel pool drains S3-14400 #1 -> #2 -> S3-7200 ->
/// S3-3600 in stack order, so the fuel-threshold staging protects the
/// upper tanks.
pub fn template_rocket_orbital(name: &str) -> Vessel {
    let engine_1 = engine_part("RE-M3 \"Mainsail\"", part_stats::MAST, 1.6, 0.55);
    let fins = PartDef {
        name: "Tail Fin",
        mass_dry_kg: part_stats::TAILFIN.dry_mass_t * 1000.0,
        fuel_kg: 0.0,
        length_m: 1.0,
        radius_m: 0.6,
        engine: None,
        drag_cd: 1.0,
        drag_area_m2: 2.0,
        lift_area_m2: 0.0,
    };
    let tank_1 = tank_part(
        "Kerbodyne S3-14400 Fuel Tank",
        part_stats::S3_14400,
        6.0,
        1.875,
    );
    let decoupler_1 = PartDef {
        name: "TD-18 Decoupler",
        mass_dry_kg: part_stats::TD18.dry_mass_t * 1000.0,
        fuel_kg: 0.0,
        length_m: 0.2,
        radius_m: 1.875,
        engine: None,
        drag_cd: 0.5,
        drag_area_m2: std::f64::consts::PI * 1.875 * 1.875,
        lift_area_m2: 0.0,
    };
    // Stage 2: clustered Wolfhounds (2x RE-J10). See the design note
    // above — a single Wolfhound lofts this stack.
    let engine_2 = PartDef {
        name: "RE-J10 \"Wolfhound\" (clustered)",
        mass_dry_kg: part_stats::WOLFHOUND.dry_mass_t * 2000.0,
        fuel_kg: 0.0,
        length_m: 1.6,
        radius_m: 0.55,
        engine: Some(EngineDef {
            thrust_n: part_stats::WOLFHOUND.max_thrust_n * 2.0,
            isp_s: part_stats::WOLFHOUND.sl_isp_s,
            vac_isp_s: part_stats::WOLFHOUND.vac_isp_s,
            air_breathing: false,
        }),
        drag_cd: 0.8,
        drag_area_m2: std::f64::consts::PI * 0.55 * 0.55,
        lift_area_m2: 0.0,
    };
    let tank_2 = tank_part(
        "Kerbodyne S3-14400 Fuel Tank (2)",
        part_stats::S3_14400,
        6.0,
        1.875,
    );
    let decoupler_2 = PartDef {
        name: "TD-18 Decoupler",
        mass_dry_kg: part_stats::TD18.dry_mass_t * 1000.0,
        fuel_kg: 0.0,
        length_m: 0.2,
        radius_m: 1.875,
        engine: None,
        drag_cd: 0.5,
        drag_area_m2: std::f64::consts::PI * 1.875 * 1.875,
        lift_area_m2: 0.0,
    };
    // Stage 3: ascent orbital stage. Dropped at stage 4.
    let engine_3 = engine_part("RE-J10 \"Wolfhound\"", part_stats::WOLFHOUND, 1.6, 0.55);
    let tank_3 = tank_part(
        "Kerbodyne S3-7200 Fuel Tank",
        part_stats::S3_7200,
        3.0,
        1.875,
    );
    let decoupler_3 = PartDef {
        name: "TD-18 Decoupler",
        mass_dry_kg: part_stats::TD18.dry_mass_t * 1000.0,
        fuel_kg: 0.0,
        length_m: 0.2,
        radius_m: 1.875,
        engine: None,
        drag_cd: 0.5,
        drag_area_m2: std::f64::consts::PI * 1.875 * 1.875,
        lift_area_m2: 0.0,
    };
    // Stage 4: circularization stage — a light, high-mass-ratio stack
    // (Cheetah + S3-3600) so the ~0.6 km/s apoapsis round-out keeps a
    // ~3.5x margin even after the real-atmosphere ascent penalty.
    let engine_4 = engine_part("LV-T91 \"Cheetah\"", part_stats::CHEETAH, 1.2, 0.45);
    let tank_4 = tank_part(
        "Kerbodyne S3-3600 Fuel Tank",
        part_stats::S3_3600,
        3.0,
        1.125,
    );
    let pod = PartDef {
        name: "Mk1 Command Pod",
        mass_dry_kg: part_stats::MK1_POD.dry_mass_t * 1000.0,
        fuel_kg: 0.0,
        length_m: 1.0,
        radius_m: 0.6,
        engine: None,
        drag_cd: 0.8,
        drag_area_m2: 1.13,
        lift_area_m2: 0.0,
    };
    let chute = PartDef {
        name: "Mk16 Parachute",
        mass_dry_kg: part_stats::MK16.dry_mass_t * 1000.0,
        fuel_kg: 0.0,
        length_m: 0.8,
        radius_m: 0.6,
        engine: None,
        drag_cd: 0.8,
        drag_area_m2: 0.66,
        lift_area_m2: 0.0,
    };

    Vessel::new(
        name,
        vec![
            // Bottom-to-top.
            part(engine_1, Some(2), Some(1)),
            part(fins, Some(2), None),
            part(tank_1, Some(2), None),
            part(decoupler_1, Some(2), None),
            // Stage 2 drops the first stage, ignites the Wolfhound cluster.
            part(engine_2, Some(3), Some(2)),
            part(tank_2, Some(3), None),
            part(decoupler_2, Some(3), None),
            // Stage 3: ascent orbital stage (dropped at stage 4).
            part(engine_3, Some(4), Some(3)),
            part(tank_3, Some(4), None),
            part(decoupler_3, Some(4), None),
            // Stage 4: circularization stage (survives staging).
            part(engine_4, None, Some(4)),
            part(tank_4, None, None),
            // Pod + chute ride it all the way down.
            part(pod, None, None),
            part(chute, None, None),
        ],
    )
}

/// The M1 demo launcher, rebuilt from real stock parts: a stable two-stage
/// rocket (Skipper/Jumbo core + Reliant/X200-32 upper) that reaches well
/// past 50 km suborbital. Replaced by player-built craft in M3.
pub fn template_rocket(name: &str) -> Vessel {
    let engine_1 = engine_part("RE-I5 \"Skipper\"", part_stats::SKIPPER, 1.6, 0.55);
    let fins = PartDef {
        name: "Tail Fin",
        mass_dry_kg: part_stats::TAILFIN.dry_mass_t * 1000.0,
        fuel_kg: 0.0,
        length_m: 1.0,
        radius_m: 0.6,
        engine: None,
        drag_cd: 1.0,
        drag_area_m2: 2.0,
        lift_area_m2: 0.0,
    };
    let tank_1 = tank_part("Rockomax Jumbo-64", part_stats::JUMBO_64, 4.0, 1.25);
    let decoupler_1 = PartDef {
        name: "TD-18 Decoupler",
        mass_dry_kg: part_stats::TD18.dry_mass_t * 1000.0,
        fuel_kg: 0.0,
        length_m: 0.2,
        radius_m: 1.25,
        engine: None,
        drag_cd: 0.5,
        drag_area_m2: std::f64::consts::PI * 1.25 * 1.25,
        lift_area_m2: 0.0,
    };
    let engine_2 = engine_part("LV-T30 \"Reliant\"", part_stats::RELIANT, 1.2, 0.5);
    let tank_2 = tank_part("Rockomax X200-32", part_stats::X200_32, 3.0, 0.625);
    let decoupler_2 = PartDef {
        name: "TD-18 Decoupler",
        mass_dry_kg: part_stats::TD18.dry_mass_t * 1000.0,
        fuel_kg: 0.0,
        length_m: 0.2,
        radius_m: 0.625,
        engine: None,
        drag_cd: 0.5,
        drag_area_m2: std::f64::consts::PI * 0.625 * 0.625,
        lift_area_m2: 0.0,
    };
    let pod = PartDef {
        name: "Mk1 Command Pod",
        mass_dry_kg: part_stats::MK1_POD.dry_mass_t * 1000.0,
        fuel_kg: 0.0,
        length_m: 1.0,
        radius_m: 0.6,
        engine: None,
        drag_cd: 0.8,
        drag_area_m2: 1.13,
        lift_area_m2: 0.0,
    };
    let chute = PartDef {
        name: "Mk16 Parachute",
        mass_dry_kg: part_stats::MK16.dry_mass_t * 1000.0,
        fuel_kg: 0.0,
        length_m: 0.8,
        radius_m: 0.6,
        engine: None,
        drag_cd: 0.8,
        drag_area_m2: 0.66,
        lift_area_m2: 0.0,
    };

    Vessel::new(
        name,
        vec![
            // Bottom-to-top. Stage 1 ignites engine 1.
            part(engine_1, Some(2), Some(1)),
            part(fins, Some(2), None),
            part(tank_1, Some(2), None),
            part(decoupler_1, Some(2), None),
            // Stage 2 drops the first stage, ignites engine 2.
            part(engine_2, Some(3), Some(2)),
            part(tank_2, Some(3), None),
            part(decoupler_2, Some(3), None),
            // Stage 3 drops the second stage; pod + chute ride it down.
            part(pod, None, None),
            part(chute, None, None),
        ],
    )
}
