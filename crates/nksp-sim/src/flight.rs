//! M2 flight physics: rigid body, spherical gravity of an arbitrary body,
//! KSP exponential atmosphere per body, staging-driven thrust.
//!
//! Intentional simplifications (documented, revisited in later milestones):
//! - Planar attitude: the vessel stays in the launch plane (X-Y). Full 3D
//!   attitude control arrives later in M2.
//! - Body rotation ignored in physics (the pad is inertially fixed).
//! - Rigid body: no per-part joints or flex (M3+).
//! - Thrust acts along the body axis only; control authority comes from
//!   reaction wheels (torque-limited) plus aerodynamic CoP/CoM stability.
//! - Fixed 50 Hz tick; semi-implicit Euler integration.
//!
//! On-rails (Kepler) flight, the Physics<->Rails mode machine and patched-conic
//! SOI transitions live in `crate::rails`.

use crate::bodies::{Body, KERBIN};
use crate::vessel::Vessel;

/// Physics tick rate, Hz.
pub const TICK_HZ: f64 = 50.0;
/// Fixed physics timestep, s.
pub const DT: f64 = 1.0 / TICK_HZ;

/// Reaction-wheel control authority, N·m. Gamey-strong for the M1 demo;
/// per-part values come with the part catalog.
pub const CONTROL_TORQUE_MAX: f64 = 5.0e5;

/// SAS attitude-hold PD gains. Kp = Kd = 4 gives critical damping (ζ = 1),
/// ω_n = 2 rad/s.
const SAS_KP: f64 = 4.0;
const SAS_KD: f64 = 4.0;

/// Kinematic state of a vessel.
#[derive(Clone, Copy, Debug, Default)]
pub struct VesselState {
    /// Position from Kerbin's center, body-fixed frame, m.
    pub pos: [f64; 3],
    /// Velocity, m/s.
    pub vel: [f64; 3],
    /// Pitch from local vertical, rad; positive tilts toward +Y (downrange).
    pub pitch: f64,
    /// Pitch rate, rad/s.
    pub pitch_rate: f64,
}

impl VesselState {
    /// At rest on the equatorial Kerbin pad: position (R, 0, 0), nose up.
    pub fn on_pad() -> Self {
        Self {
            pos: [KERBIN.radius_m, 0.0, 0.0],
            vel: [0.0; 3],
            pitch: 0.0,
            pitch_rate: 0.0,
        }
    }

    /// Altitude above the surface of `body`, m.
    pub fn altitude_m(&self, body: &Body) -> f64 {
        norm3(self.pos) - body.radius_m
    }

    /// True while touching (or below) the surface of `body`.
    pub fn grounded(&self, body: &Body) -> bool {
        self.altitude_m(body) <= 0.0
    }
}

fn norm3(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Control inputs for one tick.
#[derive(Clone, Copy, Debug, Default)]
pub struct ControlInput {
    /// Throttle command, 0..=1.
    pub throttle: f64,
    /// Manual pitch command, -1..1 (torque authority). Ignored while the SAS
    /// holds a target.
    pub pitch_cmd: f64,
    /// SAS target pitch from vertical, rad. `None` = SAS off (manual only).
    pub sas_target: Option<f64>,
}

/// Advance the simulation by one fixed tick (1/50 s) around `body`.
pub fn step(v: &mut Vessel, s: &mut VesselState, input: &ControlInput, body: &Body) {
    v.throttle = input.throttle.clamp(0.0, 1.0);

    let r_len = norm3(s.pos);
    let alt = r_len - body.radius_m;

    // --- Atmosphere (real stock curves) + engine Isp interpolation ---
    let rho = crate::atmosphere_density_body(alt, body);
    // Stock engine model (ModuleEngine, decompiled): Isp = the engine's
    // `atmosphereCurve`.Evaluate(staticPressureAtm), where
    // staticPressureAtm = GetPressure(alt) · 0.009869232667160128
    // (= P_kPa / 101.325). Isp is driven by PRESSURE, not density ratio.
    // Set before the burn so this tick's consumption uses the current Isp.
    // With the 2-point (SL, vacuum) stand-in curves that reduces to linear
    // interpolation clamped to [0, 1] — the real curves' third key (3 atm,
    // Isp → ~0) is unreachable on Kerbin: sea level is the pressure max.
    // Airless bodies: ratio 0 → vacuum Isp.
    v.atm_ratio = match body.atmo {
        Some(spec) => crate::atmo::pressure_atm(spec, alt).clamp(0.0, 1.0),
        None => 0.0,
    };

    // Burn fuel so flameouts take effect this tick.
    v.consume_fuel(DT);

    let m = v.mass_kg();
    if m <= 0.0 {
        return;
    }
    // --- M4 landing: a landed/splashdown/destroyed vessel rests. Legs
    // keep animating; a landed vessel lifts off when its engines
    // out-thrust local weight (KSP behaviour); splashdown vessels rest
    // until recovered (future M4 chunk). Destroyed vessels stay gone.
    if v.landed || v.splashed || v.destroyed {
        crate::landing::step_legs(v, DT);
        if v.landed {
            let weight = m * body.mu / (r_len * r_len);
            if v.thrust_n() * v.throttle <= weight {
                return;
            }
            v.landed = false; // liftoff
        } else {
            return;
        }
    }
    let com = v.com_y();
    let cop = v.cop_y();
    // --- M4 parachutes: advance the deployment state machine before drag
    // is summed (deployed chutes override their part's drag in `cda()`).
    crate::parachutes::step_parachutes(v, v.atm_ratio, alt, norm3(s.vel));
    crate::landing::step_legs(v, DT);
    let cda = v.cda();
    let inertia = v.inertia_pitch();
    if inertia <= 0.0 {
        return;
    }

    let up_hat = [s.pos[0] / r_len, s.pos[1] / r_len, s.pos[2] / r_len];

    // Body axis (nose direction) in the launch plane.
    let body_up = [s.pitch.cos(), s.pitch.sin(), 0.0];

    // --- Gravity: F = -m·μ/r³·r ---
    let k = body.mu / (r_len * r_len * r_len);
    let mut force = [-k * m * s.pos[0], -k * m * s.pos[1], -k * m * s.pos[2]];
    let mut torque = 0.0;

    // --- Drag: ½ρv²·CdA opposing the relative wind, applied at the CoP ---
    let v_len = norm3(s.vel);
    if rho > 0.0 && v_len > 1e-6 {
        let drag_mag = 0.5 * rho * v_len * v_len * cda;
        let v_hat = [s.vel[0] / v_len, s.vel[1] / v_len, s.vel[2] / v_len];
        let f_drag = [
            -drag_mag * v_hat[0],
            -drag_mag * v_hat[1],
            -drag_mag * v_hat[2],
        ];
        force[0] += f_drag[0];
        force[1] += f_drag[1];
        force[2] += f_drag[2];
        // Aerodynamic restoring torque about the CoM: lever arm (CoP − CoM)
        // along the body axis. Stable when CoP is aft of (below) CoM.
        let u_cross_f = body_up[0] * f_drag[1] - body_up[1] * f_drag[0];
        torque += (cop - com) * u_cross_f;
    }

    // --- M4 heating: convective/radiative part temperatures, heat-shield
    // ablation, damage above each part's stock maxTemp (heating.rs).
    // Ambient = local air temperature where an atmosphere exists; deep-space
    // background (0 K) otherwise. Destroyed parts are reported but removal is
    // left to the caller (staging indices interact).
    let t_amb = match body.atmo {
        Some(spec) => crate::atmo::temperature_k(spec, alt),
        None => 0.0,
    };
    let _heat = crate::heating::step_thermal(&mut v.parts, rho, v_len, t_amb, DT);

    // --- Thrust: along the body axis, applied at the base (no torque when aligned) ---
    let thrust = v.thrust_n() * v.throttle;
    force[0] += thrust * body_up[0];
    force[1] += thrust * body_up[1];

    // --- Control torque (reaction wheels) ---
    let tau_ctrl = match input.sas_target {
        Some(target) => {
            let t = inertia * (SAS_KP * (target - s.pitch) - SAS_KD * s.pitch_rate);
            t.clamp(-CONTROL_TORQUE_MAX, CONTROL_TORQUE_MAX)
        }
        None => {
            (input.pitch_cmd * CONTROL_TORQUE_MAX).clamp(-CONTROL_TORQUE_MAX, CONTROL_TORQUE_MAX)
        }
    };
    torque += tau_ctrl;

    // --- Ground contact: normal force cancels any inward force component ---
    if alt <= 0.0 {
        let f_rad = dot3(force, up_hat);
        if f_rad < 0.0 {
            force[0] -= f_rad * up_hat[0];
            force[1] -= f_rad * up_hat[1];
            force[2] -= f_rad * up_hat[2];
        }
    }

    // --- Integrate (semi-implicit Euler) ---
    let inv_m = 1.0 / m;
    for i in 0..3 {
        s.vel[i] += force[i] * inv_m * DT;
        s.pos[i] += s.vel[i] * DT;
    }
    s.pitch_rate += torque / inertia * DT;
    s.pitch = (s.pitch + s.pitch_rate * DT).clamp(-std::f64::consts::PI, std::f64::consts::PI);
    s.pitch_rate = s.pitch_rate.clamp(-3.0, 3.0);

    // --- Ground constraints after integration ---
    let r_new = norm3(s.pos);
    if r_new < body.radius_m {
        let scale = body.radius_m / r_new;
        s.pos = [s.pos[0] * scale, s.pos[1] * scale, s.pos[2] * scale];
        let uh = [
            s.pos[0] / body.radius_m,
            s.pos[1] / body.radius_m,
            s.pos[2] / body.radius_m,
        ];
        // Cancel inward radial velocity, apply tangential pad friction.
        let vr = dot3(s.vel, uh);
        // M4 landing: resolve contact at the impact speed (the inward
        // radial velocity) before the constraint cancels it. Ocean
        // detection (alt < 0 → Splashdown) needs the M6 terrain/ocean
        // mask — on the bare sphere every contact resolves as
        // Landed/Exploded (landing.rs documents this).
        if !(v.landed || v.splashed || v.destroyed) {
            let impact = (-vr).max(0.0);
            match crate::landing::resolve_touchdown(v, 0.0, impact) {
                crate::landing::Touchdown::Landed => v.landed = true,
                crate::landing::Touchdown::Splashdown => v.splashed = true,
                crate::landing::Touchdown::Exploded => v.destroyed = true,
            }
        }
        let vr_out = vr.max(0.0);
        let fric = (1.0 - 5.0 * DT).max(0.0);
        for i in 0..3 {
            let vt = s.vel[i] - vr * uh[i];
            s.vel[i] = vt * fric + uh[i] * vr_out;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bodies::KERBIN;
    use crate::vessel::template_rocket;

    #[test]
    fn staging_drops_and_ignites() {
        let mut v = template_rocket("test");
        let n0 = v.parts.len();
        v.fire_stage(); // stage 1: ignites engine 1, drops nothing
        assert_eq!(v.parts.len(), n0);
        assert!(v.parts.iter().any(|p| p.ignited));
        let m0 = v.mass_kg();
        v.fire_stage(); // stage 2: drops first stage, ignites engine 2
        assert!(v.parts.len() < n0);
        assert!(v.mass_kg() < m0);
        assert!(v.parts.iter().any(|p| p.ignited && p.def.engine.is_some()));
    }

    #[test]
    fn engine_flames_out_dry() {
        let mut v = template_rocket("test");
        v.fire_stage(); // ignite engine 1
        v.throttle = 1.0;
        for _ in 0..(200 * 50) {
            v.consume_fuel(DT);
        }
        assert!(!v.parts.iter().any(|p| p.ignited));
        let tank = v
            .parts
            .iter()
            .find(|p| p.def.name == "Rockomax Jumbo-64")
            .expect("tank still attached");
        assert_eq!(tank.fuel_kg, 0.0);
    }

    #[test]
    fn template_rocket_flies_suborbital() {
        let mut v = template_rocket("Nex-1");
        let mut s = VesselState::on_pad();
        let mut max_alt: f64 = 0.0;
        let mut t = 0.0;
        while t < 900.0 {
            if t > 5.0 && s.grounded(&KERBIN) {
                break; // impact/splashdown
            }
            // Autopilot: KSP-style fuel-threshold staging. Staging on
            // flameout (!has_thrust) instead lets the stage-1 engine
            // cross-feed the stage-2 tank through the shared bottom-up
            // fuel pool before the stage separates.
            if v.next_stage == 1 {
                v.fire_stage(); // liftoff
            } else if v.next_stage == 2 {
                let jumbo = v
                    .parts
                    .iter()
                    .find(|p| p.def.name == "Rockomax Jumbo-64")
                    .map(|p| p.fuel_kg)
                    .unwrap_or(0.0);
                if jumbo <= 50.0 {
                    v.fire_stage(); // drop stage 1, light the Reliant
                }
            }
            // Gravity-turn program: vertical to 10 km, then 0.5 rad over.
            let input = ControlInput {
                throttle: 1.0,
                pitch_cmd: 0.0,
                sas_target: Some(if s.altitude_m(&KERBIN) > 10_000.0 {
                    0.5
                } else {
                    0.0
                }),
            };
            step(&mut v, &mut s, &input, &KERBIN);
            max_alt = max_alt.max(s.altitude_m(&KERBIN));
            t += DT;
        }
        eprintln!("apex = {max_alt:.0} m, flight time = {t:.0} s");
        assert!(max_alt >= 45_000.0, "apex only {max_alt:.0} m");
        assert!(t > 60.0);
    }
}
