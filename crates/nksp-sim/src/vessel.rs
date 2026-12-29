//! Vessel model: part definitions, instances, staging, and cached aggregates.
//!
//! M1 scope: rigid-body vessel, parts stacked bottom-to-top along the body
//! axis. Per-part joints/flex arrive with the VAB milestone (M3).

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
}

/// Engine characteristics. Sea-level values for M1; vacuum variants and
/// pressure-dependent Isp come in M2.
#[derive(Clone, Debug)]
pub struct EngineDef {
    /// Sea-level thrust, N.
    pub thrust_n: f64,
    /// Sea-level specific impulse, s.
    pub isp_s: f64,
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
    /// Parts, bottom-to-top along the body axis.
    pub parts: Vec<Part>,
    /// Next stage to fire (KSP-style: stage 1 fires first).
    pub next_stage: u32,
    /// Current throttle command, 0..=1.
    pub throttle: f64,
}

impl Vessel {
    pub fn new(name: &str, parts: Vec<Part>) -> Self {
        Self {
            name: name.to_string(),
            parts,
            next_stage: 1,
            throttle: 1.0,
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
            .map(|p| p.def.drag_cd * p.def.drag_area_m2)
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
            .map(|e| e.thrust_n)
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
        // Demand from every lit engine at the current throttle.
        let mut demand_kg = 0.0;
        for p in self.parts.iter() {
            if !p.ignited {
                continue;
            }
            if let Some(e) = p.def.engine.as_ref() {
                demand_kg += e.thrust_n * self.throttle / (e.isp_s * g0) * dt;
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
    Part {
        def,
        fuel_kg,
        ignited: false,
        drop_stage,
        burn_stage,
    }
}

/// The M2 orbital demo launcher: the M1 template plus a fourth stage
/// (vacuum engine + small tank) that survives staging and provides the
/// Δv for circularization and the Hohmann transfer to Mun.
///
/// Staging plan (autopilot in the tests/demo):
/// - stage 1 ignites at liftoff;
/// - stage 2 when tank 1 is dry (drops stage 1, lights stage 2);
/// - stage 3 when tank 2 is dry (drops stage 2 hardware — separation only);
/// - stage 4 lights the orbital engine immediately after.
///
/// The bottom-up fuel pool drains tank1 -> tank2 -> tank4 in stack order,
/// so the fuel-threshold staging protects the upper tanks.
pub fn template_rocket_orbital(name: &str) -> Vessel {
    let engine_1 = PartDef {
        name: "NexSpark-200",
        mass_dry_kg: 500.0,
        fuel_kg: 0.0,
        length_m: 1.2,
        radius_m: 0.6,
        engine: Some(EngineDef {
            thrust_n: 200_000.0,
            isp_s: 250.0,
        }),
        drag_cd: 0.8,
        drag_area_m2: 1.13,
    };
    let fins = PartDef {
        name: "NexFins-4",
        mass_dry_kg: 80.0,
        fuel_kg: 0.0,
        length_m: 1.0,
        radius_m: 0.6,
        engine: None,
        drag_cd: 1.0,
        drag_area_m2: 2.0,
    };
    let tank_1 = PartDef {
        name: "NexTank-9t",
        mass_dry_kg: 750.0,
        fuel_kg: 9_000.0,
        length_m: 6.0,
        radius_m: 1.25,
        engine: None,
        drag_cd: 0.5,
        drag_area_m2: 4.91,
    };
    let decoupler_1 = PartDef {
        name: "Decoupler-S",
        mass_dry_kg: 100.0,
        fuel_kg: 0.0,
        length_m: 0.3,
        radius_m: 1.25,
        engine: None,
        drag_cd: 0.5,
        drag_area_m2: 4.91,
    };
    let engine_2 = PartDef {
        name: "NexSpark-80",
        mass_dry_kg: 500.0,
        fuel_kg: 0.0,
        length_m: 1.0,
        radius_m: 0.5,
        engine: Some(EngineDef {
            thrust_n: 80_000.0,
            isp_s: 250.0,
        }),
        drag_cd: 0.8,
        drag_area_m2: 0.79,
    };
    let tank_2 = PartDef {
        name: "NexTank-3t",
        mass_dry_kg: 400.0,
        fuel_kg: 3_000.0,
        length_m: 3.0,
        radius_m: 0.9,
        engine: None,
        drag_cd: 0.5,
        drag_area_m2: 2.54,
    };
    let decoupler_2 = PartDef {
        name: "Decoupler-S",
        mass_dry_kg: 100.0,
        fuel_kg: 0.0,
        length_m: 0.3,
        radius_m: 0.9,
        engine: None,
        drag_cd: 0.5,
        drag_area_m2: 2.54,
    };
    // Stage 4: vacuum-optimized orbital maneuvering stage. Lights in space
    // (TWR < 1 on the pad is fine — it never lifts off the pad).
    let engine_4 = PartDef {
        name: "NexVac-20",
        mass_dry_kg: 300.0,
        fuel_kg: 0.0,
        length_m: 0.8,
        radius_m: 0.5,
        engine: Some(EngineDef {
            thrust_n: 20_000.0,
            isp_s: 300.0, // vacuum-optimized; burns only above the atmosphere
        }),
        drag_cd: 0.8,
        drag_area_m2: 0.79,
    };
    let tank_4 = PartDef {
        name: "NexTank-Orbital",
        mass_dry_kg: 500.0,
        fuel_kg: 1_500.0,
        length_m: 3.0,
        radius_m: 0.5,
        engine: None,
        drag_cd: 0.5,
        drag_area_m2: 0.79,
    };
    let pod = PartDef {
        name: "Command-Pod",
        mass_dry_kg: 400.0,
        fuel_kg: 0.0,
        length_m: 1.0,
        radius_m: 0.6,
        engine: None,
        drag_cd: 0.8,
        drag_area_m2: 1.13,
    };
    let chute = PartDef {
        name: "Parachute-16",
        mass_dry_kg: 50.0,
        fuel_kg: 0.0,
        length_m: 0.8,
        radius_m: 0.6,
        engine: None,
        drag_cd: 0.8,
        drag_area_m2: 0.66,
    };

    Vessel::new(
        name,
        vec![
            // Bottom-to-top.
            part(engine_1, Some(2), Some(1)),
            part(fins, Some(2), None),
            part(tank_1, Some(2), None),
            part(decoupler_1, Some(2), None),
            // Stage 2 drops the first stage, ignites engine 2.
            part(engine_2, Some(3), Some(2)),
            part(tank_2, Some(3), None),
            part(decoupler_2, Some(3), None),
            // Stage 4: orbital maneuvering stage (survives stage 3).
            part(engine_4, None, Some(4)),
            part(tank_4, None, None),
            // Stage 3 drops the second stage; pod + chute ride it down.
            part(pod, None, None),
            part(chute, None, None),
        ],
    )
}

/// The hardcoded M1 demo launcher: a stable, TWR > 1 three-stage rocket that
/// reaches well past 50 km suborbital. Replaced by player-built craft in M3.
///
/// Stats are tuned for a playable KSP-like flight, not historical accuracy.
pub fn template_rocket(name: &str) -> Vessel {
    let engine_1 = PartDef {
        name: "NexSpark-200",
        mass_dry_kg: 500.0,
        fuel_kg: 0.0,
        length_m: 1.2,
        radius_m: 0.6,
        engine: Some(EngineDef {
            thrust_n: 200_000.0,
            isp_s: 250.0,
        }),
        drag_cd: 0.8,
        drag_area_m2: 1.13,
    };
    let fins = PartDef {
        name: "NexFins-4",
        mass_dry_kg: 80.0,
        fuel_kg: 0.0,
        length_m: 1.0,
        radius_m: 0.6,
        engine: None,
        drag_cd: 1.0,
        drag_area_m2: 2.0,
    };
    let tank_1 = PartDef {
        name: "NexTank-9t",
        mass_dry_kg: 750.0,
        fuel_kg: 9_000.0,
        length_m: 6.0,
        radius_m: 1.25,
        engine: None,
        drag_cd: 0.5,
        drag_area_m2: 4.91,
    };
    let decoupler_1 = PartDef {
        name: "Decoupler-S",
        mass_dry_kg: 100.0,
        fuel_kg: 0.0,
        length_m: 0.3,
        radius_m: 1.25,
        engine: None,
        drag_cd: 0.5,
        drag_area_m2: 4.91,
    };
    let engine_2 = PartDef {
        name: "NexSpark-80",
        mass_dry_kg: 500.0,
        fuel_kg: 0.0,
        length_m: 1.0,
        radius_m: 0.5,
        engine: Some(EngineDef {
            thrust_n: 80_000.0,
            isp_s: 250.0,
        }),
        drag_cd: 0.8,
        drag_area_m2: 0.79,
    };
    let tank_2 = PartDef {
        name: "NexTank-3t",
        mass_dry_kg: 400.0,
        fuel_kg: 3_000.0,
        length_m: 3.0,
        radius_m: 0.9,
        engine: None,
        drag_cd: 0.5,
        drag_area_m2: 2.54,
    };
    let decoupler_2 = PartDef {
        name: "Decoupler-S",
        mass_dry_kg: 100.0,
        fuel_kg: 0.0,
        length_m: 0.3,
        radius_m: 0.9,
        engine: None,
        drag_cd: 0.5,
        drag_area_m2: 2.54,
    };
    let pod = PartDef {
        name: "Command-Pod",
        mass_dry_kg: 400.0,
        fuel_kg: 0.0,
        length_m: 1.0,
        radius_m: 0.6,
        engine: None,
        drag_cd: 0.8,
        drag_area_m2: 1.13,
    };
    let chute = PartDef {
        name: "Parachute-16",
        mass_dry_kg: 50.0,
        fuel_kg: 0.0,
        length_m: 0.8,
        radius_m: 0.6,
        engine: None,
        drag_cd: 0.8,
        drag_area_m2: 0.66,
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