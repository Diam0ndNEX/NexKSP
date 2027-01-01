//! NexKSP — M5 chunk 14: Mission Control (the contracts screen, Bevy UI).
//!
//! Stock KSP's Mission Control offers, accepts, declines, tracks and
//! completes contracts. This chunk wires the sim-side contract engine
//! ([`nksp_sim::contracts`] — seeded generation, prestige × body
//! multipliers, the weighted offer pool, per-type objective
//! completion) into a working screen:
//!
//! - **OFFERED** contracts are listed with type, prestige, target body,
//!   rewards and advance. ACCEPT activates one and pays the advance into
//!   the career (stock `AcceptContract`); DECLINE removes it (stock
//!   weight −8). [`ContractManager::generate_offers`] draws a fresh
//!   batch from the weighted type pool.
//! - **ACTIVE** contracts show type, body and objective progress.
//! - Phase 1 #2: completion is per-type (stock-equivalent objectives —
//!   see `nksp_sim::contracts`). The launch flow emits
//!   [`ContractEvent::Launched`] (a prerequisite, not an objective);
//!   the flight-milestone emitters (orbit / touchdown / science /
//!   recovery) arrive with the phase 1 #2 plumbing chunk, and
//!   [`ContractManager::apply_event`] pays completions into the career.
//!
//! Structure mirrors [`super::rd_ui`]: a [`GameMode::Contracts`] gate, a
//! `dirty` rebuild flag, wholesale despawn via the [`ContractsUi`]
//! marker, dynamic rows via [`ContractRow`], and `Interaction` +
//! `Changed<Interaction>` click handling (Bevy 0.20's deprecated
//! `Interaction` API).

use bevy::prelude::*;
use nksp_sim::career::CareerState;
use nksp_sim::contracts::{
    ContractEvent, ContractInstance, Prestige, Rng, VesselInfo, WeightBook, generate,
};

use super::vab_ui::{GameMode, VabState, setup_vab};

// ── Markers ────────────────────────────────────────────────────────────

/// Marker: every Mission Control UI entity (wiped on leaving).
#[derive(Component)]
pub struct ContractsUi;

/// Marker: one dynamic contract row (wiped + rebuilt on every change).
#[derive(Component)]
pub struct ContractRow;

/// What a clicked Mission Control button does.
#[derive(Clone, Copy)]
pub enum ContractsActionKind {
    /// Accept the offered contract at this index.
    Accept(usize),
    /// Decline the offered contract at this index.
    Decline(usize),
    /// Draw a fresh batch of offers.
    Generate,
    /// Return to the VAB.
    Back,
}

#[derive(Component)]
pub struct ContractsAction(pub ContractsActionKind);

// ── The contract manager (app-side aggregate) ──────────────────────────

/// Fixed seed for the offer RNG so generation is reproducible; giving
/// each career a random seed is a documented follow-up.
const OFFER_SEED: u64 = 2026_12_30;

/// Target bodies the offer generator uses — the bodies this build
/// models. Stock weights bodies per type; a uniform pick is documented.
const OFFER_BODIES: [&str; 4] = ["Kerbin", "Mun", "Minmus", "Duna"];

/// Mission Control's working state: the offers on the table, the
/// contracts the player accepted, and the stock weight book.
#[derive(Resource)]
pub struct ContractManager {
    /// Contracts currently on offer (state `Offered`).
    pub offered: Vec<ContractInstance>,
    /// Contracts the player accepted (state `Active`).
    pub active: Vec<ContractInstance>,
    /// Stock per-type offer weights (accept/decline adjust them).
    pub weights: WeightBook,
    /// Seeded generator for offers.
    pub rng: Rng,
    /// Completed-contract counter (payouts already applied).
    pub completed: usize,
    /// Failed-contract counter.
    pub failed: usize,
    /// Last action error (shown in the status line).
    pub error: Option<String>,
    /// Set by any change; the UI rebuild consumes it.
    pub dirty: bool,
}

impl Default for ContractManager {
    fn default() -> Self {
        Self {
            offered: Vec::new(),
            active: Vec::new(),
            weights: WeightBook::new(),
            rng: Rng::new(OFFER_SEED),
            completed: 0,
            failed: 0,
            error: None,
            dirty: true,
        }
    }
}

impl ContractManager {
    /// Draw `count` new offers from the weighted type pool. Prestige and
    /// target body are random draws off the seeded rng (stock scales
    /// prestige with reputation and weights bodies per type — both are
    /// documented follow-ups).
    pub fn generate_offers(&mut self, count: usize) {
        for _ in 0..count {
            let Some(template) = self.weights.pick(&mut self.rng) else {
                continue;
            };
            let prestige = match self.rng.range(0, 2) {
                0 => Prestige::Trivial,
                1 => Prestige::Significant,
                _ => Prestige::Exceptional,
            };
            let body = OFFER_BODIES[self.rng.range(0, (OFFER_BODIES.len() - 1) as i64) as usize];
            self.offered
                .push(generate(template, prestige, body, &mut self.rng));
        }
        self.error = None;
        self.dirty = true;
    }

    /// Accept the offered contract at `idx`: activate it and pay the
    /// advance into the career (stock `ContractSystem.AcceptContract`).
    pub fn accept(&mut self, idx: usize, career: &mut CareerState) {
        if idx >= self.offered.len() {
            self.error = Some("That offer is gone.".into());
            self.dirty = true;
            return;
        }
        let mut c = self.offered.remove(idx);
        if c.accept() {
            career.earn_funds(c.advance);
            self.weights.on_accept(c.type_id);
            self.active.push(c);
            self.error = None;
        }
        self.dirty = true;
    }

    /// Decline the offered contract at `idx` (stock weight −8).
    pub fn decline(&mut self, idx: usize) {
        if idx < self.offered.len() {
            let c = self.offered.remove(idx);
            self.weights.on_decline(c.type_id);
            self.error = None;
        }
        self.dirty = true;
    }

    /// Advance every ACTIVE contract with a gameplay event; completed
    /// contracts pay their rewards into the career. Returns the number
    /// of contracts that completed on this event.
    pub fn apply_event(&mut self, event: &ContractEvent, career: &mut CareerState) -> usize {
        let mut completed = 0;
        let mut i = 0;
        while i < self.active.len() {
            if self.active[i].apply(event) {
                let done = self.active.remove(i);
                done.payout(career);
                self.completed += 1;
                completed += 1;
            } else {
                i += 1;
            }
        }
        self.dirty = true;
        completed
    }
}

// ── Pure display helpers (unit-tested) ─────────────────────────────────

/// Stock prestige tier name.
pub fn prestige_name(p: Prestige) -> &'static str {
    match p {
        Prestige::Trivial => "Trivial",
        Prestige::Significant => "Significant",
        Prestige::Exceptional => "Exceptional",
    }
}

/// Human-readable deadline ("no deadline" vs "N days").
pub fn deadline_text(days: Option<i64>) -> String {
    match days {
        None => "no deadline".into(),
        Some(d) => format!("{d}-day deadline"),
    }
}

/// One-line summary of an offered contract for the list row.
pub fn offer_summary(c: &ContractInstance) -> String {
    format!(
        "{} · {} · {} — reward {:.0} funds, {:.0} rep, {:.0} sci · advance {:.0} · {}",
        c.type_id,
        prestige_name(c.prestige),
        c.body,
        c.reward_funds,
        c.reward_reputation,
        c.reward_science,
        c.advance,
        deadline_text(c.deadline_days),
    )
}

/// One-line summary of an active contract for the list row.
pub fn active_summary(c: &ContractInstance) -> String {
    format!(
        "{} · {} — progress {} (expires in {} days)",
        c.type_id, c.body, c.progress, c.expires_in_days
    )
}

// ── UI construction helpers (mirror rd_ui, carry the ContractsUi marker) ──

const BG: Color = Color::srgb(0.08, 0.09, 0.12);
const PANEL: Color = Color::srgb(0.13, 0.14, 0.18);
const PANEL_BORDER: Color = Color::srgb(0.35, 0.38, 0.45);
const BUTTON: Color = Color::srgb(0.2, 0.22, 0.28);
const ACCENT: Color = Color::srgb(0.85, 0.45, 0.1);
const SUB: Color = Color::srgb(0.65, 0.68, 0.72);
const ERROR: Color = Color::srgb(0.95, 0.4, 0.35);
const GOOD: Color = Color::srgb(0.3, 0.75, 0.4);
const FUNDS: Color = Color::srgb(0.95, 0.8, 0.3);

fn panel(left: f32, width: f32) -> impl Bundle {
    (
        ContractsUi,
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
        ContractsUi,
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
    action: ContractsActionKind,
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    bg: Color,
) -> impl Bundle {
    (
        ContractsUi,
        ContractsAction(action),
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

/// Spawn one dynamic contract row (a summary label). Rows carry both
/// markers so a rebuild wipes them and leaving wipes everything.
fn spawn_row(commands: &mut Commands, text: &str, left: f32, top: f32, color: Color) {
    commands.spawn((
        ContractsUi,
        ContractRow,
        Text::new(text),
        TextFont {
            font_size: FontSize::Px(11.0),
            ..default()
        },
        TextColor(color),
        Node {
            position_type: PositionType::Absolute,
            left: px(left),
            top: px(top),
            width: px(560.0),
            overflow: Overflow::clip(),
            ..default()
        },
    ));
}

/// Spawn the ACCEPT / DECLINE buttons for one offered-contract row.
fn spawn_offer_buttons(commands: &mut Commands, idx: usize, top: f32) {
    commands.spawn(button(
        "ACCEPT",
        ContractsActionKind::Accept(idx),
        28.0,
        top,
        100.0,
        26.0,
        GOOD,
    ));
    commands.spawn(button(
        "DECLINE",
        ContractsActionKind::Decline(idx),
        136.0,
        top,
        100.0,
        26.0,
        BUTTON,
    ));
}

/// Entities of the Mission Control texts that update in place.
#[derive(Resource)]
pub struct ContractsHud {
    pub status: Entity,
    pub error: Entity,
}

/// Spawn the Mission Control screen: 2D camera, panels, static labels,
/// buttons. The dynamic contract rows are spawned by the first rebuild.
pub fn setup_contracts(commands: &mut Commands) {
    commands.spawn((ContractsUi, Camera2d));
    commands.spawn((
        ContractsUi,
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            ..default()
        },
        BackgroundColor(BG),
    ));

    // Offers panel (left).
    commands.spawn(panel(16.0, 600.0));
    commands.spawn(label(
        "OFFERED CONTRACTS",
        28.0,
        26.0,
        17.0,
        Color::WHITE,
        400.0,
    ));
    commands.spawn(label(
        "accept pays the advance · decline lowers its offer weight",
        28.0,
        48.0,
        10.0,
        SUB,
        560.0,
    ));

    // Active panel (right).
    commands.spawn(panel(632.0, 330.0));
    commands.spawn(label(
        "ACTIVE CONTRACTS",
        644.0,
        26.0,
        15.0,
        Color::WHITE,
        300.0,
    ));

    // Status + error (in-place, bottom of the active panel).
    let status = commands
        .spawn(label("", 644.0, 480.0, 12.0, FUNDS, 300.0))
        .id();
    let error = commands
        .spawn(label("", 644.0, 540.0, 12.0, ERROR, 300.0))
        .id();

    commands.spawn(label(
        "Contracts complete from flight events\n(launching advances them).",
        644.0,
        590.0,
        11.0,
        SUB,
        300.0,
    ));

    commands.spawn(button(
        "GENERATE OFFERS",
        ContractsActionKind::Generate,
        28.0,
        636.0,
        220.0,
        44.0,
        ACCENT,
    ));
    commands.spawn(button(
        "◀ BACK",
        ContractsActionKind::Back,
        812.0,
        16.0,
        150.0,
        32.0,
        BUTTON,
    ));

    commands.insert_resource(ContractsHud { status, error });
}

// ── The one Mission Control system: input + rebuild ────────────────────

pub fn contracts_ui_system(
    mut commands: Commands,
    mut mode: ResMut<GameMode>,
    mut mgr: ResMut<ContractManager>,
    mut career: ResMut<CareerState>,
    mut hud: ResMut<ContractsHud>,
    mut vab: ResMut<VabState>,
    clicks: Query<(Entity, &Interaction, &ContractsAction), Changed<Interaction>>,
    ui_entities: Query<Entity, With<ContractsUi>>,
    rows: Query<Entity, With<ContractRow>>,
    mut texts: Query<&mut Text>,
) {
    if *mode != GameMode::Contracts {
        return;
    }

    for (_e, interaction, action) in clicks.iter() {
        if *interaction != Interaction::Pressed {
            continue;
        }
        match action.0 {
            ContractsActionKind::Accept(idx) => mgr.accept(idx, &mut career),
            ContractsActionKind::Decline(idx) => mgr.decline(idx),
            ContractsActionKind::Generate => mgr.generate_offers(3),
            ContractsActionKind::Back => {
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

    if !mgr.dirty {
        return;
    }
    mgr.dirty = false;
    rebuild(
        &mut commands,
        &mgr,
        hud.as_mut(),
        &mut texts,
        &rows,
        career.funds,
        career.reputation,
    );
}

/// Rebuild the dynamic contract rows + the in-place status/error labels.
fn rebuild(
    commands: &mut Commands,
    mgr: &ContractManager,
    hud: &mut ContractsHud,
    texts: &mut Query<&mut Text>,
    rows: &Query<Entity, With<ContractRow>>,
    funds: f64,
    reputation: f64,
) {
    // Wipe previous rows (buttons ride along: they carry the row marker).
    for e in rows.iter() {
        commands.entity(e).despawn_children();
        commands.entity(e).despawn();
    }

    // Offered rows: summary + ACCEPT/DECLINE buttons, stacked.
    let mut y = 76.0f32;
    for (idx, c) in mgr.offered.iter().enumerate() {
        spawn_row(commands, &offer_summary(c), 28.0, y, Color::WHITE);
        spawn_offer_buttons(commands, idx, y + 24.0);
        y += 58.0;
    }
    if mgr.offered.is_empty() {
        spawn_row(
            commands,
            "No offers on the table — GENERATE OFFERS.",
            28.0,
            y,
            SUB,
        );
    }

    // Active rows.
    let mut ay = 60.0f32;
    for c in mgr.active.iter() {
        spawn_row(commands, &active_summary(c), 644.0, ay, GOOD);
        ay += 30.0;
    }
    if mgr.active.is_empty() {
        spawn_row(commands, "No active contracts.", 644.0, ay, SUB);
    }

    // In-place: career status.
    if let Ok(mut t) = texts.get_mut(hud.status) {
        t.0 = format!(
            "Funds: {:.0}\nRep: {:.0}\nCompleted: {} · Failed: {}",
            funds, reputation, mgr.completed, mgr.failed
        );
    }

    // In-place: error line.
    if let Ok(mut t) = texts.get_mut(hud.error) {
        t.0 = mgr.error.clone().unwrap_or_default();
    }
}

// ── Tests ──────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use nksp_sim::contracts::ContractState;

    #[test]
    fn prestige_and_deadline_helpers_read_well() {
        assert_eq!(prestige_name(Prestige::Trivial), "Trivial");
        assert_eq!(prestige_name(Prestige::Exceptional), "Exceptional");
        assert_eq!(deadline_text(None), "no deadline");
        assert_eq!(deadline_text(Some(21)), "21-day deadline");
    }

    #[test]
    fn generate_offers_draws_the_requested_count() {
        let mut mgr = ContractManager::default();
        mgr.generate_offers(3);
        assert_eq!(mgr.offered.len(), 3);
        assert!(
            mgr.offered
                .iter()
                .all(|c| c.state == ContractState::Offered)
        );
        let body = mgr.offered[0].body.as_str();
        assert!(OFFER_BODIES.contains(&body));
        // Deterministic for the fixed seed.
        let mut mgr2 = ContractManager::default();
        mgr2.generate_offers(3);
        assert_eq!(mgr.offered[0].type_id, mgr2.offered[0].type_id);
        assert_eq!(mgr.offered[0].body, mgr2.offered[0].body);
    }

    #[test]
    fn accept_activates_and_pays_the_advance() {
        let mut mgr = ContractManager::default();
        let mut career = CareerState::new();
        mgr.generate_offers(1);
        let advance = mgr.offered[0].advance;
        let type_id = mgr.offered[0].type_id;
        mgr.accept(0, &mut career);
        assert_eq!(mgr.offered.len(), 0);
        assert_eq!(mgr.active.len(), 1);
        assert_eq!(mgr.active[0].state, ContractState::Active);
        // Stock start 25 000 + the advance.
        assert_eq!(career.funds, 25_000.0 + advance);
        // Accepting raises the type's offer weight (stock +12).
        assert_eq!(mgr.weights.get(type_id), 42);
    }

    #[test]
    fn decline_removes_and_lowers_the_weight() {
        let mut mgr = ContractManager::default();
        mgr.generate_offers(1);
        let type_id = mgr.offered[0].type_id;
        mgr.decline(0);
        assert_eq!(mgr.offered.len(), 0);
        assert_eq!(mgr.active.len(), 0);
        // Stock decline is −8.
        assert_eq!(mgr.weights.get(type_id), 22);
    }

    #[test]
    fn launch_alone_advances_no_per_type_contract() {
        // Phase 1 #2: objectives are per-type (stock-equivalent) — a
        // bare launch is a prerequisite, not an objective.
        let mut mgr = ContractManager::default();
        let mut career = CareerState::new();
        mgr.generate_offers(1);
        mgr.accept(0, &mut career);
        assert_eq!(mgr.active.len(), 1);
        let funds_after_advance = career.funds;
        let completed = mgr.apply_event(&ContractEvent::Launched, &mut career);
        assert_eq!(completed, 0);
        assert_eq!(mgr.active.len(), 1);
        assert_eq!(mgr.completed, 0);
        assert_eq!(career.funds, funds_after_advance);
    }

    #[test]
    fn completing_through_the_manager_pays_the_reward() {
        // Whatever type the fixed seed draws, drive its stock-equivalent
        // completion through the manager and verify the payout lands.
        // The loop covers multi-step objectives (Survey tiers 1-3,
        // Grand's three distinct bodies).
        let mut mgr = ContractManager::default();
        let mut career = CareerState::new();
        mgr.generate_offers(1);
        mgr.accept(0, &mut career);
        let type_id = mgr.active[0].type_id;
        let body = mgr.active[0].body.clone();
        let reward = mgr.active[0].reward_funds;
        let funds_before = career.funds;
        let visit_bodies = ["Kerbin", "Mun", "Minmus", "Duna"];
        let mut completed = 0;
        for iter in 0..4 {
            let b = if type_id == "Grand" {
                visit_bodies[iter].to_string()
            } else {
                body.clone()
            };
            let vi = |mass: f64, flag: bool, wheels: bool| VesselInfo {
                mass_kg: mass,
                has_flag: flag,
                has_wheels: wheels,
                ..Default::default()
            };
            let event = match type_id {
                "Survey" | "Science" => ContractEvent::ScienceCollected {
                    body: b,
                    points: 5.0,
                },
                "ARM" => ContractEvent::AsteroidEncounter {
                    // Phase 1 #6: the redirect completes on an
                    // asteroid encounter, not a bare orbit.
                    vessel: vi(0.0, false, false),
                },
                "Satellite" | "Sentinel" | "VesselRepair" | "OrbitalConstruction" => {
                    ContractEvent::ReachedOrbit {
                        body: b,
                        eccentricity: 0.1,
                        vessel: vi(0.0, false, false),
                    }
                }
                "CometDetection" => ContractEvent::ReachedOrbit {
                    body: b,
                    eccentricity: 0.6,
                    vessel: vi(0.0, false, false),
                },
                "Station" => ContractEvent::ReachedOrbit {
                    body: b,
                    eccentricity: 0.1,
                    vessel: vi(5000.0, false, false),
                },
                "Base" => ContractEvent::Landed {
                    body: b,
                    vessel: vi(5000.0, false, false),
                },
                "Flag" => ContractEvent::Landed {
                    body: b,
                    vessel: vi(0.0, true, false),
                },
                "RoverConstruction" => ContractEvent::Landed {
                    body: b,
                    vessel: vi(0.0, false, true),
                },
                "ISRU" | "CometSample" | "Tour" => ContractEvent::Landed {
                    body: b,
                    vessel: vi(0.0, false, false),
                },
                "Grand" => ContractEvent::ReachedOrbit {
                    body: b,
                    eccentricity: 0.1,
                    vessel: vi(0.0, false, false),
                },
                "Recovery" => ContractEvent::VesselRecovered { pid: "p".into() },
                "Test" => ContractEvent::PartsTested { count: 1 },
                "Progression" => ContractEvent::RecordFlight {
                    speed_ms: 3000.0,
                    distance_m: 0.0,
                },
                other => panic!("unhandled {other}"),
            };
            completed += mgr.apply_event(&event, &mut career);
            if completed > 0 {
                break;
            }
        }
        assert_eq!(completed, 1, "{type_id} did not complete");
        assert_eq!(mgr.active.len(), 0);
        assert_eq!(mgr.completed, 1);
        // Completion paid the reward on top of the advance.
        assert!((career.funds - funds_before) >= reward - 1e-6);
    }

    #[test]
    fn accept_out_of_range_sets_an_error_not_a_panic() {
        let mut mgr = ContractManager::default();
        let mut career = CareerState::new();
        mgr.accept(5, &mut career);
        assert!(mgr.error.is_some());
        assert_eq!(career.funds, 25_000.0);
    }
}
