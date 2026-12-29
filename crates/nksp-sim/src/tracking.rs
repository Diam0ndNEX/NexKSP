//! M5 chunk 7 — tracking station (sim side).
//!
//! The stock tracking station lists every vessel the career knows
//! about. This is the registry domain:
//!
//! - [`TrackedVessel`] — a lightweight snapshot of one vessel (pid,
//!   name, situation from [`save::situation`], dominant body, mass,
//!   crew names, altitude above the dominant body's surface).
//! - [`TrackingStation`] — the registry: register (insert-or-replace
//!   by pid), remove (recovery), get/list/count.
//! - [`snapshot`] — build a `TrackedVessel` from a live
//!   [`RailsFlight`].
//!
//! Stock semantics documented here, implemented where the sim already
//! has the data:
//!
//! - Every built/launched vessel appears (a resting vessel on the pad
//!   reads as LANDED — `rails.rs` documents the pad distinction).
//! - Recovery removes the entry; [`crate::recovery`] is the payout
//!   side — the app chunk that wires recovery will call both.
//! - Docking/merging keeps one entry (stock keeps the controlled
//!   vessel's pid); a registry merge is a follow-up chunk.
//! - Crew names are carried but not yet assigned (Vessel has no crew
//!   field yet — [`crate::kerbal`] wiring is a follow-up); the field
//!   exists so the tracking UI and saves stay forward-compatible.

use crate::rails::RailsFlight;
use crate::save;

fn norm3(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

/// One tracking-station entry: a snapshot of a known vessel.
#[derive(Clone, Debug)]
pub struct TrackedVessel {
    /// KSP-style vessel id (`pid` in the SFS).
    pub pid: String,
    pub name: String,
    /// Stock situation string (LANDED/FLYING/ORBITING/SUB_ORBITAL/
    /// ESCAPING — [`save::situation`]).
    pub situation: &'static str,
    /// Dominant body (current SOI) name.
    pub body: &'static str,
    pub mass_kg: f64,
    /// Crew names (empty until crew assignment lands).
    pub crew: Vec<String>,
    /// Altitude above the dominant body's surface, m (same computation
    /// as [`save::situation`]).
    pub altitude_m: f64,
}

/// Snapshot a live vessel for the registry.
pub fn snapshot(f: &RailsFlight, pid: &str, name: &str, crew: &[String]) -> TrackedVessel {
    TrackedVessel {
        pid: pid.to_string(),
        name: name.to_string(),
        situation: save::situation(f),
        body: f.dominant.name,
        mass_kg: f.vessel.mass_kg(),
        crew: crew.to_vec(),
        altitude_m: norm3(f.state.pos) - f.dominant.radius_m,
    }
}

/// The career's vessel registry (the tracking station's data side).
#[derive(Clone, Debug, Default)]
pub struct TrackingStation {
    vessels: Vec<TrackedVessel>,
}

impl TrackingStation {
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert-or-replace by pid (stock re-tracks a vessel's state as it
    /// changes; the entry is keyed by `pid`).
    pub fn register(&mut self, tv: TrackedVessel) {
        match self.vessels.iter_mut().find(|v| v.pid == tv.pid) {
            Some(slot) => *slot = tv,
            None => self.vessels.push(tv),
        }
    }

    /// Remove a vessel (recovery/destruction). Returns the removed
    /// entry, if any.
    pub fn remove(&mut self, pid: &str) -> Option<TrackedVessel> {
        let idx = self.vessels.iter().position(|v| v.pid == pid)?;
        Some(self.vessels.remove(idx))
    }

    pub fn get(&self, pid: &str) -> Option<&TrackedVessel> {
        self.vessels.iter().find(|v| v.pid == pid)
    }

    pub fn list(&self) -> &[TrackedVessel] {
        &self.vessels
    }

    pub fn count(&self) -> usize {
        self.vessels.len()
    }

    pub fn contains(&self, pid: &str) -> bool {
        self.vessels.iter().any(|v| v.pid == pid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bodies::KERBIN;
    use crate::flight::VesselState;
    use crate::rails::{FlightMode, RailsFlight};
    use crate::vessel::template_rocket;

    fn rails_at(alt_m: f64, mode: FlightMode) -> RailsFlight {
        // A circular equatorial orbit at `alt_m` (Rails) or a surface
        // rest (Physics): enough state for situation()/snapshot().
        let r = KERBIN.radius_m + alt_m;
        let mut f = RailsFlight::new(template_rocket("Test"), VesselState::default(), &KERBIN);
        f.mode = mode;
        f.state.pos = [r, 0.0, 0.0];
        if mode == FlightMode::Rails {
            let v_circ = (KERBIN.mu / r).sqrt();
            f.state.vel = [0.0, v_circ, 0.0];
            f.elements = crate::orbit::elements_from_state(f.state.pos, f.state.vel, KERBIN.mu);
        }
        f
    }

    #[test]
    fn snapshot_carries_situation_body_and_altitude() {
        let f = rails_at(100_000.0, FlightMode::Rails);
        let tv = snapshot(&f, "pid-test", "Nex-1", &[]);
        assert_eq!(tv.pid, "pid-test");
        assert_eq!(tv.name, "Nex-1");
        assert_eq!(tv.body, "Kerbin");
        assert_eq!(tv.situation, "ORBITING");
        assert!((tv.altitude_m - 100_000.0).abs() < 1.0);
        assert!(tv.crew.is_empty());
        assert!(tv.mass_kg > 0.0);
    }

    #[test]
    fn registry_register_update_and_remove() {
        let mut ts = TrackingStation::new();
        assert_eq!(ts.count(), 0);
        let f1 = rails_at(100_000.0, FlightMode::Rails);
        ts.register(snapshot(&f1, "p1", "Vessel One", &[]));
        ts.register(snapshot(&f1, "p2", "Vessel Two", &[]));
        assert_eq!(ts.count(), 2);
        assert!(ts.contains("p1") && ts.contains("p2"));
        // Re-registering p1 updates in place (no duplicate).
        let f1b = rails_at(200_000.0, FlightMode::Rails);
        ts.register(snapshot(&f1b, "p1", "Vessel One", &[]));
        assert_eq!(ts.count(), 2);
        assert!((ts.get("p1").unwrap().altitude_m - 200_000.0).abs() < 1.0);
        // Recovery removes the entry.
        let gone = ts.remove("p1").unwrap();
        assert_eq!(gone.name, "Vessel One");
        assert_eq!(ts.count(), 1);
        assert!(ts.remove("p1").is_none());
        assert!(!ts.contains("p1"));
    }

    #[test]
    fn landed_vessel_on_the_pad_reads_landed() {
        // A resting vessel at the surface reads LANDED (the pad reads as
        // LANDED — rails.rs documents the missing pad distinction).
        let f = rails_at(0.5, FlightMode::Physics);
        let tv = snapshot(&f, "p3", "Pad Vessel", &[]);
        assert_eq!(tv.situation, "LANDED");
    }
}
