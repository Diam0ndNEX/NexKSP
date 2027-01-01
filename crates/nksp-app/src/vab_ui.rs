//! NexKSP — M3 step 3: the VAB screen (Bevy UI).
//!
//! The vehicle assembly builder: browse the 506-part stock catalog by
//! category, place parts (root first, downward — the KSP VAB order),
//! assign stages with ± (KSP `inverseStage` semantics: 0-based, -1
//! passive, higher fires earlier), watch the build summary, and launch.
//!
//! This is the 2D list-based editor; the 3D craft preview and drag-attach
//! arrive with the .mu mesh extraction (art stage). On launch the built
//! [`nksp_sim::vessel::Vessel`] replaces the sim's placeholder and the
//! flight scene spawns.
//!
//! Phase 1 #1 commit B: the design library — SAVE/LOAD the current build
//! as stock-layout `.craft` files in fixed slots under `Ships/VAB/`.
//!
//! Bevy 0.20 notes: buttons use the still-supported `Interaction`
//! component + `Changed<Interaction>` (deprecated in 0.20 in favour of
//! the `bevy_ui_widgets` `Activate` event, but it keeps full World
//! access); rows are absolutely positioned (no scroll containers) with
//! ± page buttons.

use bevy::prelude::*;
use nksp_sim::catalog::{self, CatalogPart};
use nksp_sim::tech::TechState;
use nksp_sim::vab::{self, PASSIVE, VabPartSpec};

use super::contracts_ui::{ContractManager, setup_contracts};
use super::designs as design_lib;
use super::flight_events::FlightWatch;
use super::rd_ui::setup_rd;
use super::tracking_ui::{TrackingRegistry, setup_tracking};
use super::{RendezvousTarget, Sim, setup_flight};
use nksp_sim::career::CareerState;
use nksp_sim::contracts::ContractEvent;
use nksp_sim::flight::VesselState;

/// Rows per page in the parts catalog list.
pub const CATALOG_ROWS: usize = 8;
/// Rows per page in the build list.
pub const BUILD_ROWS: usize = 12;
/// Stage assignment clamp (KSP stage groups are unbounded; 15 is plenty).
pub const MAX_STAGE: i32 = 15;

/// Application mode. The flight systems early-return outside [`GameMode::Flight`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Resource)]
pub enum GameMode {
    #[default]
    Vab,
    Flight,
    /// M5 chunk 13: the R&D / tech-tree screen.
    Rd,
    /// M5 chunk 14: the Mission Control (contracts) screen.
    Contracts,
    /// M5 chunk 15: the tracking station (vessel registry) screen.
    Tracking,
}

/// Categories in cycle order (KSP VAB order-ish: the ones a player
/// reaches for first). Values must match `catalog.rs` `category` fields.
pub const CATEGORIES: &[&str] = &[
    "Pods",
    "Engine",
    "FuelTank",
    "Coupling",
    "Control",
    "Aero",
    "Structural",
    "Utility",
    "Electrical",
    "Propulsion",
    "Science",
    "Payload",
    "Cargo",
    "Robotics",
    "Thermal",
    "Communication",
    "Ground",
    "none",
];

/// The VAB's working state.
#[derive(Resource)]
pub struct VabState {
    /// Parts in VAB placement order: root (top) first, then downward.
    pub specs: Vec<VabPartSpec>,
    /// Index into [`CATEGORIES`].
    pub category_idx: usize,
    /// Current page of the catalog list.
    pub page: usize,
    /// Current page of the build list.
    pub build_page: usize,
    /// Last build error (shown under the summary). Also carries design
    /// library feedback (saved/loaded messages) — the only message channel.
    pub error: Option<String>,
    /// Selected design-library slot (Phase 1 #1 commit B).
    pub design_slot: usize,
    /// Set by any change; the UI rebuild consumes it.
    pub dirty: bool,
}

impl Default for VabState {
    fn default() -> Self {
        Self {
            specs: Vec::new(),
            category_idx: 0,
            page: 0,
            build_page: 0,
            design_slot: 0,
            error: None,
            dirty: true, // build the first frame
        }
    }
}

/// Entities of the VAB UI texts that update in place (labels/summary).
#[derive(Resource)]
pub struct VabHud {
    pub category_label: Entity,
    pub page_label: Entity,
    pub build_page_label: Entity,
    pub summary: Entity,
    pub error: Entity,
    pub design_label: Entity,
}

/// Marker: every VAB UI entity (despawned wholesale on launch).
#[derive(Component)]
pub struct VabUi;

/// Marker: a parts-catalog list row (rebuilt on change).
#[derive(Component)]
pub struct CatalogRow;

/// Marker: a build-list row (rebuilt on change).
#[derive(Component)]
pub struct BuildRow;

/// What a clicked button does.
#[derive(Clone, Copy)]
pub enum ActionKind {
    /// Place this catalog part (root-first order).
    Add(&'static str),
    /// Remove the part at this build index.
    Remove(usize),
    StageUp(usize),
    StageDown(usize),
    CategoryPrev,
    CategoryNext,
    PagePrev,
    PageNext,
    BuildPagePrev,
    BuildPageNext,
    Clear,
    /// Phase 1 #2: test every part of the current build (Test
    /// contracts). Stock tests parts individually in the editor; this
    /// aggregates the build into one [`ContractEvent::PartsTested`].
    TestParts,
    Launch,
    /// M5 chunk 13: open the R&D / tech-tree screen.
    OpenRd,
    /// M5 chunk 14: open the Mission Control (contracts) screen.
    OpenContracts,
    /// M5 chunk 15: open the tracking station (vessel registry) screen.
    OpenTracking,
    /// Phase 1 #1 commit B: cycle the design-library slot selector.
    DesignPrev,
    DesignNext,
    /// Phase 1 #1 commit B: save the current build to the selected slot.
    SaveDesign,
    /// Phase 1 #1 commit B: load the selected slot into the build.
    LoadDesign,
}

#[derive(Component)]
pub struct VabAction(pub ActionKind);

// ── Pure helpers (unit-tested) ─────────────────────────────────────────

/// KSP default stage for a freshly placed part: staging modules start
/// in stage group 0 ("everything fires on the first press" — the stock
/// VAB behaviour); passive parts are -1.
pub fn default_stage(cp: &CatalogPart) -> i32 {
    if cp.engine.is_some() || cp.is_decoupler || cp.is_chute {
        0
    } else {
        PASSIVE
    }
}

pub fn stage_up(s: i32) -> i32 {
    (s + 1).min(MAX_STAGE)
}

pub fn stage_down(s: i32) -> i32 {
    (s - 1).max(PASSIVE)
}

pub fn page_count(len: usize) -> usize {
    len.div_ceil(CATALOG_ROWS).max(1)
}

pub fn build_page_count(len: usize) -> usize {
    len.div_ceil(BUILD_ROWS).max(1)
}

// ── UI construction ────────────────────────────────────────────────────

const BG: Color = Color::srgb(0.08, 0.09, 0.12);
const PANEL: Color = Color::srgb(0.13, 0.14, 0.18);
const PANEL_BORDER: Color = Color::srgb(0.35, 0.38, 0.45);
const BUTTON: Color = Color::srgb(0.2, 0.22, 0.28);
const ACCENT: Color = Color::srgb(0.85, 0.45, 0.1);
const SUB: Color = Color::srgb(0.65, 0.68, 0.72);
const STAGE: Color = Color::srgb(0.95, 0.8, 0.3);
const ERROR: Color = Color::srgb(0.95, 0.4, 0.35);

fn panel(left: f32, width: f32) -> impl Bundle {
    (
        VabUi,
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

fn label(text: &str, left: f32, top: f32, size: f32, color: Color) -> impl Bundle {
    (
        VabUi,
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
            width: px(360.0),
            overflow: Overflow::clip(),
            ..default()
        },
    )
}

fn button(
    text: &str,
    action: ActionKind,
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    bg: Color,
) -> impl Bundle {
    (
        VabUi,
        VabAction(action),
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

/// Spawn the VAB screen: 2D camera, panels, static labels, empty lists.
pub fn setup_vab(commands: &mut Commands) {
    commands.spawn((VabUi, Camera2d));
    commands.spawn((
        VabUi,
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            ..default()
        },
        BackgroundColor(BG),
    ));

    // Parts catalog panel.
    commands.spawn(panel(16.0, 400.0));
    commands.spawn(label("PARTS CATALOG", 28.0, 26.0, 17.0, Color::WHITE));
    commands.spawn(button(
        "◀",
        ActionKind::CategoryPrev,
        24.0,
        54.0,
        36.0,
        30.0,
        BUTTON,
    ));
    let category_label = commands.spawn(label("", 68.0, 58.0, 13.0, STAGE)).id();
    commands.spawn(button(
        "▶",
        ActionKind::CategoryNext,
        352.0,
        54.0,
        48.0,
        30.0,
        BUTTON,
    ));
    let page_label = commands.spawn(label("", 150.0, 530.0, 13.0, SUB)).id();
    commands.spawn(button(
        "◀ page",
        ActionKind::PagePrev,
        24.0,
        524.0,
        80.0,
        30.0,
        BUTTON,
    ));
    commands.spawn(button(
        "page ▶",
        ActionKind::PageNext,
        312.0,
        524.0,
        80.0,
        30.0,
        BUTTON,
    ));
    commands.spawn(label(
        "ADD places the part below everything placed so far\n(root-first, like the KSP VAB). Stage ± on the\nright panel assigns KSP stages.",
        24.0,
        576.0,
        11.0,
        SUB,
    ));

    // Vehicle panel.
    commands.spawn(panel(432.0, 430.0));
    commands.spawn(label(
        "VEHICLE — placement order (top first)",
        444.0,
        26.0,
        15.0,
        Color::WHITE,
    ));
    let build_page_label = commands.spawn(label("", 444.0, 616.0, 13.0, SUB)).id();
    commands.spawn(button(
        "◀ page",
        ActionKind::BuildPagePrev,
        660.0,
        610.0,
        80.0,
        30.0,
        BUTTON,
    ));
    commands.spawn(button(
        "page ▶",
        ActionKind::BuildPageNext,
        756.0,
        610.0,
        80.0,
        30.0,
        BUTTON,
    ));
    commands.spawn(button(
        "CLEAR",
        ActionKind::Clear,
        444.0,
        652.0,
        90.0,
        34.0,
        BUTTON,
    ));
    commands.spawn(button(
        "TEST PARTS",
        ActionKind::TestParts,
        544.0,
        652.0,
        130.0,
        34.0,
        BUTTON,
    ));

    // Summary panel.
    commands.spawn(panel(878.0, 386.0));
    commands.spawn(label("BUILD SUMMARY", 890.0, 26.0, 17.0, Color::WHITE));
    let summary = commands
        .spawn(label("", 890.0, 56.0, 14.0, Color::WHITE))
        .id();
    let error = commands.spawn(label("", 890.0, 330.0, 12.0, ERROR)).id();
    commands.spawn(label(
        "stage: higher number fires earlier (KSP istg)\n− = never fires. Stage 0 fires LAST.",
        890.0,
        420.0,
        11.0,
        SUB,
    ));
    commands.spawn(button(
        "LAUNCH",
        ActionKind::Launch,
        894.0,
        600.0,
        354.0,
        64.0,
        ACCENT,
    ));
    commands.spawn(button(
        "RESEARCH & DEVELOPMENT",
        ActionKind::OpenRd,
        894.0,
        548.0,
        354.0,
        40.0,
        ACCENT,
    ));
    commands.spawn(button(
        "MISSION CONTROL",
        ActionKind::OpenContracts,
        894.0,
        496.0,
        354.0,
        40.0,
        ACCENT,
    ));
    commands.spawn(button(
        "TRACKING STATION",
        ActionKind::OpenTracking,
        894.0,
        452.0,
        354.0,
        40.0,
        ACCENT,
    ));

    // Design library (Phase 1 #1 commit B): fixed-slot .craft library.
    commands.spawn(label("DESIGN LIBRARY", 890.0, 196.0, 15.0, Color::WHITE));
    commands.spawn(button(
        "◀",
        ActionKind::DesignPrev,
        890.0,
        232.0,
        40.0,
        30.0,
        BUTTON,
    ));
    commands.spawn(button(
        "▶",
        ActionKind::DesignNext,
        936.0,
        232.0,
        40.0,
        30.0,
        BUTTON,
    ));
    let design_label = commands.spawn(label("", 986.0, 236.0, 13.0, STAGE)).id();
    commands.spawn(button(
        "SAVE DESIGN",
        ActionKind::SaveDesign,
        890.0,
        272.0,
        170.0,
        32.0,
        BUTTON,
    ));
    commands.spawn(button(
        "LOAD DESIGN",
        ActionKind::LoadDesign,
        1070.0,
        272.0,
        170.0,
        32.0,
        BUTTON,
    ));

    commands.insert_resource(VabHud {
        category_label,
        page_label,
        build_page_label,
        summary,
        error,
        design_label,
    });
}

// ── The one VAB system: input + rebuild ────────────────────────────────

pub fn vab_ui_system(
    mut commands: Commands,
    mut mode: ResMut<GameMode>,
    mut vab: ResMut<VabState>,
    mut hud: ResMut<VabHud>,
    tech: Res<TechState>,
    mut contracts: ResMut<ContractManager>,
    mut career: ResMut<CareerState>,
    mut reg: ResMut<TrackingRegistry>,
    mut target: ResMut<RendezvousTarget>,
    clicks: Query<(Entity, &Interaction, &VabAction), Changed<Interaction>>,
    vab_entities: Query<Entity, With<VabUi>>,
    rows: Query<Entity, Or<(With<CatalogRow>, With<BuildRow>)>>,
    mut texts: Query<&mut Text>,
    mut sim: ResMut<Sim>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    if *mode != GameMode::Vab {
        return;
    }

    for (_e, interaction, action) in clicks.iter() {
        if *interaction != Interaction::Pressed {
            continue;
        }
        match action.0 {
            ActionKind::Add(name) => {
                if let Some(cp) = catalog::by_name(name) {
                    // Defensive: the list is already tech-filtered, but
                    // a stale click must never place a locked part.
                    if !vab::part_unlocked(cp, &tech) {
                        vab.error = Some(format!("{name} is not researched yet."));
                        vab.dirty = true;
                        continue;
                    }
                    vab.specs.push(VabPartSpec {
                        name,
                        stage: default_stage(cp),
                    });
                    vab.build_page = 0;
                    vab.dirty = true;
                }
            }
            ActionKind::Remove(i) => {
                if i < vab.specs.len() {
                    vab.specs.remove(i);
                    vab.dirty = true;
                }
            }
            ActionKind::StageUp(i) => {
                if let Some(s) = vab.specs.get_mut(i) {
                    s.stage = stage_up(s.stage);
                    vab.dirty = true;
                }
            }
            ActionKind::StageDown(i) => {
                if let Some(s) = vab.specs.get_mut(i) {
                    s.stage = stage_down(s.stage);
                    vab.dirty = true;
                }
            }
            ActionKind::CategoryPrev => {
                vab.category_idx = (vab.category_idx + CATEGORIES.len() - 1) % CATEGORIES.len();
                vab.page = 0;
                vab.dirty = true;
            }
            ActionKind::CategoryNext => {
                vab.category_idx = (vab.category_idx + 1) % CATEGORIES.len();
                vab.page = 0;
                vab.dirty = true;
            }
            ActionKind::PagePrev => {
                let n = filtered_idx(vab.category_idx, &tech).len();
                vab.page = if vab.page == 0 {
                    page_count(n) - 1
                } else {
                    vab.page - 1
                };
                vab.dirty = true;
            }
            ActionKind::PageNext => {
                let n = filtered_idx(vab.category_idx, &tech).len();
                vab.page = (vab.page + 1) % page_count(n);
                vab.dirty = true;
            }
            ActionKind::BuildPagePrev => {
                vab.build_page = if vab.build_page == 0 {
                    build_page_count(vab.specs.len()) - 1
                } else {
                    vab.build_page - 1
                };
                vab.dirty = true;
            }
            ActionKind::BuildPageNext => {
                vab.build_page = (vab.build_page + 1) % build_page_count(vab.specs.len());
                vab.dirty = true;
            }
            ActionKind::Clear => {
                vab.specs.clear();
                vab.build_page = 0;
                vab.dirty = true;
            }
            ActionKind::TestParts => {
                // Phase 1 #2: Test contracts complete on any
                // PartsTested event; the build's parts are tested as
                // one aggregate (documented in contracts.rs).
                if vab.specs.is_empty() {
                    vab.error = Some("Add at least one part before testing.".into());
                    vab.dirty = true;
                    continue;
                }
                let n = vab.specs.len();
                contracts.apply_event(&ContractEvent::PartsTested { count: n }, &mut career);
                vab.error = Some(format!("Tested {n} part(s) — Mission Control notified."));
                vab.dirty = true;
            }
            ActionKind::Launch => {
                if vab.specs.is_empty() {
                    vab.error = Some("Add at least one part before launching.".into());
                    vab.dirty = true;
                    continue;
                }
                match vab::build_vessel("Nex-VAB", &vab.specs) {
                    Err(e) => {
                        vab.error = Some(e.to_string());
                        vab.dirty = true;
                    }
                    Ok(vessel) => {
                        vab.error = None;
                        // Phase 1 #4: spaceplanes launch from a
                        // runway (horizontal, nose downrange);
                        // everything else from the pad (vertical).
                        let has_wings = vessel
                            .parts
                            .iter()
                            .any(|p| p.def.lift_area_m2 > 0.0);
                        *sim = Sim {
                            vessel,
                            state: if has_wings {
                                VesselState::on_runway()
                            } else {
                                VesselState::on_pad()
                            },
                            accumulator: 0.0,
                        };
                        setup_flight(commands.reborrow(), meshes.as_mut(), materials.as_mut());
                        for e in vab_entities.iter() {
                            commands.entity(e).despawn_children();
                            commands.entity(e).despawn();
                        }
                        // M5 chunk 14: launching advances active contracts.
                        contracts.apply_event(&ContractEvent::Launched, &mut career);
                        // Phase 1 #2: a fresh flight starts a fresh
                        // milestone watch (orbit / touchdown / records).
                        // Bevy 0.20 caps function systems at 16 params; the
                        // milestone-watch reset goes through Commands instead.
                        commands.insert_resource(FlightWatch::default());
                        // Phase 1 #3: clear any previous dock notice
                        // (the rendezvous target itself persists).
                        target.notice = None;
                        *mode = GameMode::Flight;
                        return;
                    }
                }
            }
            ActionKind::OpenRd => {
                // M5 chunk 13: leave the VAB for the R&D screen — spawn
                // it, wipe the VAB UI, switch mode.
                setup_rd(&mut commands);
                for e in vab_entities.iter() {
                    commands.entity(e).despawn_children();
                    commands.entity(e).despawn();
                }
                *mode = GameMode::Rd;
                return;
            }
            ActionKind::OpenContracts => {
                // M5 chunk 14: leave the VAB for Mission Control — spawn
                // it, wipe the VAB UI, flag the manager for a rebuild,
                // switch mode.
                contracts.dirty = true;
                setup_contracts(&mut commands);
                for e in vab_entities.iter() {
                    commands.entity(e).despawn_children();
                    commands.entity(e).despawn();
                }
                *mode = GameMode::Contracts;
                return;
            }
            ActionKind::OpenTracking => {
                // M5 chunk 15: leave the VAB for the tracking station —
                // spawn it, wipe the VAB UI, flag the registry for a
                // rebuild, switch mode.
                reg.dirty = true;
                setup_tracking(&mut commands);
                for e in vab_entities.iter() {
                    commands.entity(e).despawn_children();
                    commands.entity(e).despawn();
                }
                *mode = GameMode::Tracking;
                return;
            }
            ActionKind::DesignPrev => {
                vab.design_slot =
                    (vab.design_slot + design_lib::DESIGN_SLOTS - 1) % design_lib::DESIGN_SLOTS;
                vab.dirty = true;
            }
            ActionKind::DesignNext => {
                vab.design_slot = (vab.design_slot + 1) % design_lib::DESIGN_SLOTS;
                vab.dirty = true;
            }
            ActionKind::SaveDesign => {
                if vab.specs.is_empty() {
                    vab.error = Some("Add at least one part before saving.".into());
                    vab.dirty = true;
                    continue;
                }
                let name = format!("Design {}", vab.design_slot + 1);
                match design_lib::save_design(
                    &design_lib::design_path(vab.design_slot),
                    &name,
                    &vab.specs,
                ) {
                    Ok(()) => {
                        vab.error = Some(format!("Saved {} part(s) to {}.", vab.specs.len(), name));
                    }
                    Err(e) => vab.error = Some(e),
                }
                vab.dirty = true;
            }
            ActionKind::LoadDesign => {
                let slot = vab.design_slot;
                match design_lib::load_design(&design_lib::design_path(slot)) {
                    Ok(Some((_name, parts))) => {
                        vab.specs = parts;
                        vab.build_page = 0;
                        vab.error = Some(format!("Loaded design {}.", slot + 1));
                        vab.dirty = true;
                    }
                    Ok(None) => {
                        vab.error = Some(format!("Design {} is empty.", slot + 1));
                        vab.dirty = true;
                    }
                    Err(e) => {
                        vab.error = Some(e);
                        vab.dirty = true;
                    }
                }
            }
        }
    }

    if !vab.dirty {
        return;
    }
    vab.dirty = false;
    rebuild(
        &mut commands,
        vab.as_mut(),
        hud.as_mut(),
        &mut texts,
        &rows,
        &tech,
    );
}

/// Parts in one category that the tech state has unlocked (M5 chunk 8:
/// the VAB lists only unlocked parts — stock greys locked ones out of
/// the buildable list).
fn filtered(category: &str, tech: &TechState) -> Vec<&'static CatalogPart> {
    catalog::CATALOG
        .iter()
        .filter(|p| p.category == category && vab::part_unlocked(p, tech))
        .collect()
}
fn filtered_idx(idx: usize, tech: &TechState) -> Vec<&'static CatalogPart> {
    filtered(CATEGORIES[idx.min(CATEGORIES.len() - 1)], tech)
}

/// Rebuild the two lists and the in-place labels/summary.
fn rebuild(
    commands: &mut Commands,
    vab: &mut VabState,
    hud: &mut VabHud,
    texts: &mut Query<&mut Text>,
    rows: &Query<Entity, Or<(With<CatalogRow>, With<BuildRow>)>>,
    tech: &TechState,
) {
    // Wipe previous rows (buttons ride along: they carry the row marker).
    for e in rows.iter() {
        commands.entity(e).despawn_children();
        commands.entity(e).despawn();
    }

    // Catalog rows.
    let cat = CATEGORIES[vab.category_idx.min(CATEGORIES.len() - 1)];
    let parts = filtered_idx(vab.category_idx, tech);
    let pages = page_count(parts.len());
    vab.page = vab.page.min(pages - 1);
    let base = vab.page * CATALOG_ROWS;
    for (i, cp) in parts.iter().enumerate().skip(base).take(CATALOG_ROWS) {
        let y = 96.0 + (i - base) as f32 * 52.0;
        spawn_catalog_row(commands, y, cp);
    }

    // Build rows.
    let bpages = build_page_count(vab.specs.len());
    vab.build_page = vab.build_page.min(bpages - 1);
    let bbase = vab.build_page * BUILD_ROWS;
    for (i, spec) in vab.specs.iter().enumerate().skip(bbase).take(BUILD_ROWS) {
        let y = 60.0 + (i - bbase) as f32 * 46.0;
        spawn_build_row(commands, y, i, spec);
    }

    // In-place labels.
    if let Ok(mut t) = texts.get_mut(hud.category_label) {
        t.0 = format!("Category: {cat} ({} parts)", parts.len());
    }
    if let Ok(mut t) = texts.get_mut(hud.page_label) {
        t.0 = format!("Page {}/{}", vab.page + 1, pages);
    }
    if let Ok(mut t) = texts.get_mut(hud.build_page_label) {
        t.0 = format!(
            "{} part(s) · page {}/{}",
            vab.specs.len(),
            vab.build_page + 1,
            bpages
        );
    }

    // Design library slot label (Phase 1 #1 commit B): which slot is
    // selected and whether it holds a saved design.
    if let Ok(mut t) = texts.get_mut(hud.design_label) {
        let saved = design_lib::design_path(vab.design_slot).exists();
        t.0 = format!(
            "Design {}/{} {}",
            vab.design_slot + 1,
            design_lib::DESIGN_SLOTS,
            if saved { "(saved)" } else { "(empty)" }
        );
    }

    // Summary (rebuild a throwaway vessel — cheap, and it is exactly
    // what KSP's editor panel computes).
    if vab.specs.is_empty() {
        if let Ok(mut t) = texts.get_mut(hud.summary) {
            t.0 = "Empty vehicle.\nAdd parts from the catalog.".into();
        }
    } else if let Ok(v) = vab::build_vessel("preview", &vab.specs) {
        let s = vab::summarize(&vab.specs, &v);
        if let Ok(mut t) = texts.get_mut(hud.summary) {
            t.0 = format!(
                "Parts:      {}\nMass:       {:.1} t\nCost:       {:.0} funds\nFuel:       {:.1} t\nStages:     {}\nLiftoff TWR: {:.2}",
                s.part_count,
                s.total_mass_kg / 1000.0,
                s.total_cost,
                s.total_fuel_kg / 1000.0,
                s.stage_presses,
                s.liftoff_twr,
            );
        }
    }
    if let Ok(mut t) = texts.get_mut(hud.error) {
        t.0 = vab.error.clone().unwrap_or_default();
    }
}

fn spawn_catalog_row(commands: &mut Commands, y: f32, cp: &'static CatalogPart) {
    let tag = if cp.engine.is_some() {
        "engine"
    } else if cp.is_decoupler {
        "decoupler"
    } else if cp.is_chute {
        "chute"
    } else if cp.is_pod {
        "pod"
    } else {
        ""
    };
    let sub = if tag.is_empty() {
        format!("{:.0} kg · {:.0} funds", cp.mass_kg, cp.cost)
    } else {
        format!("{tag} · {:.0} kg · {:.0} funds", cp.mass_kg, cp.cost)
    };
    commands.spawn((
        VabUi,
        CatalogRow,
        Text::new(cp.title),
        TextFont {
            font_size: FontSize::Px(12.5),
            ..default()
        },
        TextColor(Color::WHITE),
        Node {
            position_type: PositionType::Absolute,
            left: px(24.0),
            top: px(y),
            width: px(290.0),
            overflow: Overflow::clip(),
            ..default()
        },
    ));
    commands.spawn((
        VabUi,
        CatalogRow,
        Text::new(sub),
        TextFont {
            font_size: FontSize::Px(10.5),
            ..default()
        },
        TextColor(SUB),
        Node {
            position_type: PositionType::Absolute,
            left: px(24.0),
            top: px(y + 19.0),
            width: px(290.0),
            overflow: Overflow::clip(),
            ..default()
        },
    ));
    commands.spawn((
        button(
            "ADD",
            ActionKind::Add(cp.name),
            328.0,
            y + 2.0,
            72.0,
            36.0,
            BUTTON,
        ),
        CatalogRow,
    ));
}

fn spawn_build_row(commands: &mut Commands, y: f32, i: usize, spec: &VabPartSpec) {
    let name = catalog::by_name(spec.name)
        .map(|cp| cp.title)
        .unwrap_or(spec.name);
    commands.spawn((
        VabUi,
        BuildRow,
        Text::new(format!("{}. {}", i + 1, name)),
        TextFont {
            font_size: FontSize::Px(12.0),
            ..default()
        },
        TextColor(Color::WHITE),
        Node {
            position_type: PositionType::Absolute,
            left: px(444.0),
            top: px(y),
            width: px(236.0),
            overflow: Overflow::clip(),
            ..default()
        },
    ));
    let stage_txt = if spec.stage == PASSIVE {
        "stage −".to_string()
    } else {
        format!("stage {}", spec.stage)
    };
    commands.spawn((
        VabUi,
        BuildRow,
        Text::new(stage_txt),
        TextFont {
            font_size: FontSize::Px(12.0),
            ..default()
        },
        TextColor(STAGE),
        Node {
            position_type: PositionType::Absolute,
            left: px(684.0),
            top: px(y),
            width: px(60.0),
            ..default()
        },
    ));
    commands.spawn((
        button(
            "−",
            ActionKind::StageDown(i),
            748.0,
            y - 4.0,
            32.0,
            30.0,
            BUTTON,
        ),
        BuildRow,
    ));
    commands.spawn((
        button(
            "+",
            ActionKind::StageUp(i),
            784.0,
            y - 4.0,
            32.0,
            30.0,
            BUTTON,
        ),
        BuildRow,
    ));
    commands.spawn((
        button(
            "×",
            ActionKind::Remove(i),
            820.0,
            y - 4.0,
            32.0,
            30.0,
            BUTTON,
        ),
        BuildRow,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_stage_matches_ksp_convention() {
        // Staging modules start in group 0; passive parts are -1.
        let mast = catalog::by_name("liquidEngineMainsail_v2").unwrap();
        assert_eq!(default_stage(mast), 0);
        let dec = catalog::by_name("Decoupler_1p5").unwrap();
        assert_eq!(default_stage(dec), 0);
        let chute = catalog::by_name("parachuteSingle").unwrap();
        assert_eq!(default_stage(chute), 0);
        let tank = catalog::by_name("Size3LargeTank").unwrap();
        assert_eq!(default_stage(tank), PASSIVE);
        let pod = catalog::by_name("mk1pod_v2").unwrap();
        assert_eq!(default_stage(pod), PASSIVE);
    }

    #[test]
    fn stage_clamps() {
        assert_eq!(stage_up(PASSIVE), 0);
        assert_eq!(stage_up(MAX_STAGE), MAX_STAGE);
        assert_eq!(stage_down(0), PASSIVE);
        assert_eq!(stage_down(PASSIVE), PASSIVE);
    }

    #[test]
    fn page_counts() {
        assert_eq!(page_count(0), 1);
        assert_eq!(page_count(8), 1);
        assert_eq!(page_count(9), 2);
        assert_eq!(build_page_count(0), 1);
        assert_eq!(build_page_count(13), 2);
    }

    #[test]
    fn every_category_exists_in_the_catalog() {
        // CATEGORIES must match catalog.rs values, or the UI lists
        // nothing for a category.
        for cat in CATEGORIES {
            assert!(
                catalog::CATALOG.iter().any(|p| p.category == *cat),
                "category {cat:?} has no parts"
            );
        }
        // And every catalog part belongs to a listed category.
        for p in catalog::CATALOG.iter() {
            assert!(
                CATEGORIES.contains(&p.category),
                "part {} category {:?} not in CATEGORIES",
                p.name,
                p.category
            );
        }
    }

    #[test]
    fn tech_gating_hides_locked_parts() {
        use nksp_sim::science::ScienceStore;
        use nksp_sim::tech_tree::NODES;

        // A composites-gated part is hidden in a fresh career...
        let locked = catalog::CATALOG
            .iter()
            .find(|p| p.tech == "composites")
            .expect("catalog has composites parts");
        let cat_idx = CATEGORIES
            .iter()
            .position(|c| *c == locked.category)
            .unwrap();
        let fresh = TechState::new();
        assert!(
            filtered_idx(cat_idx, &fresh)
                .iter()
                .all(|p| p.name != locked.name),
            "locked {} appeared in a fresh career",
            locked.name
        );

        // ...and appears once the whole tree is researched.
        let mut ts = TechState::new();
        let mut store = ScienceStore { points: 100_000.0 };
        for _ in 0..NODES.len() {
            match ts.researchable_ids().into_iter().find(|id| *id != "start") {
                Some(id) => {
                    ts.research(id, &mut store).unwrap();
                }
                None => break,
            }
        }
        assert!(ts.is_unlocked("composites"));
        assert!(
            filtered_idx(cat_idx, &ts)
                .iter()
                .any(|p| p.name == locked.name),
            "{} did not appear after researching composites",
            locked.name
        );
    }
}
