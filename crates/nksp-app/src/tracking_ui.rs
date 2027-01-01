//! NexKSP — M5 chunk 15: the tracking station (Bevy UI).
//!
//! Stock KSP's tracking station lists every vessel the career knows
//! about. This chunk wires the sim-side registry ([`nksp_sim::tracking`]
//! — [`TrackedVessel`] snapshots, the [`TrackingStation`] registry) into
//! a working screen:
//!
//! - [`TrackingRegistry`] is the app-side resource: a [`TrackingStation`]
//!   plus a `dirty` rebuild flag.
//! - **TRACK ACTIVE VESSEL** snapshots the career's current vessel
//!   (built from the live [`Sim`] via [`RailsFlight::new`] around
//!   Kerbin + [`snapshot`]) into the registry. Stock re-tracks a
//!   vessel's state as it changes; the entry is keyed by its `pid`, so
//!   re-tracking updates in place rather than duplicating.
//! - **RECOVER VESSEL** (Phase 1 #2) removes the career's current
//!   vessel: [`nksp_sim::recovery::recover_with`] pays the stock-scaled
//!   funds (part value × the launch-site distance factor), the
//!   [`ContractEvent::VesselRecovered`] milestone feeds Mission
//!   Control, and the [`Sim`] resets to the placeholder vessel.
//! - **PLACE TARGET** (Phase 1 #3) places the passive rendezvous
//!   target: [`nksp_sim::docking::rendezvous_target`] — a pod +
//!   Clamp-O-Tron in a circular orbit downrange of the pad. The
//!   flight HUD shows the relative motion; gentle contact docks.
//! - The list shows each tracked vessel's name, situation, dominant
//!   body, mass and altitude.
//!
//! Structure mirrors [`super::contracts_ui`]: a [`GameMode::Tracking`]
//! gate, a `dirty` rebuild flag, wholesale despawn via the [`TrackingUi`]
//! marker, dynamic rows via [`TrackingRow`], and `Interaction` +
//! `Changed<Interaction>` click handling (Bevy 0.20's deprecated
//! `Interaction` API).
//!
//! Documented simplifications:
//! - The app flies a single [`Sim`] vessel, so the registry accumulates
//!   one snapshot per TRACK ACTIVE press (each press updates the entry
//!   for that vessel's pid). A persistent multi-vessel career registry
//!   is a follow-up chunk.
//! - Crew names are empty until crew assignment lands (`Vessel` has no
//!   crew field yet — [`nksp_sim::tracking`] documents this).
//! - The station is opened from the VAB (like R&D / Mission Control);
//!   opening it from flight is a follow-up.

use bevy::prelude::*;
use nksp_sim::bodies::KERBIN;
use nksp_sim::career::CareerState;
use nksp_sim::contracts::ContractEvent;
use nksp_sim::flight::VesselState;
use nksp_sim::rails::RailsFlight;
use nksp_sim::recovery;
use nksp_sim::tracking::{TrackedVessel, TrackingStation, snapshot};
use nksp_sim::vessel::Vessel;

use super::contracts_ui::ContractManager;
use super::RendezvousTarget;
use super::placeholder_sim;
use super::Sim;
use super::vab_ui::{GameMode, VabState, setup_vab};

// ── Markers ────────────────────────────────────────────────────────────

/// Marker: every tracking-station UI entity (wiped on leaving).
#[derive(Component)]
pub struct TrackingUi;

/// Marker: one dynamic vessel row (wiped + rebuilt on every change).
#[derive(Component)]
pub struct TrackingRow;

/// What a clicked tracking-station button does.
#[derive(Clone, Copy)]
pub enum TrackingActionKind {
    /// Snapshot the career's current vessel into the registry.
    TrackActive,
    /// Phase 1 #2: recover the career's current vessel (stock-scaled
    /// funds + the VesselRecovered contract milestone).
    Recover,
    /// Phase 1 #3: place the passive rendezvous target.
    PlaceTarget,
    /// Phase 1 #6: place an asteroid (eccentric orbit) as the
    /// rendezvous target.
    PlaceAsteroid,
    /// Return to the VAB.
    Back,
}

#[derive(Component)]
pub struct TrackingAction(pub TrackingActionKind);

// ── The registry resource (app-side aggregate) ─────────────────────────

/// The tracking station's working state: the vessel registry plus a
/// rebuild flag consumed by the UI system.
#[derive(Resource)]
pub struct TrackingRegistry {
    /// The career's vessel registry (keyed by pid).
    pub station: TrackingStation,
    /// Set by any change; the UI rebuild consumes it.
    pub dirty: bool,
    /// One-shot status message (recovery payout, …) shown on the
    /// status line until the next action.
    pub message: Option<String>,
}

impl Default for TrackingRegistry {
    fn default() -> Self {
        Self {
            station: TrackingStation::new(),
            dirty: true,
            message: None,
        }
    }
}

impl TrackingRegistry {
    /// Snapshot the current vessel into the registry (stock re-tracks
    /// by pid). Builds a [`RailsFlight`] around Kerbin from the live
    /// vessel state, then takes the [`snapshot`].
    pub fn track(&mut self, vessel: &Vessel, state: VesselState) {
        let rails = RailsFlight::new(vessel.clone(), state, &KERBIN);
        let tv = snapshot(&rails, &vessel.pid, &vessel.name, &[]);
        self.station.register(tv);
        self.dirty = true;
    }
}

// ── Pure display helpers (unit-tested) ─────────────────────────────────

/// One-line summary of a tracked vessel for the list row.
pub fn vessel_line(tv: &TrackedVessel) -> String {
    format!(
        "{} · {} around {} — {:.0} kg · alt {:.0} m",
        tv.name, tv.situation, tv.body, tv.mass_kg, tv.altitude_m
    )
}

// ── UI construction helpers (mirror contracts_ui) ──────────────────────

const BG: Color = Color::srgb(0.08, 0.09, 0.12);
const PANEL: Color = Color::srgb(0.13, 0.14, 0.18);
const PANEL_BORDER: Color = Color::srgb(0.35, 0.38, 0.45);
const BUTTON: Color = Color::srgb(0.2, 0.22, 0.28);
const ACCENT: Color = Color::srgb(0.85, 0.45, 0.1);
const SUB: Color = Color::srgb(0.65, 0.68, 0.72);
const GOOD: Color = Color::srgb(0.3, 0.75, 0.4);

fn panel(left: f32, width: f32) -> impl Bundle {
    (
        TrackingUi,
        Node {
            position_type: PositionType::Absolute,
            left: px(left),
            top: px(16.0),
            width: px(width),
            height: px(688.0),
            ..default()
        },
        BackgroundColor(PANEL),
        BorderColor::all(PANEL_BORDER),
    )
}

fn label(text: &str, left: f32, top: f32, size: f32, color: Color, width: f32) -> impl Bundle {
    (
        TrackingUi,
        Text::new(text),
        TextFont {
            font_size: FontSize::Px(size),
            ..default()
        },
        TextColor(color),
        Node {
            position_type: PositionType::Absolute,
            left: px(left),
            top: px(top),
            width: px(width),
            overflow: Overflow::clip(),
            ..default()
        },
    )
}

fn button(
    text: &str,
    action: TrackingActionKind,
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    bg: Color,
) -> impl Bundle {
    (
        TrackingUi,
        TrackingAction(action),
        Interaction::default(),
        Node {
            position_type: PositionType::Absolute,
            left: px(left),
            top: px(top),
            width: px(width),
            height: px(height),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            border_radius: BorderRadius::MAX,
            ..default()
        },
        BackgroundColor(bg),
        BorderColor::all(PANEL_BORDER),
        children![(
            Text::new(text),
            TextFont {
                font_size: FontSize::Px(13.0),
                ..default()
            },
            TextColor(Color::WHITE),
        )],
    )
}

/// Spawn one dynamic vessel row (a summary label). Rows carry both
/// markers so a rebuild wipes them and leaving wipes everything.
fn spawn_row(commands: &mut Commands, text: &str, top: f32) {
    commands.spawn((
        TrackingUi,
        TrackingRow,
        Text::new(text),
        TextFont {
            font_size: FontSize::Px(12.0),
            ..default()
        },
        TextColor(Color::WHITE),
        Node {
            position_type: PositionType::Absolute,
            left: px(28.0),
            top: px(top),
            width: px(560.0),
            overflow: Overflow::clip(),
            ..default()
        },
    ));
}

/// Entities of the tracking-station texts that update in place.
#[derive(Resource)]
pub struct TrackingHud {
    pub status: Entity,
}

/// Spawn the tracking-station screen: 2D camera, panel, static labels,
/// buttons. The dynamic vessel rows are spawned by the first rebuild.
pub fn setup_tracking(commands: &mut Commands) {
    commands.spawn((TrackingUi, Camera2d));
    commands.spawn((
        TrackingUi,
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            ..default()
        },
        BackgroundColor(BG),
    ));

    // Vessel list panel.
    commands.spawn(panel(16.0, 600.0));
    commands.spawn(label(
        "TRACKING STATION",
        28.0,
        26.0,
        17.0,
        Color::WHITE,
        400.0,
    ));
    commands.spawn(label(
        "every vessel the career knows about · TRACK ACTIVE snapshots\nthe current vessel (re-tracking updates its entry)",
        28.0,
        48.0,
        10.0,
        SUB,
        560.0,
    ));

    // Status (in-place, bottom of the panel).
    let status = commands
        .spawn(label("", 28.0, 600.0, 12.0, GOOD, 560.0))
        .id();

    commands.spawn(button(
        "TRACK ACTIVE",
        TrackingActionKind::TrackActive,
        28.0,
        636.0,
        186.0,
        44.0,
        ACCENT,
    ));
    commands.spawn(button(
        "RECOVER",
        TrackingActionKind::Recover,
        226.0,
        636.0,
        160.0,
        44.0,
        ACCENT,
    ));
    // Phase 1 #3: place the passive rendezvous target (circular
    // orbit, downrange of the pad).
    commands.spawn(button(
        "PLACE TARGET",
        TrackingActionKind::PlaceTarget,
        398.0,
        636.0,
        210.0,
        44.0,
        ACCENT,
    ));
    // Phase 1 #6: place an asteroid (eccentric orbit) as the target.
    commands.spawn(button(
        "PLACE ASTEROID",
        TrackingActionKind::PlaceAsteroid,
        620.0,
        636.0,
        190.0,
        44.0,
        ACCENT,
    ));
    commands.spawn(button(
        "◀ BACK",
        TrackingActionKind::Back,
        812.0,
        16.0,
        150.0,
        32.0,
        BUTTON,
    ));

    commands.insert_resource(TrackingHud { status });
}

// ── The one tracking-station system: input + rebuild ───────────────────

pub fn tracking_ui_system(
    mut commands: Commands,
    mut mode: ResMut<GameMode>,
    mut reg: ResMut<TrackingRegistry>,
    mut sim: ResMut<Sim>,
    mut target: ResMut<RendezvousTarget>,
    mut career: ResMut<CareerState>,
    mut contracts: ResMut<ContractManager>,
    mut hud: ResMut<TrackingHud>,
    mut vab: ResMut<VabState>,
    clicks: Query<(Entity, &Interaction, &TrackingAction), Changed<Interaction>>,
    ui_entities: Query<Entity, With<TrackingUi>>,
    rows: Query<Entity, With<TrackingRow>>,
    mut texts: Query<&mut Text>,
) {
    if *mode != GameMode::Tracking {
        return;
    }

    for (_e, interaction, action) in clicks.iter() {
        if *interaction != Interaction::Pressed {
            continue;
        }
        match action.0 {
            TrackingActionKind::TrackActive => {
                reg.message = None;
                reg.track(&sim.vessel, sim.state);
            }
            TrackingActionKind::Recover => {
                // Phase 1 #2: stock-scaled recovery. The payout is
                // part value × the launch-site distance factor
                // (nksp_sim::recovery::recover_with); the milestone
                // feeds Mission Control; the Sim resets to the
                // placeholder vessel (the career vessel is gone).
                let pid = sim.vessel.pid.clone();
                let name = sim.vessel.name.clone();
                let rails = RailsFlight::new(sim.vessel.clone(), sim.state, &KERBIN);
                let report = recovery::recover_with(&rails);
                career.earn_funds(report.funds);
                reg.station.remove(&pid);
                contracts.apply_event(&ContractEvent::VesselRecovered { pid }, &mut career);
                *sim = placeholder_sim();
                reg.message = Some(format!(
                    "Recovered {name} — paid {:.0} funds.",
                    report.funds
                ));
                reg.dirty = true;
            }
            TrackingActionKind::PlaceTarget => {
                // Phase 1 #3: place the passive rendezvous target —
                // a pod + Clamp-O-Tron in a circular orbit, downrange
                // of the pad. Replaces any existing target.
                let (vessel, state) = nksp_sim::docking::rendezvous_target(
                    nksp_sim::docking::TARGET_ALTITUDE_M,
                    nksp_sim::docking::TARGET_DOWNRANGE_M,
                );
                target.vessel = Some(vessel);
                target.state = Some(state);
                target.notice = None;
                target.asteroid_encountered = false;
                reg.message = Some(format!(
                    "Rendezvous target placed: {:.0} km circular orbit, {:.0} km downrange. Launch and match its orbit to dock.",
                    nksp_sim::docking::TARGET_ALTITUDE_M / 1000.0,
                    nksp_sim::docking::TARGET_DOWNRANGE_M / 1000.0
                ));
                reg.dirty = true;
            }
            TrackingActionKind::PlaceAsteroid => {
                // Phase 1 #6: place an asteroid — an eccentric
                // orbit (150 km periapsis, e = 0.25) as the
                // rendezvous target. Replaces any existing target.
                // v1 asteroids are rendezvous/encounter targets
                // (no docking port aboard — see nksp_sim::asteroids).
                let (vessel, state) =
                    nksp_sim::asteroids::asteroid_target(150_000.0, 0.25);
                target.vessel = Some(vessel);
                target.state = Some(state);
                target.notice = None;
                target.asteroid_encountered = false;
                reg.message = Some(
                    "Asteroid placed: 150 km periapsis, e = 0.25. Launch and \
                     rendezvous — fly within 100 m for an encounter."
                        .to_string(),
                );
                reg.dirty = true;
            }
            TrackingActionKind::Back => {
                for e in ui_entities.iter() {
                    commands.entity(e).despawn_children();
                    commands.entity(e).despawn();
                }
                setup_vab(&mut commands);
                vab.dirty = true;
                *mode = GameMode::Vab;
                return;
            }
        }
    }

    if !reg.dirty {
        return;
    }
    reg.dirty = false;
    rebuild(&mut commands, &reg, hud.as_mut(), &mut texts, &rows);
}

/// Rebuild the dynamic vessel rows + the in-place status label.
fn rebuild(
    commands: &mut Commands,
    reg: &TrackingRegistry,
    hud: &mut TrackingHud,
    texts: &mut Query<&mut Text>,
    rows: &Query<Entity, With<TrackingRow>>,
) {
    // Wipe previous rows.
    for e in rows.iter() {
        commands.entity(e).despawn_children();
        commands.entity(e).despawn();
    }

    let mut y = 96.0f32;
    for tv in reg.station.list() {
        spawn_row(commands, &vessel_line(tv), y);
        y += 30.0;
    }
    if reg.station.list().is_empty() {
        spawn_row(commands, "No vessels tracked — TRACK ACTIVE VESSEL.", y);
    }

    // In-place: status line (with the last action's message, if any).
    if let Ok(mut t) = texts.get_mut(hud.status) {
        let msg = reg
            .message
            .as_deref()
            .map_or(String::new(), |m| format!(" {m}"));
        t.0 = format!("{} vessel(s) tracked.{msg}", reg.station.count());
    }
}

// ── Tests ──────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vessel_line_renders_name_situation_body() {
        let tv = TrackedVessel {
            pid: "p1".into(),
            name: "Nex-1".into(),
            situation: "ORBITING",
            body: "Kerbin",
            mass_kg: 1234.0,
            crew: vec![],
            altitude_m: 100_000.0,
        };
        let line = vessel_line(&tv);
        assert!(line.contains("Nex-1"));
        assert!(line.contains("ORBITING"));
        assert!(line.contains("Kerbin"));
    }

    #[test]
    fn track_snapshots_the_current_vessel_into_the_registry() {
        let mut reg = TrackingRegistry::default();
        let vessel = Vessel::new("Nex-1", vec![]);
        let pid = vessel.pid.clone();
        reg.track(&vessel, VesselState::default());
        assert_eq!(reg.station.count(), 1);
        let tv = reg.station.get(&pid).expect("tracked by pid");
        assert_eq!(tv.name, "Nex-1");
        assert!(reg.dirty);
    }

    #[test]
    fn re_tracking_the_same_vessel_updates_not_duplicates() {
        let mut reg = TrackingRegistry::default();
        let vessel = Vessel::new("Nex-1", vec![]);
        reg.track(&vessel, VesselState::default());
        reg.track(&vessel, VesselState::default());
        assert_eq!(reg.station.count(), 1, "same pid updates in place");
    }
}
