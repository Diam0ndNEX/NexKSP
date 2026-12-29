//! M2 — on-rails flight: the KSP-style Physics<->Rails mode machine and
//! patched-conic SOI transitions.
//!
//! A vessel alternates between two flight modes:
//! - `Physics`: 6-DOF integration (`flight::step`) — in atmosphere, on the
//!   surface, or while an engine is producing thrust.
//! - `Rails`: analytic Kepler propagation (`orbit::propagate`) around the
//!   dominant body — coasting above the atmosphere top.
//!
//! Transitions (KSP-like, simplified):
//! - Physics -> Rails: altitude above the dominant body's atmosphere top,
//!   no engine thrusting, and a bound orbit (e < 1). Hyperbolic escape
//!   stays on physics integration until hyperbolic rails exist.
//! - Rails -> Physics: an engine burn is commanded (thrust demands
//!   integration), or altitude drops below the atmosphere top (drag now
//!   matters: re-entry, landing, or an airless-body descent).
//!
//! Patched conics: the dominant gravity source is the body whose SOI
//! contains the vessel; moons are checked first (Mun, then Minmus), then
//! Kerbin. On transition the state vector is re-expressed relative to the
//! new dominant body and the orbit re-determined. A flyby capture (unbound
//! relative to the new body, e >= 1) drops to physics integration — the
//! rails propagator is elliptical-only for now. Leaving Kerbin's SOI
//! (solar system) is not modeled yet.
//!
//! Frame note: physics ignores body rotation (M1 simplification, kept);
//! rails states are body-centered inertial relative to the dominant body.

use crate::bodies::{Body, KERBIN, MINMUS, MUN};
use crate::flight::{self, ControlInput, VesselState};
use crate::orbit::{self, Elements, StateVec};
use crate::vessel::Vessel;

/// Flight mode of a vessel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlightMode {
    /// 6-DOF physics integration (`flight::step`).
    Physics,
    /// Analytic Kepler propagation around `RailsFlight::dominant`.
    Rails,
}

/// A vessel under the KSP flight-mode machine.
#[derive(Clone, Debug)]
pub struct RailsFlight {
    pub vessel: Vessel,
    /// State vector relative to `dominant` (body-centered inertial).
    pub state: VesselState,
    pub mode: FlightMode,
    /// Current gravity source (patched conics).
    pub dominant: &'static Body,
    /// Orbit around `dominant`; meaningful while `mode == Rails`.
    pub elements: Elements,
    /// Game time, s.
    pub t: f64,
}

impl RailsFlight {
    /// A vessel starting in physics flight around `dominant`.
    pub fn new(vessel: Vessel, state: VesselState, dominant: &'static Body) -> Self {
        Self {
            vessel,
            state,
            mode: FlightMode::Physics,
            dominant,
            elements: Elements {
                a_m: 0.0,
                e: 0.0,
                inc_rad: 0.0,
                lan_rad: 0.0,
                argp_rad: 0.0,
                m0_rad: 0.0,
                epoch_s: 0.0,
            },
            t: 0.0,
        }
    }

    /// A vessel already coasting on rails around `dominant` at time `t`.
    pub fn on_rails(vessel: Vessel, elements: Elements, dominant: &'static Body, t: f64) -> Self {
        let st = orbit::propagate(&elements, dominant.mu, t);
        let mut state = VesselState::default();
        state.pos = st.pos;
        state.vel = st.vel;
        Self {
            vessel,
            state,
            mode: FlightMode::Rails,
            dominant,
            elements,
            t,
        }
    }

    /// Altitude above the dominant body's surface, m.
    pub fn altitude_m(&self) -> f64 {
        self.state.altitude_m(self.dominant)
    }

    /// Position/velocity of `body` relative to Kerbin at time `t`.
    /// Kerbin itself is the origin (its solar orbit is not modeled yet).
    pub fn body_state(body: &Body, t: f64) -> StateVec {
        if body.orbit_a_m <= 0.0 {
            StateVec {
                pos: [0.0; 3],
                vel: [0.0; 3],
            }
        } else {
            orbit::propagate(&orbit::moon_elements(body), KERBIN.mu, t)
        }
    }

    /// Vessel state relative to `body` at the current time, chaining
    /// through Kerbin when `body` is not the dominant one.
    pub fn state_relative_to(&self, body: &Body) -> StateVec {
        if body.name == self.dominant.name {
            return StateVec {
                pos: self.state.pos,
                vel: self.state.vel,
            };
        }
        let dom = Self::body_state(self.dominant, self.t);
        let pos_kerb = [
            self.state.pos[0] + dom.pos[0],
            self.state.pos[1] + dom.pos[1],
            self.state.pos[2] + dom.pos[2],
        ];
        let vel_kerb = [
            self.state.vel[0] + dom.vel[0],
            self.state.vel[1] + dom.vel[1],
            self.state.vel[2] + dom.vel[2],
        ];
        let b = Self::body_state(body, self.t);
        StateVec {
            pos: [
                pos_kerb[0] - b.pos[0],
                pos_kerb[1] - b.pos[1],
                pos_kerb[2] - b.pos[2],
            ],
            vel: [
                vel_kerb[0] - b.vel[0],
                vel_kerb[1] - b.vel[1],
                vel_kerb[2] - b.vel[2],
            ],
        }
    }

    /// Advance one fixed tick.
    pub fn tick(&mut self, input: &ControlInput) {
        self.t += flight::DT;
        // An engine burn takes the vessel off rails (KSP-like): thrust
        // demands integration; analytic propagation cannot express it.
        if self.mode == FlightMode::Rails && self.vessel.has_thrust() && input.throttle > 0.0 {
            self.mode = FlightMode::Physics;
        }
        match self.mode {
            FlightMode::Physics => {
                flight::step(&mut self.vessel, &mut self.state, input, self.dominant);
                self.maybe_to_rails();
            }
            FlightMode::Rails => {
                let st = orbit::propagate(&self.elements, self.dominant.mu, self.t);
                self.state.pos = st.pos;
                self.state.vel = st.vel;
                self.maybe_to_physics();
                self.update_soi();
            }
        }
    }

    /// Jump game time forward (time-warp helper). On rails the state is
    /// re-propagated analytically; intermediate SOI/atmosphere checks are
    /// skipped — safe only while the orbit stays clear of both. In physics
    /// mode this ticks through at DT.
    pub fn jump_to(&mut self, t_target: f64) {
        assert!(
            t_target >= self.t,
            "jump backwards: {} -> {}",
            self.t,
            t_target
        );
        if self.mode == FlightMode::Rails {
            self.t = t_target;
            let st = orbit::propagate(&self.elements, self.dominant.mu, self.t);
            self.state.pos = st.pos;
            self.state.vel = st.vel;
        } else {
            let idle = ControlInput {
                throttle: 0.0,
                pitch_cmd: 0.0,
                sas_target: None,
            };
            while self.t < t_target {
                self.tick(&idle);
            }
        }
    }

    /// Adopt the current state vector as a new orbit around `dominant`.
    fn re_determine(&mut self) {
        self.elements =
            orbit::elements_from_state(self.state.pos, self.state.vel, self.dominant.mu);
        self.elements.epoch_s = self.t;
    }

    fn maybe_to_rails(&mut self) {
        if self.altitude_m() <= self.dominant.atmo_top_m {
            return;
        }
        if self.vessel.thrusting() {
            return;
        }
        let el = orbit::elements_from_state(self.state.pos, self.state.vel, self.dominant.mu);
        if el.e >= 1.0 - 1e-9 || el.a_m <= 0.0 {
            return; // unbound: stay on physics (hyperbolic rails later)
        }
        self.elements = el;
        self.elements.epoch_s = self.t;
        self.mode = FlightMode::Rails;
    }

    fn maybe_to_physics(&mut self) {
        if self.altitude_m() < self.dominant.atmo_top_m {
            self.mode = FlightMode::Physics;
        }
    }

    /// Patched-conic SOI check (rails only). Moons first, then the exit
    /// from the current dominant moon. Kerbin-SOI exit not modeled yet.
    fn update_soi(&mut self) {
        let dom_state = Self::body_state(self.dominant, self.t);
        let pos_kerb = [
            self.state.pos[0] + dom_state.pos[0],
            self.state.pos[1] + dom_state.pos[1],
            self.state.pos[2] + dom_state.pos[2],
        ];
        let vel_kerb = [
            self.state.vel[0] + dom_state.vel[0],
            self.state.vel[1] + dom_state.vel[1],
            self.state.vel[2] + dom_state.vel[2],
        ];

        // Enter a moon's SOI (skip the current dominant body).
        for moon in [&MUN, &MINMUS] {
            if moon.name == self.dominant.name {
                continue;
            }
            let ms = Self::body_state(moon, self.t);
            if dist3(pos_kerb, ms.pos) < moon.soi_m {
                self.switch_dominant(
                    moon,
                    [
                        pos_kerb[0] - ms.pos[0],
                        pos_kerb[1] - ms.pos[1],
                        pos_kerb[2] - ms.pos[2],
                    ],
                    [
                        vel_kerb[0] - ms.vel[0],
                        vel_kerb[1] - ms.vel[1],
                        vel_kerb[2] - ms.vel[2],
                    ],
                );
                return;
            }
        }

        // Exit the dominant moon's SOI -> back to Kerbin.
        if self.dominant.orbit_a_m > 0.0 && dist3(self.state.pos, [0.0; 3]) > self.dominant.soi_m {
            self.switch_dominant(
                &KERBIN,
                [
                    self.state.pos[0] + dom_state.pos[0],
                    self.state.pos[1] + dom_state.pos[1],
                    self.state.pos[2] + dom_state.pos[2],
                ],
                [
                    self.state.vel[0] + dom_state.vel[0],
                    self.state.vel[1] + dom_state.vel[1],
                    self.state.vel[2] + dom_state.vel[2],
                ],
            );
        }
    }

    fn switch_dominant(&mut self, body: &'static Body, pos: [f64; 3], vel: [f64; 3]) {
        self.dominant = body;
        self.state.pos = pos;
        self.state.vel = vel;
        self.re_determine();
        // Unbound relative to the new body (flyby capture): rails don't
        // support e >= 1 yet — integrate the flyby on physics until the
        // hyperbolic rails land (later M2 chunk).
        if self.elements.e >= 1.0 {
            self.mode = FlightMode::Physics;
        }
    }
}

fn dist3(a: [f64; 3], b: [f64; 3]) -> f64 {
    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

#[cfg(test)]
fn norm3(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bodies::{KERBIN, MUN};
    use crate::maneuver::{self, ManeuverNode};
    use crate::orbit;
    use crate::vessel::{template_rocket, template_rocket_orbital};

    const TWO_PI: f64 = 2.0 * std::f64::consts::PI;

    fn idle() -> ControlInput {
        ControlInput {
            throttle: 0.0,
            pitch_cmd: 0.0,
            sas_target: None,
        }
    }

    #[test]
    fn circular_orbit_goes_on_rails_and_stays() {
        // 100 km circular parking orbit: above the atmosphere top, bound.
        let el = orbit::circular_equatorial(700_000.0, 0.0, 0.0);
        let mut f = RailsFlight::on_rails(template_rocket("t"), el, &KERBIN, 0.0);
        for _ in 0..5_000 {
            f.tick(&idle());
        }
        assert_eq!(f.mode, FlightMode::Rails);
        assert_eq!(f.dominant.name, "Kerbin");
        // Altitude stable (circular, no drag on rails).
        assert!(
            (f.altitude_m() - 100_000.0).abs() < 1.0,
            "alt = {}",
            f.altitude_m()
        );
    }

    #[test]
    fn suborbital_switches_to_rails_then_back_to_physics() {
        // State vector at 71 km altitude with slightly sub-circular
        // horizontal speed: bound, apoapsis just above the atmosphere top.
        let mut s = VesselState::default();
        s.pos = [671_000.0, 0.0, 0.0];
        s.vel = [0.0, 2_250.0, 0.0];
        let mut f = RailsFlight::new(template_rocket("t"), s, &KERBIN);
        f.tick(&idle()); // above 70 km, no thrust -> rails
        assert_eq!(f.mode, FlightMode::Rails);
        // Coast until it falls back below the atmosphere top.
        let mut ticks = 0;
        while f.mode == FlightMode::Rails && ticks < 200_000 {
            f.tick(&idle());
            ticks += 1;
        }
        assert_eq!(f.mode, FlightMode::Physics, "never re-entered");
        assert!(ticks < 200_000);
    }

    #[test]
    fn engine_burn_takes_vessel_off_rails() {
        let el = orbit::circular_equatorial(700_000.0, 0.0, 0.0);
        let mut v = template_rocket("t");
        v.fire_stage(); // ignite engine 1
        let mut f = RailsFlight::on_rails(v, el, &KERBIN, 0.0);
        let input = ControlInput {
            throttle: 1.0,
            pitch_cmd: 0.0,
            sas_target: Some(0.0),
        };
        f.tick(&input);
        assert_eq!(f.mode, FlightMode::Physics);
    }

    #[test]
    fn soi_capture_of_mun_via_planned_hohmann() {
        // Parked at 680 km: plan a Hohmann to Mun's orbit, coast to the
        // departure window, burn, and coast into Mun's SOI.
        let park = orbit::circular_equatorial(680_000.0, 0.0, 0.0);
        let mut f = RailsFlight::on_rails(template_rocket("t"), park, &KERBIN, 0.0);
        let plan = maneuver::hohmann_plan(680_000.0, MUN.orbit_a_m, KERBIN.mu);
        let n_mun = orbit::mean_motion(MUN.orbit_a_m, KERBIN.mu);
        let n_v = orbit::mean_motion(680_000.0, KERBIN.mu);
        let phase_req = maneuver::required_phase_angle(n_mun, plan.transfer_time_s);
        let mun0 = maneuver::mean_angle(&orbit::moon_elements(&MUN), KERBIN.mu, 0.0);
        let t_dep = maneuver::next_departure_time(0.0, mun0, phase_req, n_mun, n_v);

        // Coast to the departure window, then fire the departure burn.
        f.jump_to(t_dep);
        let node = ManeuverNode {
            ut_s: f.t,
            prograde: plan.dv1_mps,
            ..Default::default()
        };
        f.elements = maneuver::apply_node(&f.elements, KERBIN.mu, &node);

        // Coast (jump near arrival, then tick) until Mun's SOI captures.
        let t_arr = f.t + plan.transfer_time_s;
        f.jump_to(t_arr - 8_000.0);
        let mut captured = false;
        let mut cap_t = 0.0;
        let mut cap_d = f64::MAX;
        let mut cap_v = f64::MAX;
        while f.t < t_arr + 5_000.0 {
            f.tick(&idle());
            if f.dominant.name == "Mun" {
                captured = true;
                let rel = f.state_relative_to(&MUN);
                cap_t = f.t;
                cap_d = norm3(rel.pos);
                cap_v = norm3(rel.vel);
                break;
            }
        }
        assert!(captured, "never captured by Mun (t = {:.0})", f.t);
        assert!(cap_d < MUN.soi_m, "capture dist {cap_d}");
        // Hyperbolic excess at Mun is modest (sub-km/s).
        assert!(cap_v < 1_500.0, "v_rel = {cap_v}");
        eprintln!("Mun capture: t = {cap_t:.0} s, dist = {cap_d:.0} m, v_rel = {cap_v:.1} m/s");
    }

    /// Fuel of the (still attached) part named `name`, 0 if dropped.
    fn fuel_of(v: &Vessel, name: &str) -> f64 {
        v.parts
            .iter()
            .find(|p| p.def.name == name)
            .map(|p| p.fuel_kg)
            .unwrap_or(0.0)
    }

    #[test]
    fn full_mission_launch_to_mun_soi() {
        // The complete M2 demo chain: launch, gravity turn, circularize,
        // stage away dead hardware, plan + burn a Hohmann to Mun, coast,
        // and get captured by Mun's SOI.
        let v = template_rocket_orbital("Nex-2");
        let mut f = RailsFlight::new(v, VesselState::on_pad(), &KERBIN);
        f.vessel.fire_stage(); // stage 1 ignition at liftoff

        // Ascent targets. 80 km (was 100 km): under the decoded stock
        // atmosphere (1.4-2.5x denser at 5-40 km than the old exponential)
        // a lower parking orbit is both cheaper to reach and cheaper to
        // round out, and the cutoff gate opens earlier with more fuel left.
        const TARGET_APO_ALT: f64 = 80_000.0;
        let mut phase: u8 = 0; // 0 ascent, 1 coast, 2 circularize, 3 done
        let mut t = 0.0f64;
        let mut max_alt = 0.0f64;
        let mut last_phase = 0u8;
        let mut tick_count = 0u32;

        while t < 2_400.0 {
            let s = &f.state;
            let alt = s.altitude_m(&KERBIN);
            let el = orbit::elements_from_state(s.pos, s.vel, KERBIN.mu);
            let apo_alt = orbit::apoapsis_alt_m(&el, &KERBIN);
            let peri_alt = orbit::periapsis_alt_m(&el, &KERBIN);
            let radial_vel = s.vel[0] * s.pos[0] + s.vel[1] * s.pos[1] + s.vel[2] * s.pos[2];
            let fuel = f.vessel.total_fuel();
            let vel = s.vel; // Copy before the mutable tick borrow

            // Staging by fuel thresholds (the bottom-up pool drains
            // S3-14400 #1 -> #2 -> S3-7200 -> S3-3600, so thresholds
            // protect the upper tanks).
            if fuel_of(&f.vessel, "Kerbodyne S3-14400 Fuel Tank") <= 50.0
                && f.vessel.next_stage == 2
            {
                eprintln!(
                    "[diag] t={t:.1} STAGE2 alt={alt:.0} v={:.0} apo={apo_alt:.0} peri={peri_alt:.0}",
                    norm3(vel),
                );
                f.vessel.fire_stage(); // drop stage 1, light Wolfhound #1
            }
            if fuel_of(&f.vessel, "Kerbodyne S3-14400 Fuel Tank (2)") <= 50.0
                && f.vessel.next_stage == 3
            {
                eprintln!(
                    "[diag] t={t:.1} STAGE3 alt={alt:.0} v={:.0} apo={apo_alt:.0} peri={peri_alt:.0}",
                    norm3(vel),
                );
                f.vessel.fire_stage(); // drop stage 2, light the orbital Wolfhound
            }
            if fuel_of(&f.vessel, "Kerbodyne S3-7200 Fuel Tank") <= 50.0 && f.vessel.next_stage == 4
            {
                eprintln!(
                    "[diag] t={t:.1} STAGE4 alt={alt:.0} v={:.0} apo={apo_alt:.0} peri={peri_alt:.0}",
                    norm3(vel),
                );
                f.vessel.fire_stage(); // drop stage 3, light the Cheetah
            }

            // Guidance: KSP-style ascent profile — burn through the lower
            // stages on a gravity turn, cut to coast once the orbital
            // stage is lit and the target apoapsis is reached, then
            // circularize at apoapsis. Pitch is the inertial nose angle
            // from +X (see flight.rs), so "prograde" = the velocity
            // direction, tracked every tick like a KSP prograde marker.
            let prograde_pitch = s.vel[1].atan2(s.vel[0]);
            let (pitch_target, throttle) = match phase {
                0 => {
                    // Progressive gravity turn: hold vertical until ~1 km /
                    // 60 m/s, then pitch over in proportion to speed,
                    // reaching near-horizontal by ~1.1 km/s. Velocity-based
                    // (not altitude-based) so it adapts to this stack's high
                    // TWR. (A faster 750 ramp was measured worse after the
                    // atmosphere port — steering losses in the denser air
                    // cost ~900 kg of cutoff margin.)
                    let v = norm3(vel);
                    let pitch = if alt < 1_000.0 || v < 60.0 {
                        0.0
                    } else {
                        (1.45 * ((v - 60.0) / 1_040.0)).clamp(0.0, 1.45)
                    };
                    // Cut to coast only when the circularization stage is
                    // lit (stage 4) AND apoapsis >= target AND the rocket
                    // is flying nearly horizontally. A round orbit at
                    // cutoff is what makes the apoapsis circularization burn
                    // cheap; cutting off still-climbing (steep) leaves an
                    // e~0.98 orbit that costs ~2 km/s to round out.
                    let rp = (s.pos[0] * s.pos[0] + s.pos[1] * s.pos[1]).sqrt();
                    let v_rad = (vel[0] * s.pos[0] + vel[1] * s.pos[1]) / rp;
                    let v_tan = (-vel[0] * s.pos[1] + vel[1] * s.pos[0]) / rp;
                    let round = v_tan > 0.0 && v_rad * v_rad < 0.2 * v_tan * v_tan;
                    if f.vessel.next_stage >= 5 && apo_alt >= TARGET_APO_ALT && round {
                        phase = 1; // round orbit at target: coast
                    }
                    (pitch, 1.0)
                }
                1 => {
                    // Coast to apoapsis; align for the circularization
                    // burn (attitude is free on rails).
                    if radial_vel <= 0.0 && alt > 50_000.0 {
                        phase = 2;
                    }
                    (prograde_pitch, 0.0)
                }
                2 => {
                    // Circularization: prograde at apoapsis. Cut when the
                    // speed reaches the circular speed at the current
                    // altitude — at that instant peri ≈ apo ≈ r, so the
                    // orbit is circular by construction. (The old
                    // `peri >= apo - 3 km` cutoff was geometrically fragile:
                    // the peri/apo crossing happens inside a ~2.5 m/s
                    // speed window, and once v passes v_circ the burn point
                    // flips from apoapsis to periapsis and apo starts
                    // running away — measured: the 3 km window was missed
                    // by 500 m at one 0.2 s sample, apo then ran to 347 km
                    // while peri stalled at 100 km.)
                    let r =
                        (s.pos[0] * s.pos[0] + s.pos[1] * s.pos[1] + s.pos[2] * s.pos[2]).sqrt();
                    let v_circ = (KERBIN.mu / r).sqrt();
                    if norm3(vel) >= v_circ {
                        eprintln!(
                            "[diag] CIRC-DONE t={t:.1} v={:.0} v_circ={v_circ:.0} \
                             apo={apo_alt:.0} peri={peri_alt:.0} fuel={fuel:.0}",
                            norm3(vel),
                        );
                        phase = 3;
                    }
                    (prograde_pitch, 1.0)
                }
                _ => (prograde_pitch, 0.0),
            };
            let input = ControlInput {
                throttle,
                pitch_cmd: 0.0,
                sas_target: Some(pitch_target),
            };
            f.tick(&input);
            t += flight::DT;
            max_alt = max_alt.max(alt);

            // Diagnostics: phase transitions + periodic ascent state.
            if phase != last_phase {
                eprintln!(
                    "[diag] t={t:.1} PHASE {last_phase}->{phase} alt={alt:.0} apo={apo_alt:.0} \
                     peri={peri_alt:.0} fuel={fuel:.0} stage={}",
                    f.vessel.next_stage,
                );
                last_phase = phase;
            }
            tick_count += 1;

            if phase == 3 && f.mode == FlightMode::Rails {
                break;
            }
        }

        eprintln!(
            "ascent: t = {t:.0} s, max_alt = {max_alt:.0} m, phase = {phase}, \
             mode = {:?}, apo = {:.0} m, peri = {:.0} m, fuel = {:.0} kg",
            f.mode,
            orbit::apoapsis_alt_m(&f.elements, &KERBIN),
            orbit::periapsis_alt_m(&f.elements, &KERBIN),
            f.vessel.total_fuel(),
        );
        assert_eq!(phase, 3, "never circularized (max_alt {max_alt:.0} m)");
        assert_eq!(f.mode, FlightMode::Rails);
        assert_eq!(f.dominant.name, "Kerbin");
        let r1 = f.elements.a_m;
        assert!(
            r1 - KERBIN.radius_m > 60_000.0,
            "parking orbit too low: {} m",
            r1 - KERBIN.radius_m
        );

        // ---- Hohmann to Mun ----
        let plan = maneuver::hohmann_plan(r1, MUN.orbit_a_m, KERBIN.mu);
        let n_mun = orbit::mean_motion(MUN.orbit_a_m, KERBIN.mu);
        let n_v = orbit::mean_motion(r1, KERBIN.mu);
        let phase_req = maneuver::required_phase_angle(n_mun, plan.transfer_time_s);
        let mun_ang = maneuver::true_angle(&orbit::moon_elements(&MUN), KERBIN.mu, f.t);
        let v_ang = maneuver::true_angle(&f.elements, KERBIN.mu, f.t);
        let phase_now = (mun_ang - v_ang).rem_euclid(TWO_PI);
        let t_dep = maneuver::next_departure_time(f.t, phase_now, phase_req, n_mun, n_v);
        f.jump_to(t_dep);
        let node = ManeuverNode {
            ut_s: f.t,
            prograde: plan.dv1_mps,
            ..Default::default()
        };
        f.elements = maneuver::apply_node(&f.elements, KERBIN.mu, &node);
        // Direct prediction check: propagate the new orbit and Mun to the
        // planned arrival time and compare.
        {
            let t_chk = f.t + plan.transfer_time_s;
            let st = orbit::propagate(&f.elements, KERBIN.mu, t_chk);
            let mun = orbit::propagate(&orbit::moon_elements(&MUN), KERBIN.mu, t_chk);
            let d = [
                st.pos[0] - mun.pos[0],
                st.pos[1] - mun.pos[1],
                st.pos[2] - mun.pos[2],
            ];
            eprintln!(
                "post-burn: a = {:.0}, e = {:.4}, apo = {:.0}, peri = {:.0}, argp = {:.3}; \
                 predicted arrival: vessel r = {:.0} ang = {:.3}, Mun r = {:.0} ang = {:.3}, \
                 dist = {:.0} m",
                f.elements.a_m,
                f.elements.e,
                orbit::apoapsis_m(&f.elements),
                orbit::periapsis_m(&f.elements),
                f.elements.argp_rad,
                norm3(st.pos),
                st.pos[1].atan2(st.pos[0]),
                norm3(mun.pos),
                mun.pos[1].atan2(mun.pos[0]),
                norm3(d)
            );
        }

        // Coast (jump near arrival, then tick) until Mun's SOI captures.
        let t_arr = f.t + plan.transfer_time_s;
        f.jump_to(t_arr - 8_000.0);
        let mut captured = false;
        let mut cap_t = 0.0;
        let mut cap_d = f64::MAX;
        let mut cap_v = f64::MAX;
        while f.t < t_arr + 5_000.0 {
            f.tick(&idle());
            if f.dominant.name == "Mun" {
                captured = true;
                let rel = f.state_relative_to(&MUN);
                cap_t = f.t;
                cap_d = norm3(rel.pos);
                cap_v = norm3(rel.vel);
                break;
            }
        }
        eprintln!(
            "mission: launch->orbit ok; Mun capture t = {cap_t:.0} s, \
             r = {cap_d:.0} m (SOI {:.0}), v_rel = {cap_v:.0} m/s",
            MUN.soi_m
        );
        assert!(captured, "never captured by Mun (t = {:.0})", f.t);
        assert!(cap_d < MUN.soi_m);
        assert!(cap_v < 1_500.0, "v_rel = {cap_v}");
    }
}
