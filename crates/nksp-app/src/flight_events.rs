//! NexKSP — Phase 1 #2 plumbing: flight-milestone emitters.
//!
//! Stock KSP completes contracts from gameplay events; the per-type
//! rule engine ([`nksp_sim::contracts`]) judges them. This module is
//! the app-side wiring that feeds those events from the live [`Sim`]:
//!
//! - [`flight_watch_system`] — edge-triggered milestones: first
//!   stable orbit of a flight ([`ContractEvent::ReachedOrbit`]),
//!   touchdown / splashdown transitions ([`ContractEvent::Landed`] /
//!   [`ContractEvent::SplashedDown`]), and the stock record
//!   thresholds ([`ContractEvent::RecordFlight`], Progression).
//! - [`science_run_system`] — the `R` key runs the first experiment
//!   available for the vessel's current situation
//!   ([`ContractEvent::ScienceCollected`]).
//!
//! [`ContractEvent::Launched`] is emitted by the VAB launch handler
//! (a prerequisite, not an objective); [`ContractEvent::VesselRecovered`]
//! by the tracking station's RECOVER button; [`ContractEvent::PartsTested`]
//! by the VAB's TEST PARTS button.
//!
//! ## Documented approximations
//!
//! - **Orbit detection**: a bound orbit (e < 1) with periapsis above
//!   the surface counts as "reached orbit" (stock contracts also gate
//!   on periapsis above the atmosphere for some types; M6+).
//! - **Records**: downrange distance is the great-circle distance
//!   from the launch pad; thresholds are the stock cfg defaults
//!   (2 500 m/s, 100 km — `Progression.MaxSpeedRecord` /
//!   `MaxDistanceRecord`). Each fires once per flight.
//! - **Science**: stock gates experiments on experiment parts aboard
//!   (ModuleScienceExperiment); part-bound experiments are unmodelled
//!   yet, so any vessel may run any situation-available experiment
//!   (first table entry) at 1.0 multiplier.
//! - **Bodies**: the app flies a single Kerbin-centric [`Sim`], so
//!   every event names Kerbin. Mun/Minmus/Duna contracts wait for
//!   interplanetary flight (phase 1 #6).
//! - **Resume**: the watch is not persisted; a resumed flight primes
//!   from its saved state, so already-achieved milestones do not
//!   re-fire (and are not re-credited).

use bevy::prelude::*;
use nksp_sim::bodies::KERBIN;
use nksp_sim::career::CareerState;
use nksp_sim::contracts::{ContractEvent, VesselInfo};
use nksp_sim::flight::VesselState;
use nksp_sim::orbit;
use nksp_sim::science::{self, ScienceStore};
use nksp_sim::vessel::Vessel;

use super::Sim;
use super::contracts_ui::ContractManager;
use super::vab_ui::GameMode;

/// Stock record thresholds, m/s and m — the cfg `Progression`
/// defaults (`MaxSpeedRecord` / `MaxDistanceRecord`), which is what
/// the Progression contracts' targets decode to.
pub const RECORD_SPEED_MS: f64 = 2_500.0;
pub const RECORD_DISTANCE_M: f64 = 100_000.0;

/// Per-flight milestone watch. Reset on every launch (the VAB launch
/// handler); [`tick_watch`] primes it from the current state on its
/// first call so a resumed flight does not re-fire past milestones.
#[derive(Resource, Default)]
pub struct FlightWatch {
    primed: bool,
    max_speed: f64,
    max_dist: f64,
    speed_emitted: bool,
    dist_emitted: bool,
    orbit_emitted: bool,
    prev_landed: bool,
    prev_splashed: bool,
}

/// `Some(eccentricity)` when the state vector describes a stable
/// bound orbit around Kerbin (e < 1, periapsis above the surface).
pub fn stable_orbit_eccentricity(s: &VesselState) -> Option<f64> {
    let el = orbit::elements_from_state(s.pos, s.vel, KERBIN.mu);
    if el.e < 1.0 && orbit::periapsis_alt_m(&el, &KERBIN) > 0.0 {
        Some(el.e)
    } else {
        None
    }
}

/// The vessel context for contract events: cargo profile (flag /
/// wheels by part-name matching — [`PartDef`] carries no category)
/// and catalog value.
pub fn vessel_info(v: &Vessel) -> VesselInfo {
    VesselInfo {
        pid: v.pid.clone(),
        name: v.name.clone(),
        mass_kg: v.mass_kg(),
        cost_funds: nksp_sim::recovery::part_value_funds(v),
        has_flag: v.parts.iter().any(|p| is_flag_part(&p.def.name)),
        has_wheels: v.parts.iter().any(|p| is_wheel_part(&p.def.name)),
        part_count: v.parts.len(),
    }
}

/// Flag parts by name: stock titles ("RFP-F Flag Flat", …) and
/// internal names ("flagPartFlat", …) both contain "flag".
fn is_flag_part(name: &str) -> bool {
    name.to_lowercase().contains("flag")
}

/// Wheel / landing-gear parts: stock rover wheels ("RoveMax …",
/// "roverWheel1/2/3") and landing gear ("… Landing Gear",
/// "GearFixed", …). Stock's ModuleWheelBase family covers both.
fn is_wheel_part(name: &str) -> bool {
    let n = name.to_lowercase();
    n.contains("wheel") || n.contains("rovemax") || n.contains("gear")
}

/// Pure milestone logic: advance the watch with the vessel's current
/// state and return the contract events this frame triggers. Kept
/// free of Bevy so the edge-trigger behaviour is unit-testable.
pub fn tick_watch(watch: &mut FlightWatch, v: &Vessel, s: &VesselState) -> Vec<ContractEvent> {
    let mut events = Vec::new();
    let speed = (s.vel[0] * s.vel[0] + s.vel[1] * s.vel[1] + s.vel[2] * s.vel[2]).sqrt();
    let dist = nksp_sim::recovery::distance_from_pad(s.pos, KERBIN.radius_m);

    if !watch.primed {
        // First frame of a flight (or a resumed one): adopt the
        // current state as the baseline; already-achieved milestones
        // are marked emitted, not re-fired.
        watch.primed = true;
        watch.prev_landed = v.landed;
        watch.prev_splashed = v.splashed;
        watch.max_speed = speed;
        watch.max_dist = dist;
        watch.speed_emitted = speed >= RECORD_SPEED_MS;
        watch.dist_emitted = dist >= RECORD_DISTANCE_M;
        if !v.landed && !v.splashed && stable_orbit_eccentricity(s).is_some() {
            watch.orbit_emitted = true;
        }
        return events;
    }

    watch.max_speed = watch.max_speed.max(speed);
    watch.max_dist = watch.max_dist.max(dist);

    // Progression records: fire once per flight per metric, with the
    // flight's maxima at the moment of crossing.
    if !watch.speed_emitted && watch.max_speed >= RECORD_SPEED_MS {
        watch.speed_emitted = true;
        events.push(ContractEvent::RecordFlight {
            speed_ms: watch.max_speed,
            distance_m: watch.max_dist,
        });
    }
    if !watch.dist_emitted && watch.max_dist >= RECORD_DISTANCE_M {
        watch.dist_emitted = true;
        events.push(ContractEvent::RecordFlight {
            speed_ms: watch.max_speed,
            distance_m: watch.max_dist,
        });
    }

    // First stable orbit of the flight.
    if !watch.orbit_emitted && !v.landed && !v.splashed && !v.destroyed {
        if let Some(e) = stable_orbit_eccentricity(s) {
            watch.orbit_emitted = true;
            events.push(ContractEvent::ReachedOrbit {
                body: "Kerbin".to_string(),
                eccentricity: e,
                vessel: vessel_info(v),
            });
        }
    }

    // Touchdown / splashdown transitions (edge-triggered; a vessel
    // that lands, lifts off and lands again fires twice — stock
    // counts every touchdown).
    if v.landed && !watch.prev_landed {
        events.push(ContractEvent::Landed {
            body: "Kerbin".to_string(),
            vessel: vessel_info(v),
        });
    }
    if v.splashed && !watch.prev_splashed {
        events.push(ContractEvent::SplashedDown {
            body: "Kerbin".to_string(),
            vessel: vessel_info(v),
        });
    }
    watch.prev_landed = v.landed;
    watch.prev_splashed = v.splashed;

    events
}

/// Feed the milestone watch to the contract manager once per frame
/// during flight.
pub fn flight_watch_system(
    mode: Res<GameMode>,
    sim: Res<Sim>,
    mut watch: ResMut<FlightWatch>,
    mut contracts: ResMut<ContractManager>,
    mut career: ResMut<CareerState>,
) {
    if *mode != GameMode::Flight {
        return;
    }
    for event in tick_watch(&mut watch, &sim.vessel, &sim.state) {
        contracts.apply_event(&event, &mut career);
    }
}

/// The `R` key (flight): run the first experiment available for the
/// vessel's current situation and bank it. Stock gates experiments on
/// parts aboard; until part-bound experiments land, any vessel may
/// run any situation-available experiment (documented approximation).
pub fn science_run_system(
    keys: Res<ButtonInput<KeyCode>>,
    mode: Res<GameMode>,
    sim: Res<Sim>,
    mut store: ResMut<ScienceStore>,
    mut contracts: ResMut<ContractManager>,
    mut career: ResMut<CareerState>,
) {
    if *mode != GameMode::Flight {
        return;
    }
    if !keys.just_pressed(KeyCode::KeyR) {
        return;
    }
    let v = &sim.vessel;
    let s = &sim.state;
    if v.destroyed {
        return;
    }
    let alt = s.altitude_m(&KERBIN);
    let in_atmosphere = alt < nksp_sim::kerbin::ATMO_TOP_M;
    let escaping = orbit::elements_from_state(s.pos, s.vel, KERBIN.mu).e >= 1.0;
    let mask = science::situation_mask(v.landed, v.splashed, in_atmosphere, alt, escaping);
    let Some(exp) = science::available(mask).next() else {
        return;
    };
    if let Some(points) = science::collect(&mut store, exp, mask, 1.0) {
        contracts.apply_event(
            &ContractEvent::ScienceCollected {
                body: "Kerbin".to_string(),
                points,
            },
            &mut career,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nksp_sim::vessel::PartDef;

    fn flag_part() -> nksp_sim::vessel::Part {
        nksp_sim::vessel::part(
            PartDef {
                name: "RFP-F Flag Flat",
                mass_dry_kg: 0.15,
                fuel_kg: 0.0,
                length_m: 0.1,
                radius_m: 0.1,
                engine: None,
                drag_cd: 1.0,
                drag_area_m2: 0.01,
                lift_area_m2: 0.0,
            },
            None,
            None,
        )
    }

    fn wheel_part() -> nksp_sim::vessel::Part {
        nksp_sim::vessel::part(
            PartDef {
                name: "roverWheel1",
                mass_dry_kg: 75.0,
                fuel_kg: 0.0,
                length_m: 0.3,
                radius_m: 0.25,
                engine: None,
                drag_cd: 1.0,
                drag_area_m2: 0.1,
                lift_area_m2: 0.0,
            },
            None,
            None,
        )
    }

    fn plain_part() -> nksp_sim::vessel::Part {
        nksp_sim::vessel::part(
            PartDef {
                name: "Size3LargeTank",
                mass_dry_kg: 600.0,
                fuel_kg: 5400.0,
                length_m: 4.0,
                radius_m: 1.5,
                engine: None,
                drag_cd: 0.5,
                drag_area_m2: 7.0,
                lift_area_m2: 0.0,
            },
            None,
            None,
        )
    }

    /// A circular 100 km orbit state: pos (R+100 km, 0, 0), vel
    /// tangential at circular speed.
    fn orbit_state() -> VesselState {
        let r = KERBIN.radius_m + 100_000.0;
        let v = (KERBIN.mu / r).sqrt();
        VesselState {
            pos: [r, 0.0, 0.0],
            vel: [0.0, v, 0.0],
            pitch: 0.0,
            pitch_rate: 0.0,
        }
    }

    #[test]
    fn vessel_info_reads_cargo_profile_and_value() {
        let v = Vessel::new("T", vec![flag_part(), wheel_part(), plain_part()]);
        let info = vessel_info(&v);
        assert!(info.has_flag, "RFP-F Flag Flat is a flag part");
        assert!(info.has_wheels, "roverWheel1 is a wheel");
        assert_eq!(info.part_count, 3);
        // 7.5 (flag, by title) + 450 (wheel, by internal name)
        // + 13000 (Size3LargeTank).
        assert!((info.cost_funds - 13_457.5).abs() < 1e-9);
        assert!(info.mass_kg > 0.0);
    }

    #[test]
    fn vessel_info_plain_vessel_has_no_flag_no_wheels() {
        let v = Vessel::new("T", vec![plain_part()]);
        let info = vessel_info(&v);
        assert!(!info.has_flag);
        assert!(!info.has_wheels);
    }

    #[test]
    fn stable_orbit_detection() {
        // Circular orbit: bound, periapsis above the surface.
        let e = stable_orbit_eccentricity(&orbit_state());
        assert!(e.is_some(), "100 km circular orbit is stable");
        assert!(e.unwrap() < 0.01);
        // Suborbital: same position, 70% of circular speed → the
        // current point is an apoapsis whose periapsis is below the
        // surface.
        let r = KERBIN.radius_m + 100_000.0;
        let v = (KERBIN.mu / r).sqrt() * 0.7;
        let s = VesselState {
            pos: [r, 0.0, 0.0],
            vel: [0.0, v, 0.0],
            pitch: 0.0,
            pitch_rate: 0.0,
        };
        assert!(
            stable_orbit_eccentricity(&s).is_none(),
            "suborbital hop is not an orbit"
        );
        // At rest on the pad: degenerate (e = 1).
        assert!(stable_orbit_eccentricity(&VesselState::on_pad()).is_none());
    }

    #[test]
    fn launch_to_orbit_emits_reached_orbit_once() {
        let mut w = FlightWatch::default();
        let v = Vessel::new("T", vec![plain_part()]);
        // Frame 1: on the pad → prime, no events.
        assert!(tick_watch(&mut w, &v, &VesselState::on_pad()).is_empty());
        // Frame 2: suborbital → nothing.
        let r = KERBIN.radius_m + 50_000.0;
        let v_sub = (KERBIN.mu / r).sqrt() * 0.7;
        let s_sub = VesselState {
            pos: [r, 0.0, 0.0],
            vel: [0.0, v_sub, 0.0],
            pitch: 0.0,
            pitch_rate: 0.0,
        };
        assert!(tick_watch(&mut w, &v, &s_sub).is_empty());
        // Frame 3: orbit insertion → exactly one ReachedOrbit.
        let s_orb = orbit_state();
        let events = tick_watch(&mut w, &v, &s_orb);
        assert_eq!(events.len(), 1);
        assert!(matches!(events[0], ContractEvent::ReachedOrbit { .. }));
        // Frame 4: still in orbit → nothing (once per flight).
        assert!(tick_watch(&mut w, &v, &s_orb).is_empty());
    }

    #[test]
    fn landing_and_splashdown_fire_on_transitions_only() {
        let mut w = FlightWatch::default();
        let mut v = Vessel::new("T", vec![plain_part()]);
        tick_watch(&mut w, &v, &VesselState::on_pad()); // prime
        // Touchdown.
        v.landed = true;
        let events = tick_watch(&mut w, &v, &VesselState::on_pad());
        assert_eq!(events.len(), 1);
        assert!(matches!(events[0], ContractEvent::Landed { .. }));
        // Still landed → nothing.
        assert!(tick_watch(&mut w, &v, &VesselState::on_pad()).is_empty());
        // Lift off, land again → fires again (stock counts every
        // touchdown).
        v.landed = false;
        tick_watch(&mut w, &v, &VesselState::on_pad());
        v.landed = true;
        let events = tick_watch(&mut w, &v, &VesselState::on_pad());
        assert_eq!(events.len(), 1);
        // Splashdown is its own transition.
        v.landed = false;
        tick_watch(&mut w, &v, &VesselState::on_pad()); // adopt, no event
        v.splashed = true;
        let events = tick_watch(&mut w, &v, &VesselState::on_pad());
        assert_eq!(events.len(), 1);
        assert!(matches!(events[0], ContractEvent::SplashedDown { .. }));
    }

    #[test]
    fn record_thresholds_fire_once_per_flight() {
        let mut w = FlightWatch::default();
        let v = Vessel::new("T", vec![plain_part()]);
        tick_watch(&mut w, &v, &VesselState::on_pad()); // prime
        let r = KERBIN.radius_m + 100_000.0;
        // Fast but close: speed record fires (the state is also a
        // bound orbit, so filter by variant — the orbit event fires
        // once and is covered by its own test).
        let fast = VesselState {
            pos: [r, 0.0, 0.0],
            vel: [0.0, 3_000.0, 0.0],
            pitch: 0.0,
            pitch_rate: 0.0,
        };
        let events = tick_watch(&mut w, &v, &fast);
        let records: Vec<_> = events
            .iter()
            .filter(|e| matches!(e, ContractEvent::RecordFlight { .. }))
            .collect();
        assert_eq!(records.len(), 1, "speed record fires once");
        assert!(matches!(
            records[0],
            ContractEvent::RecordFlight {
                speed_ms: 3_000.0,
                ..
            }
        ));
        // Still fast → no new records (once per flight).
        let events = tick_watch(&mut w, &v, &fast);
        assert!(
            events
                .iter()
                .all(|e| !matches!(e, ContractEvent::RecordFlight { .. }))
        );
        // Slow but far: distance record fires.
        let far = VesselState {
            pos: [0.0, r, 0.0],
            vel: [0.0, 100.0, 0.0],
            pitch: 0.0,
            pitch_rate: 0.0,
        };
        let events = tick_watch(&mut w, &v, &far);
        let records: Vec<_> = events
            .iter()
            .filter(|e| matches!(e, ContractEvent::RecordFlight { .. }))
            .collect();
        assert_eq!(records.len(), 1, "distance record fires once");
        let events = tick_watch(&mut w, &v, &far);
        assert!(
            events
                .iter()
                .all(|e| !matches!(e, ContractEvent::RecordFlight { .. }))
        );
    }

    #[test]
    fn resumed_flight_primes_without_refiring() {
        let mut w = FlightWatch::default();
        let v = Vessel::new("T", vec![plain_part()]);
        // A resumed flight already in orbit, already fast: the first
        // tick adopts the state silently.
        let s = orbit_state();
        let mut resumed = VesselState {
            pos: s.pos,
            vel: [s.vel[0] * 1.2, s.vel[1] * 1.2, s.vel[2]],
            pitch: 0.0,
            pitch_rate: 0.0,
        };
        resumed.pos = s.pos;
        assert!(tick_watch(&mut w, &v, &resumed).is_empty());
        // Same state afterwards → nothing (milestones already marked).
        assert!(tick_watch(&mut w, &v, &resumed).is_empty());
    }
}
