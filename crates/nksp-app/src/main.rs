//! NexKSP — M3: VAB + launch demo.
//!
//! Boots into the Vehicle Assembly Builder (2D list editor over the
//! 506-part stock catalog); LAUNCH builds the vessel from `nksp_sim`'s
//! catalog and spawns the flight scene. The sim core runs at a fixed
//! 50 Hz tick. Flight controls:
//!
//! - `Space`  fire next stage
//! - `W`/`S`  SAS pitch target up/down
//! - `Shift`/`Ctrl` throttle up/down
//! - `T`      toggle SAS
//! - `G`      toggle landing gear/legs (app convenience — stock KSP
//!   binds gear to action groups, not a fixed key)
//! - `R`      run the first science experiment available for the
//!   current situation (Phase 1 #2; stock gates this on experiment
//!   parts aboard — part-bound experiments are a follow-up)
//!
//! Render mapping (M1 planar simplification): sim (downrange, radial,
//! crossrange) -> render (X, Y, Z); altitude is `pos[0] - R`. The single
//! f64->f32 crossing lives in `render_sync` (PLAN.md §5.2).

mod contracts_ui;
mod designs;
mod flight_events;
mod persistence;
mod rd_ui;
mod tracking_ui;
mod vab_ui;

use bevy::prelude::*;
use nksp_sim::bodies::KERBIN;
use nksp_sim::career::CareerState;
use nksp_sim::flight::{self, ControlInput, VesselState};
use nksp_sim::science::ScienceStore;
use nksp_sim::tech::TechState;
use nksp_sim::vessel::{Vessel, template_rocket};
use vab_ui::{GameMode, VabState};

const DT: f64 = flight::DT;

#[derive(Resource)]
struct Sim {
    vessel: Vessel,
    state: VesselState,
    accumulator: f64,
}

/// The placeholder vessel the sim carries until LAUNCH builds a real one
/// (or until a saved flight is restored at startup — Phase 1 #1).
fn placeholder_sim() -> Sim {
    Sim {
        vessel: template_rocket("Nex-1"),
        state: VesselState::on_pad(),
        accumulator: 0.0,
    }
}

#[derive(Resource)]
struct FlightControl {
    throttle: f64,
    sas_target: f64,
    sas_on: bool,
}

#[derive(Component)]
struct RocketRoot;

#[derive(Component)]
struct PartVisual;

/// Marker: every entity the flight scene spawns (ground, pad, sun, camera,
/// HUD, rocket root). Despawned wholesale when the player returns to the
/// space center — mirrors the VAB's `VabUi` marker.
#[derive(Component)]
struct FlightScene;

#[derive(Resource, Default)]
struct RenderedState {
    part_count: usize,
    ignition_sig: u64,
    visuals: Vec<Entity>,
    /// Local Y offset (m) of each visual along the rocket axis, parallel to
    /// `visuals`. World transforms are computed in `render_sync`.
    offsets: Vec<f32>,
}

#[derive(Resource)]
struct HudTexts {
    altitude: Entity,
    speed: Entity,
    mass: Entity,
    fuel: Entity,
    stage: Entity,
    control: Entity,
    /// M4: KSP-situation line (PRELAUNCH/LANDED/SPLASHDOWN/FLYING/…).
    status: Entity,
    /// M4: chute + leg deployment counts (blank when the vessel
    /// carries neither).
    gear: Entity,
    /// M4: peak part temperature (blank below 400 K).
    temp: Entity,
    /// M5: career funds (stock start 25 000).
    funds: Entity,
    /// M5: career reputation (stock start 0).
    reputation: Entity,
}

/// Sim state -> render position (the only f64->f32 crossing).
fn render_pos(s: &VesselState) -> Vec3 {
    Vec3::new(
        s.pos[1] as f32,                                // downrange -> X
        (s.pos[0] - nksp_sim::kerbin::RADIUS_M) as f32, // altitude -> Y
        s.pos[2] as f32,                                // crossrange -> Z
    )
}

/// Keep the fixed-pixel UI (laid out for a 1280x720 design space) filling
/// the physical window at any display scale factor.
///
/// Bevy multiplies every `Val::Px` by the window scale factor (bevy_ui
/// geometry), so on a 200%-scaling display the 1280x720 design overflows
/// the 640x360-logical viewport and everything right of x=640 is laid out
/// off-screen (found on the 200%-scaling PC: the VAB right panel — BUILD
/// SUMMARY, LAUNCH, R&D, DESIGN LIBRARY — was invisible). Bevy's
/// `UiScale` multiplies the camera scale factor, so setting it to
/// `1 / scale_factor` makes design px map 1:1 to physical px again.
fn sync_ui_scale(mut ui_scale: ResMut<UiScale>, windows: Query<&Window>) {
    for w in windows.iter() {
        let sf = w.scale_factor();
        if sf > 0.0 {
            let want = 1.0 / sf;
            if (ui_scale.0 - want).abs() > f32::EPSILON {
                ui_scale.0 = want;
            }
            break;
        }
    }
}

fn main() {
    // Phase 1 #1: stock KSP restores the career — and the vessel you were
    // flying — from persistent.sfs at startup, resuming into the saved
    // scene. A corrupt save warns on stderr but never bricks the app.
    let (tech, career, science, mode, sim) = match persistence::load_game_default() {
        Ok(Some(g)) if g.scene == "Flight" => {
            if let (Some(vessel), Some(state)) = (g.vessel, g.vessel_state) {
                (
                    g.tech,
                    g.career,
                    g.science,
                    GameMode::Flight,
                    Sim {
                        vessel,
                        state,
                        accumulator: 0.0,
                    },
                )
            } else {
                eprintln!("warning: saved scene is Flight but no vessel — opening the VAB");
                (
                    g.tech,
                    g.career,
                    g.science,
                    GameMode::Vab,
                    placeholder_sim(),
                )
            }
        }
        Ok(Some(g)) => (
            g.tech,
            g.career,
            g.science,
            GameMode::Vab,
            placeholder_sim(),
        ),
        Ok(None) => (
            TechState::new(),
            CareerState::new(),
            ScienceStore::new(),
            GameMode::Vab,
            placeholder_sim(),
        ),
        Err(e) => {
            eprintln!("warning: {e} — starting a fresh career");
            (
                TechState::new(),
                CareerState::new(),
                ScienceStore::new(),
                GameMode::Vab,
                placeholder_sim(),
            )
        }
    };
    // Resume the saved throttle + attitude so a resumed flight continues
    // exactly where it left off (flight::step drives the vessel throttle
    // from FlightControl every tick).
    let resume_throttle = sim.vessel.throttle;
    let resume_sas_target = sim.state.pitch;

    let mut app = App::new();
    app.add_plugins(DefaultPlugins)
        .insert_resource(sim)
        .insert_resource(FlightControl {
            throttle: resume_throttle,
            sas_target: resume_sas_target,
            sas_on: true,
        })
        .insert_resource(RenderedState::default())
        .insert_resource(mode)
        .insert_resource(VabState::default())
        // M5 career state (M5 chunk 12: restored from the save file when
        // one exists — fresh career = stock defaults, 25 000 funds,
        // 0 reputation, only the `start` tech node unlocked). The VAB
        // gates its parts list on the tech state; the flight HUD shows
        // funds/reputation.
        .insert_resource(tech)
        .insert_resource(career)
        .insert_resource(science)
        // M5 chunk 13: R&D screen state. RdHud's entities are placeholders
        // until the first setup_rd (like HudTexts after LAUNCH); the R&D
        // system no-ops outside GameMode::Rd.
        .insert_resource(rd_ui::RdState::default())
        .insert_resource(rd_ui::RdHud {
            science: Entity::PLACEHOLDER,
            detail: Entity::PLACEHOLDER,
            error: Entity::PLACEHOLDER,
        })
        // M5 chunk 14: Mission Control contract state (offers + active).
        .insert_resource(contracts_ui::ContractManager::default())
        // M5 chunk 14: Mission Control HUD entities are placeholders
        // until the screen is first opened (setup_contracts re-inserts
        // them with the real spawned entities).
        .insert_resource(contracts_ui::ContractsHud {
            status: Entity::PLACEHOLDER,
            error: Entity::PLACEHOLDER,
        })
        // M5 chunk 15: the career vessel registry (tracking station).
        .insert_resource(tracking_ui::TrackingRegistry::default())
        .insert_resource(tracking_ui::TrackingHud {
            status: Entity::PLACEHOLDER,
        })
        // Phase 1 #2: per-flight contract-milestone watch (orbit /
        // touchdown / records). Reset on every launch; a resumed
        // flight primes from its saved state instead of re-firing.
        .insert_resource(flight_events::FlightWatch::default())
        .add_systems(Startup, (setup, load_default_font))
        .add_systems(
            Update,
            (
                sync_ui_scale,
                vab_ui::vab_ui_system,
                rd_ui::rd_ui_system,
                contracts_ui::contracts_ui_system,
                tracking_ui::tracking_ui_system,
                simulate,
                flight_events::flight_watch_system,
                flight_events::science_run_system,
                update_rocket_visuals,
                render_sync,
                follow_camera,
                update_hud,
                return_to_space_center,
            )
                .chain(),
        );
    app.run();

    // Phase 1 #1: stock KSP1 saves the career — and the vessel you were
    // flying — to persistent.sfs on quit, resuming into the saved scene at
    // startup. Persist the career triple, the current scene, and (in flight)
    // the vessel + its state vector.
    let (Some(career), Some(tech), Some(science), Some(mode)) = (
        app.world().get_resource::<CareerState>(),
        app.world().get_resource::<TechState>(),
        app.world().get_resource::<ScienceStore>(),
        app.world().get_resource::<GameMode>(),
    ) else {
        return;
    };
    let scene = match *mode {
        GameMode::Flight => "Flight",
        _ => "Vab",
    };
    // Only a live flight vessel is saved; the VAB placeholder (and any
    // other non-flight mode) saves no vessel.
    let vessel = if *mode == GameMode::Flight {
        app.world()
            .get_resource::<Sim>()
            .map(|sim| persistence::flight_from_parts(&sim.vessel, &sim.state))
    } else {
        None
    };
    if let Err(e) = persistence::save_game_default(career, tech, science, scene, vessel.as_ref()) {
        eprintln!("failed to save: {e}");
    }
}

fn setup(
    mut commands: Commands,
    mode: Res<GameMode>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    commands.insert_resource(ClearColor(Srgba::hex("#87b5e5").unwrap().into()));
    // Phase 1 #1: boot into the saved scene. A resumed flight spawns the
    // flight scene; anything else opens the VAB (the space-center hub).
    if *mode == GameMode::Flight {
        setup_flight(commands, &mut meshes, &mut materials);
    } else {
        vab_ui::setup_vab(&mut commands);
    }
}

/// M6: replace Bevy's bundled `FiraMono-subset` default font with DejaVu
/// Sans. The stock subset lacks `·`, `—`, `◀`, `▶`, `…`, `→`, `×`, `±`,
/// `°`, `⚠`, `§` — they rendered as tofu (□) boxes across the UI. DejaVu
/// Sans carries full Unicode coverage. `include_bytes!` bakes the font
/// into the binary, so dev, CI, and the shipped Windows exe all behave
/// identically (no runtime asset folder to deploy).
fn load_default_font(mut fonts: ResMut<Assets<bevy::text::Font>>) {
    let dejavu =
        bevy::text::Font::from_bytes(include_bytes!("../assets/fonts/DejaVuSans.ttf").to_vec());
    // `AssetId::default()` is the slot `Handle::<Font>::default()` — i.e.
    // every `TextFont` that does not set `font:` explicitly — resolves to;
    // it is where `TextPlugin` installs the FiraMono subset.
    if fonts
        .insert(bevy::asset::AssetId::default(), dejavu)
        .is_err()
    {
        eprintln!("warning: failed to install the DejaVu Sans default font");
    }
}

/// The flight scene: world, camera, HUD. Spawned on LAUNCH.
fn setup_flight(
    mut commands: Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
) {
    // Ground (top face at y = 0).
    commands.spawn((
        FlightScene,
        Mesh3d(meshes.add(Cuboid::new(8000.0, 1.0, 8000.0))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Srgba::hex("#5a7247").unwrap().into(),
            perceptual_roughness: 1.0,
            ..default()
        })),
        Transform::from_xyz(0.0, -0.5, 0.0),
    ));

    // Launch pad mark.
    commands.spawn((
        FlightScene,
        Mesh3d(meshes.add(Cuboid::new(6.0, 0.2, 6.0))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Srgba::hex("#444444").unwrap().into(),
            ..default()
        })),
        Transform::from_xyz(0.0, 0.1, 0.0),
    ));

    // Sun.
    commands.spawn((
        FlightScene,
        DirectionalLight {
            illuminance: 4_000.0,
            ..default()
        },
        Transform::from_xyz(300.0, 500.0, 200.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));

    // Rocket root (part visuals are children, rebuilt on staging).
    commands.spawn((FlightScene, RocketRoot, Transform::default()));

    // Camera.
    commands.spawn((
        FlightScene,
        Camera3d::default(),
        Transform::from_xyz(60.0, 25.0, 90.0).looking_at(Vec3::Y * 8.0, Vec3::Y),
    ));

    // HUD.
    let mk = |s: &'static str| {
        (
            Text::new(s),
            TextFont {
                font_size: FontSize::Px(18.0),
                ..default()
            },
        )
    };
    let hud = |top: f32| {
        (
            FlightScene,
            Node {
                position_type: PositionType::Absolute,
                left: px(16.0),
                top: px(top),
                ..default()
            },
        )
    };
    let altitude = commands.spawn((mk("Altitude: 0 m"), hud(16.0))).id();
    let speed = commands.spawn((mk("Speed: 0 m/s"), hud(40.0))).id();
    let mass = commands.spawn((mk("Mass: 0 t"), hud(64.0))).id();
    let fuel = commands.spawn((mk("Fuel: 0 t"), hud(88.0))).id();
    let stage = commands.spawn((mk("Stage: 1"), hud(112.0))).id();
    let control = commands
        .spawn((mk("Throttle 100% · SAS 0°"), hud(136.0)))
        .id();
    let status = commands.spawn((mk("Status: PRELAUNCH"), hud(160.0))).id();
    let gear = commands.spawn((mk(""), hud(184.0))).id();
    let temp = commands.spawn((mk(""), hud(208.0))).id();
    let funds = commands.spawn((mk("Funds: 25 000"), hud(232.0))).id();
    let reputation = commands.spawn((mk("Reputation: 0"), hud(256.0))).id();
    let hint = commands
        .spawn((
            FlightScene,
            Text::new("Space: stage · W/S: SAS pitch · Shift/Ctrl: throttle · T: SAS · G: gear · R: experiment · B: space center"),
            TextFont {
                font_size: FontSize::Px(14.0),
                ..default()
            },
            Node {
                position_type: PositionType::Absolute,
                left: px(16.0),
                bottom: px(16.0),
                ..default()
            },
        ))
        .id();
    let _ = hint;
    commands.insert_resource(HudTexts {
        altitude,
        speed,
        mass,
        fuel,
        stage,
        control,
        status,
        gear,
        temp,
        funds,
        reputation,
    });
}

/// Phase 1 #1: return to the space center from flight (the `B` key). Mirrors
/// stock KSP's "return to space center" — the whole flight scene is despawned
/// and the VAB (the hub) is rebuilt. The career/tech/science resources
/// persist; only the transient flight scene is torn down.
fn return_to_space_center(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    mut mode: ResMut<GameMode>,
    mut rendered: ResMut<RenderedState>,
    query: Query<Entity, Or<(With<FlightScene>, With<PartVisual>)>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    if *mode != GameMode::Flight {
        return;
    }
    if !keys.just_pressed(KeyCode::KeyB) {
        return;
    }
    for entity in &query {
        commands.entity(entity).despawn_children();
        commands.entity(entity).despawn();
    }
    rendered.visuals.clear();
    rendered.part_count = 0;
    rendered.ignition_sig = 0;
    *mode = GameMode::Vab;
    vab_ui::setup_vab(&mut commands);
}

fn simulate(
    time: Res<Time>,
    mut sim: ResMut<Sim>,
    mut ctrl: ResMut<FlightControl>,
    keys: Res<ButtonInput<KeyCode>>,
    mode: Res<GameMode>,
) {
    if *mode != GameMode::Flight {
        return;
    }
    // Per-frame input (once per frame, not per tick).
    if keys.just_pressed(KeyCode::Space) {
        sim.vessel.fire_stage();
    }
    if keys.just_pressed(KeyCode::KeyT) {
        ctrl.sas_on = !ctrl.sas_on;
    }
    if keys.just_pressed(KeyCode::KeyG) {
        // G: toggle landing gear/legs (app convenience; stock KSP
        // binds gear to action groups, not a fixed key).
        let out = sim.vessel.parts.iter().any(|p| {
            p.leg_state == Some(nksp_sim::landing::LegState::Deployed)
                || p.leg_state == Some(nksp_sim::landing::LegState::Deploying)
        });
        nksp_sim::landing::toggle_legs(&mut sim.vessel, !out);
    }
    let dt = time.delta_secs().min(0.25) as f64;
    if keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight) {
        ctrl.throttle = (ctrl.throttle + dt).clamp(0.0, 1.0);
    }
    if keys.pressed(KeyCode::ControlLeft) || keys.pressed(KeyCode::ControlRight) {
        ctrl.throttle = (ctrl.throttle - dt).clamp(0.0, 1.0);
    }
    if keys.pressed(KeyCode::KeyW) {
        ctrl.sas_target = (ctrl.sas_target + 0.8 * dt).clamp(-1.3, 1.3);
    }
    if keys.pressed(KeyCode::KeyS) {
        ctrl.sas_target = (ctrl.sas_target - 0.8 * dt).clamp(-1.3, 1.3);
    }

    // Fixed-timestep simulation. Single mutable borrow, disjoint field access.
    let sim_ref = &mut *sim;
    sim_ref.accumulator += dt;
    while sim_ref.accumulator >= DT {
        let input = ControlInput {
            throttle: ctrl.throttle,
            pitch_cmd: 0.0,
            sas_target: if ctrl.sas_on {
                Some(ctrl.sas_target)
            } else {
                None
            },
        };
        flight::step(&mut sim_ref.vessel, &mut sim_ref.state, &input, &KERBIN);
        sim_ref.accumulator -= DT;
    }
}

fn update_rocket_visuals(
    mut commands: Commands,
    sim: Res<Sim>,
    mode: Res<GameMode>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut rendered: ResMut<RenderedState>,
) {
    if *mode != GameMode::Flight {
        return;
    }
    let v = &sim.vessel;
    let sig: u64 = v
        .parts
        .iter()
        .enumerate()
        .filter(|(_, p)| p.ignited)
        .map(|(i, _)| 1u64 << i)
        .sum();
    if rendered.part_count == v.parts.len() && rendered.ignition_sig == sig {
        return;
    }
    rendered.part_count = v.parts.len();
    rendered.ignition_sig = sig;

    for e in rendered.visuals.drain(..) {
        commands.entity(e).despawn();
    }
    rendered.offsets.clear();

    let mut y = 0.0f32;
    for p in v.parts.iter() {
        let len = p.def.length_m as f32;
        let rad = p.def.radius_m as f32;
        let (mesh, color) = if p.def.engine.is_some() {
            (
                meshes.add(Cylinder::new(rad, len / 2.0)),
                Srgba::hex("#3a3a3a").unwrap(),
            )
        } else if p.def.name.contains("Tank") {
            (
                meshes.add(Cylinder::new(rad, len / 2.0)),
                Srgba::hex("#e8e8e8").unwrap(),
            )
        } else if p.def.name.contains("Pod") {
            (
                meshes.add(Sphere::new(rad.max(len / 2.0))),
                Srgba::hex("#d94f2b").unwrap(),
            )
        } else {
            (
                meshes.add(Cylinder::new(rad, len / 2.0)),
                Srgba::hex("#9a9a9a").unwrap(),
            )
        };
        let mat = materials.add(StandardMaterial {
            base_color: color.into(),
            perceptual_roughness: 0.7,
            ..default()
        });
        let part_entity = commands
            .spawn((
                PartVisual,
                Mesh3d(mesh),
                MeshMaterial3d(mat),
                Transform::default(),
            ))
            .id();
        rendered.visuals.push(part_entity);
        rendered.offsets.push(y + len / 2.0);
        if p.ignited {
            let flame_mat = materials.add(StandardMaterial {
                base_color: Srgba::hex("#ff8c1a").unwrap().into(),
                ..default()
            });
            let flame_entity = commands
                .spawn((
                    PartVisual,
                    Mesh3d(meshes.add(Cone::new(rad * 0.8, 2.0))),
                    MeshMaterial3d(flame_mat),
                    Transform::default(),
                ))
                .id();
            rendered.visuals.push(flame_entity);
            rendered.offsets.push(y - 2.0);
        }
        y += len;
    }
}

fn render_sync(
    sim: Res<Sim>,
    mode: Res<GameMode>,
    rendered: Res<RenderedState>,
    mut roots: Query<&mut Transform, (With<RocketRoot>, Without<PartVisual>)>,
    mut visuals: Query<&mut Transform, (With<PartVisual>, Without<RocketRoot>)>,
) {
    if *mode != GameMode::Flight {
        return;
    }
    let s = &sim.state;
    let pos = render_pos(s);
    let rot = Quat::from_rotation_z(-s.pitch as f32);
    if let Ok(mut root_t) = roots.single_mut() {
        root_t.translation = pos;
        root_t.rotation = rot;
    }
    // Parts are unparented; place them from the root transform every frame.
    for (e, off) in rendered.visuals.iter().zip(rendered.offsets.iter()) {
        if let Ok(mut t) = visuals.get_mut(*e) {
            t.translation = pos + rot * (Vec3::Y * *off);
            t.rotation = rot;
        }
    }
}

fn follow_camera(
    sim: Res<Sim>,
    mode: Res<GameMode>,
    mut cam: Single<&mut Transform, With<Camera>>,
) {
    if *mode != GameMode::Flight {
        return;
    }
    let target = render_pos(&sim.state) + Vec3::Y * 8.0;
    cam.translation = target + Vec3::new(45.0, 18.0, 75.0);
    cam.look_at(target, Vec3::Y);
}

fn update_hud(
    sim: Res<Sim>,
    ctrl: Res<FlightControl>,
    // HudTexts only exists after LAUNCH; Option lets the system no-op
    // in VAB mode (parameter validation runs before the mode gate).
    hud: Option<Res<HudTexts>>,
    mode: Res<GameMode>,
    career: Res<CareerState>,
    mut q: Query<&mut Text>,
) {
    let Some(hud) = hud else {
        return;
    };
    if *mode != GameMode::Flight {
        return;
    }
    let v = &sim.vessel;
    let s = &sim.state;
    let speed = (s.vel[0] * s.vel[0] + s.vel[1] * s.vel[1] + s.vel[2] * s.vel[2]).sqrt();
    if let Ok(mut t) = q.get_mut(hud.altitude) {
        t.0 = format!("Altitude: {:.0} m", s.altitude_m(&KERBIN));
    }
    if let Ok(mut t) = q.get_mut(hud.speed) {
        t.0 = format!("Speed: {:.0} m/s", speed);
    }
    if let Ok(mut t) = q.get_mut(hud.mass) {
        t.0 = format!("Mass: {:.1} t", v.mass_kg() / 1000.0);
    }
    if let Ok(mut t) = q.get_mut(hud.fuel) {
        t.0 = format!("Fuel: {:.1} t", v.total_fuel() / 1000.0);
    }
    if let Ok(mut t) = q.get_mut(hud.stage) {
        t.0 = format!("Stage: {} (next)", v.next_stage.min(9));
    }
    if let Ok(mut t) = q.get_mut(hud.control) {
        t.0 = format!(
            "Throttle {:.0}% · SAS {} · target {:.0}°",
            ctrl.throttle * 100.0,
            if ctrl.sas_on { "ON" } else { "OFF" },
            ctrl.sas_target.to_degrees()
        );
    }
    // --- M4 indicators: situation, chute/leg deployment, peak temp.
    if let Ok(mut t) = q.get_mut(hud.status) {
        let alt = s.altitude_m(&KERBIN);
        let status = if v.destroyed {
            "DESTROYED"
        } else if v.splashed {
            "SPLASHDOWN"
        } else if v.landed {
            "LANDED"
        } else if alt <= 1.0 && speed < 3.0 {
            // Same rule as `save::situation`'s LANDED class — on the
            // bare sphere a resting, unflagged vessel is on the pad.
            "PRELAUNCH (pad)"
        } else {
            "FLYING"
        };
        t.0 = format!("Status: {status}");
    }
    if let Ok(mut t) = q.get_mut(hud.gear) {
        use nksp_sim::landing::LegState;
        use nksp_sim::parachutes::ChuteState;
        let chutes: Vec<ChuteState> = v.parts.iter().filter_map(|p| p.chute_state).collect();
        let ch_out = chutes
            .iter()
            .filter(|c| **c == ChuteState::FullyDeployed)
            .count();
        let ch_cut = chutes.iter().filter(|c| **c == ChuteState::Cut).count();
        let legs_total = v.parts.iter().filter(|p| p.leg_state.is_some()).count();
        let legs_out = v
            .parts
            .iter()
            .filter(|p| p.leg_state == Some(LegState::Deployed))
            .count();
        t.0 = if chutes.is_empty() && legs_total == 0 {
            String::new()
        } else {
            let cut = if ch_cut > 0 {
                format!(" ({ch_cut} cut)")
            } else {
                String::new()
            };
            format!(
                "Chutes {ch_out}/{} out{cut} · Legs {legs_out}/{legs_total} out",
                chutes.len()
            )
        };
    }
    if let Ok(mut t) = q.get_mut(hud.temp) {
        let max_t = v
            .parts
            .iter()
            .map(|p| p.temperature_k)
            .fold(0.0f64, f64::max);
        t.0 = if max_t > 400.0 {
            format!("Peak temp: {max_t:.0} K ⚠")
        } else {
            String::new()
        };
    }
    // --- M5 career indicators: funds + reputation (stock HUD shows
    // both; formatting is app-side — stock uses its own number format).
    if let Ok(mut t) = q.get_mut(hud.funds) {
        t.0 = format!("Funds: {:.0}", career.funds);
    }
    if let Ok(mut t) = q.get_mut(hud.reputation) {
        t.0 = format!("Reputation: {:.0}", career.reputation);
    }
}
