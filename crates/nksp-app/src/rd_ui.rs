//! NexKSP — M5 chunk 13: the R&D / tech-tree screen (Bevy UI).
//!
//! The stock KSP research facility, rendered as the real tech tree: all
//! 63 nodes from [`nksp_sim::tech_tree::NODES`] are drawn at their stock
//! canvas positions (`TechNode::pos`, rescaled to screen space), colour
//! coded by state —
//!
//! - **green** = unlocked,
//! - **orange** = researchable right now (prerequisites met),
//! - **grey** = locked,
//! - **yellow** = the currently selected node.
//!
//! Clicking a node selects it and shows its title/description/cost in
//! the side panel; the RESEARCH button spends science via
//! [`TechState::research`] (which enforces the any/all parent rule and
//! the science bank). Stock tech-tree *connection lines* between parent
//! and child nodes are drawn (M6) as thin segments beneath the node
//! boxes; the spatial arrangement mirrors the stock graph.
//!
//! Structure mirrors [`super::vab_ui`]: a [`GameMode::Rd`] gate, a
//! `dirty` rebuild flag, wholesale despawn via the [`RdUi`] marker, and
//! `Interaction` + `Changed<Interaction>` click handling (Bevy 0.20
//! still supports the deprecated `Interaction` API).

use bevy::prelude::*;
use nksp_sim::science::ScienceStore;
use nksp_sim::tech::{TechError, TechState};
use nksp_sim::tech_tree::{NODES, TechNode, by_id};

use super::vab_ui::{GameMode, VabState, setup_vab};

// ── Markers ────────────────────────────────────────────────────────────

/// Marker: every R&D UI entity (despawned wholesale on leaving).
#[derive(Component)]
pub struct RdUi;

/// Marker: one tech-tree node box (rebuilt on every change).
#[derive(Component)]
pub struct RdNode;

/// Marker: one stock tech-tree connection line (rebuilt with the nodes).
#[derive(Component)]
pub struct RdEdge;

/// What a clicked R&D button does.
#[derive(Clone, Copy)]
pub enum RdActionKind {
    /// Select this node for inspection.
    Select(&'static str),
    /// Research the selected node (spends science).
    Research,
    /// Return to the VAB.
    Back,
}

#[derive(Component)]
pub struct RdAction(pub RdActionKind);

// ── State ──────────────────────────────────────────────────────────────

/// The R&D screen's working state.
#[derive(Resource)]
pub struct RdState {
    /// Currently selected node id (shown in the detail panel).
    pub selected: Option<&'static str>,
    /// Last research error (shown under the detail panel).
    pub error: Option<String>,
    /// Set by any change; the UI rebuild consumes it.
    pub dirty: bool,
}

impl Default for RdState {
    fn default() -> Self {
        Self {
            selected: None,
            error: None,
            dirty: true, // build the first frame
        }
    }
}

/// Entities of the R&D UI texts that update in place.
#[derive(Resource)]
pub struct RdHud {
    pub science: Entity,
    pub detail: Entity,
    pub error: Entity,
}

// ── Palette (mirrors vab_ui, plus the node-state colours) ──────────────

const BG: Color = Color::srgb(0.08, 0.09, 0.12);
const PANEL: Color = Color::srgb(0.13, 0.14, 0.18);
const PANEL_BORDER: Color = Color::srgb(0.35, 0.38, 0.45);
const BUTTON: Color = Color::srgb(0.2, 0.22, 0.28);
const ACCENT: Color = Color::srgb(0.85, 0.45, 0.1);
const SUB: Color = Color::srgb(0.65, 0.68, 0.72);
const ERROR: Color = Color::srgb(0.95, 0.4, 0.35);
const UNLOCKED: Color = Color::srgb(0.3, 0.75, 0.4);
const RESEARCHABLE: Color = Color::srgb(0.85, 0.45, 0.1);
const LOCKED: Color = Color::srgb(0.32, 0.35, 0.42);
const SELECTED: Color = Color::srgb(0.95, 0.8, 0.3);
const SCIENCE: Color = Color::srgb(0.45, 0.85, 0.95);
const LINE_COLOR: Color = Color::srgba(0.55, 0.58, 0.66, 0.85);
const LINE_W: f32 = 2.0;

// ── Stock-canvas → screen mapping ──────────────────────────────────────
//
// `TechNode::pos` values (from the stock TechTree.cfg) span the ranges
// below. They are linearly rescaled into the tree panel's view box so
// the whole graph fits on screen while preserving the stock layout.

const TREE_MIN_X: f32 = -2568.0;
const TREE_MAX_X: f32 = -952.0;
const TREE_MIN_Y: f32 = 711.1;
const TREE_MAX_Y: f32 = 1635.0;

const VIEW_LEFT: f32 = 28.0;
const VIEW_TOP: f32 = 72.0;
const VIEW_W: f32 = 600.0;
const VIEW_H: f32 = 580.0;
const NODE_W: f32 = 84.0;
const NODE_H: f32 = 28.0;

/// Map a stock-canvas x into the tree panel's screen space.
pub fn map_x(x: f32) -> f32 {
    VIEW_LEFT + (x - TREE_MIN_X) / (TREE_MAX_X - TREE_MIN_X) * (VIEW_W - NODE_W)
}

/// Map a stock-canvas y into the tree panel's screen space.
pub fn map_y(y: f32) -> f32 {
    VIEW_TOP + (y - TREE_MIN_Y) / (TREE_MAX_Y - TREE_MIN_Y) * (VIEW_H - NODE_H)
}

/// The visual state a node is drawn in (unit-tested, independent of
/// the colour constants).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeVisual {
    Selected,
    Unlocked,
    Researchable,
    Locked,
}

/// Classify a node given the tech state + the current selection.
pub fn node_state(tech: &TechState, id: &str, selected: Option<&'static str>) -> NodeVisual {
    if selected == Some(id) {
        NodeVisual::Selected
    } else if tech.is_unlocked(id) {
        NodeVisual::Unlocked
    } else if tech.researchable(id) {
        NodeVisual::Researchable
    } else {
        NodeVisual::Locked
    }
}

fn visual_color(v: NodeVisual) -> Color {
    match v {
        NodeVisual::Selected => SELECTED,
        NodeVisual::Unlocked => UNLOCKED,
        NodeVisual::Researchable => RESEARCHABLE,
        NodeVisual::Locked => LOCKED,
    }
}

/// Truncate a node title to fit the small node box.
pub fn short_title(title: &str) -> String {
    if title.chars().count() <= 14 {
        title.to_string()
    } else {
        let s: String = title.chars().take(13).collect();
        format!("{s}…")
    }
}

/// Human-readable research failure (shown in the error line).
pub fn format_tech_error(e: &TechError, id: &str) -> String {
    match e {
        TechError::UnknownNode(_) => format!("{id}: unknown node."),
        TechError::AlreadyUnlocked(_) => format!("{id} is already researched."),
        TechError::NotResearchable(_) => format!("{id}: unlock its prerequisites first."),
        TechError::InsufficientScience { need, have } => {
            format!("Need {need:.0} science, have {have:.0}.")
        }
    }
}

// ── UI construction helpers (mirror vab_ui, carry the RdUi marker) ─────

fn panel(left: f32, width: f32) -> impl Bundle {
    (
        RdUi,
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
        RdUi,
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
            width: px(300.0),
            overflow: Overflow::clip(),
            ..default()
        },
    )
}

fn button(
    text: &str,
    action: RdActionKind,
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    bg: Color,
) -> impl Bundle {
    (
        RdUi,
        RdAction(action),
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

/// Spawn one tech-tree node box at its mapped stock position.
fn spawn_node(commands: &mut Commands, node: &TechNode, color: Color) {
    let sx = map_x(node.pos.0);
    let sy = map_y(node.pos.1);
    commands.spawn((
        RdUi,
        RdNode,
        // Nodes are clickable: carry the same action a button does so the
        // `Changed<Interaction>` query (which requires `RdAction`) routes a
        // node press to node selection.
        RdAction(RdActionKind::Select(node.id)),
        Interaction::default(),
        Node {
            position_type: PositionType::Absolute,
            left: px(sx),
            top: px(sy),
            width: px(NODE_W),
            height: px(NODE_H),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            border_radius: BorderRadius::MAX,
            ..default()
        },
        BackgroundColor(color),
        BorderColor::all(PANEL_BORDER),
        children![(
            Text::new(short_title(node.title)),
            TextFont {
                font_size: FontSize::Px(8.0),
                ..default()
            },
            TextColor(Color::WHITE),
        )],
    ));
}

/// Every stock parent→child connection, as a pair of stock-canvas
/// positions `(parent.pos, child.pos)`. Pure + unit-tested; the renderer
/// maps these to screen space and draws one segment per edge.
pub fn tree_edges() -> Vec<((f32, f32), (f32, f32))> {
    let mut edges = Vec::new();
    for child in NODES {
        for parent_id in child.parents {
            if let Some(parent) = NODES.iter().find(|n| n.id == *parent_id) {
                edges.push((parent.pos, child.pos));
            }
        }
    }
    edges
}

/// Geometry for one connection line drawn as a rotated UI bar in the
/// CSS-like Bevy-UI model: `left`/`top` place the bar's top-left corner
/// and `Transform` rotation pivots around its centre (Bevy stores a node
/// centre in its global transform). Returns
/// `(left, top, width, height, rotation_z)`, centred on the segment's
/// midpoint so the bar spans exactly `a`→`b`. `None` when the segment is
/// degenerate (< 1 px).
pub fn line_bar(a: (f32, f32), b: (f32, f32), thickness: f32) -> Option<(f32, f32, f32, f32, f32)> {
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1.0 {
        return None;
    }
    let ang = dy.atan2(dx);
    let mx = (a.0 + b.0) * 0.5;
    let my = (a.1 + b.1) * 0.5;
    Some((mx - len * 0.5, my - thickness * 0.5, len, thickness, ang))
}

/// Spawn the stock connection lines (one thin segment per parent→child
/// edge) beneath the node boxes.
fn spawn_edges(commands: &mut Commands) {
    for (pp, cp) in tree_edges() {
        // Node-box centres in screen space.
        let a = (map_x(pp.0) + NODE_W / 2.0, map_y(pp.1) + NODE_H / 2.0);
        let b = (map_x(cp.0) + NODE_W / 2.0, map_y(cp.1) + NODE_H / 2.0);
        if let Some((left, top, width, height, ang)) = line_bar(a, b, LINE_W) {
            commands.spawn((
                RdUi,
                RdEdge,
                Node {
                    position_type: PositionType::Absolute,
                    left: px(left),
                    top: px(top),
                    width: px(width),
                    height: px(height),
                    ..default()
                },
                BackgroundColor(LINE_COLOR),
                Transform::from_rotation(Quat::from_rotation_z(ang)),
            ));
        }
    }
}

/// Spawn the R&D screen: 2D camera, panels, static labels, buttons.
/// The node boxes are spawned by the first rebuild (which needs the
/// tech state).
pub fn setup_rd(commands: &mut Commands) {
    commands.spawn((RdUi, Camera2d));
    commands.spawn((
        RdUi,
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            ..default()
        },
        BackgroundColor(BG),
    ));

    // Tech-tree panel (left).
    commands.spawn(panel(16.0, 632.0));
    commands.spawn(label("TECH TREE", 28.0, 26.0, 17.0, Color::WHITE));
    commands.spawn(label(
        "green unlocked · orange researchable · grey locked",
        28.0,
        48.0,
        10.0,
        SUB,
    ));

    // Detail panel (right).
    commands.spawn(panel(664.0, 300.0));
    commands.spawn(label("SELECTED NODE", 676.0, 26.0, 15.0, Color::WHITE));
    let science = commands.spawn(label("", 676.0, 52.0, 13.0, SCIENCE)).id();
    let detail = commands
        .spawn(label("", 676.0, 84.0, 12.0, Color::WHITE))
        .id();
    let error = commands.spawn(label("", 676.0, 430.0, 12.0, ERROR)).id();
    commands.spawn(label(
        "Click a node, then RESEARCH.\nScience is spent from the bank.",
        676.0,
        520.0,
        11.0,
        SUB,
    ));
    commands.spawn(button(
        "RESEARCH",
        RdActionKind::Research,
        676.0,
        610.0,
        276.0,
        44.0,
        ACCENT,
    ));
    commands.spawn(button(
        "◀ BACK",
        RdActionKind::Back,
        812.0,
        16.0,
        150.0,
        32.0,
        BUTTON,
    ));

    commands.insert_resource(RdHud {
        science,
        detail,
        error,
    });
    // Reset the working state on every entry (clears a stale selection
    // and flags the first rebuild).
    commands.insert_resource(RdState::default());
}

// ── The one R&D system: input + rebuild ────────────────────────────────

pub fn rd_ui_system(
    mut commands: Commands,
    mut mode: ResMut<GameMode>,
    mut rd: ResMut<RdState>,
    mut hud: ResMut<RdHud>,
    mut tech: ResMut<TechState>,
    mut science: ResMut<ScienceStore>,
    mut vab: ResMut<VabState>,
    clicks: Query<(Entity, &Interaction, &RdAction), Changed<Interaction>>,
    rd_entities: Query<Entity, With<RdUi>>,
    nodes: Query<Entity, With<RdNode>>,
    edges: Query<Entity, With<RdEdge>>,
    mut texts: Query<&mut Text>,
) {
    if *mode != GameMode::Rd {
        return;
    }

    for (_e, interaction, action) in clicks.iter() {
        if *interaction != Interaction::Pressed {
            continue;
        }
        match action.0 {
            RdActionKind::Select(id) => {
                rd.selected = Some(id);
                rd.error = None;
                rd.dirty = true;
            }
            RdActionKind::Research => {
                if let Some(id) = rd.selected {
                    match tech.research(id, &mut science) {
                        Ok(_) => rd.error = None,
                        Err(e) => rd.error = Some(format_tech_error(&e, id)),
                    }
                    rd.dirty = true;
                }
            }
            RdActionKind::Back => {
                for e in rd_entities.iter() {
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

    if !rd.dirty {
        return;
    }
    rd.dirty = false;
    rebuild(
        &mut commands,
        rd.as_mut(),
        hud.as_mut(),
        &mut texts,
        &nodes,
        &edges,
        &tech,
        &science,
    );
}

/// Rebuild the node boxes + the in-place labels.
fn rebuild(
    commands: &mut Commands,
    rd: &mut RdState,
    hud: &mut RdHud,
    texts: &mut Query<&mut Text>,
    nodes: &Query<Entity, With<RdNode>>,
    edges: &Query<Entity, With<RdEdge>>,
    tech: &TechState,
    science: &ScienceStore,
) {
    // Wipe previous node boxes (their title text rides along).
    for e in nodes.iter() {
        commands.entity(e).despawn_children();
        commands.entity(e).despawn();
    }
    // Wipe previous connection lines.
    for e in edges.iter() {
        commands.entity(e).despawn();
    }

    // Connection lines first so the node boxes render on top of them.
    spawn_edges(commands);

    // One box per stock node, at its mapped position, in its state colour.
    for node in NODES {
        let visual = node_state(tech, node.id, rd.selected);
        spawn_node(commands, node, visual_color(visual));
    }

    // In-place: science bank.
    if let Ok(mut t) = texts.get_mut(hud.science) {
        t.0 = format!("Science: {:.0} points", science.points);
    }

    // In-place: selected-node detail.
    let selected = rd.selected.and_then(|id| by_id(id));
    if let Ok(mut t) = texts.get_mut(hud.detail) {
        match selected {
            None => t.0 = "Click a node to inspect it.".into(),
            Some(n) => {
                let state = if tech.is_unlocked(n.id) {
                    "UNLOCKED"
                } else if tech.researchable(n.id) {
                    "RESEARCHABLE"
                } else {
                    "LOCKED"
                };
                let prereq = if n.parents.is_empty() {
                    "none".to_string()
                } else {
                    n.parents.join(", ")
                };
                let rule = if n.any_to_unlock { " (any)" } else { " (all)" };
                t.0 = format!(
                    "{}\n\n{}\n\nCost: {:.0} science\nState: {}\nNeeds: {}{}",
                    n.title, n.description, n.cost, state, prereq, rule
                );
            }
        }
    }

    // In-place: error line.
    if let Ok(mut t) = texts.get_mut(hud.error) {
        t.0 = rd.error.clone().unwrap_or_default();
    }
}

// ── Tests ──────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_x_maps_canvas_extremes_to_view_box() {
        assert!((map_x(TREE_MIN_X) - VIEW_LEFT).abs() < 1e-3);
        assert!((map_x(TREE_MAX_X) - (VIEW_LEFT + VIEW_W - NODE_W)).abs() < 1e-3);
        // Monotonic increasing across the range.
        assert!(map_x(-2000.0) > map_x(-2500.0));
    }

    #[test]
    fn map_y_maps_canvas_extremes_to_view_box() {
        assert!((map_y(TREE_MIN_Y) - VIEW_TOP).abs() < 1e-3);
        assert!((map_y(TREE_MAX_Y) - (VIEW_TOP + VIEW_H - NODE_H)).abs() < 1e-3);
    }

    #[test]
    fn tree_edges_match_the_stock_parent_links() {
        let edges = tree_edges();
        // One edge per parent link across all nodes (every reference resolves).
        let links: usize = NODES.iter().map(|n| n.parents.len()).sum();
        assert_eq!(edges.len(), links);
        // `start` is the root: it is never a child (second element).
        let start_pos = NODES.iter().find(|n| n.id == "start").unwrap().pos;
        assert!(edges.iter().all(|e| e.1 != start_pos));
        // A known stock edge exists: start -> basicRocketry.
        let br = NODES.iter().find(|n| n.id == "basicRocketry").unwrap().pos;
        assert!(edges.contains(&(start_pos, br)));
    }

    #[test]
    fn line_bar_is_centred_on_and_spans_the_segment() {
        // Horizontal segment (0,0)->(100,0): centre (50,0), no rotation.
        let (left, top, width, height, ang) = line_bar((0.0, 0.0), (100.0, 0.0), 2.0).unwrap();
        assert!((width - 100.0).abs() < 1e-3);
        assert!((height - 2.0).abs() < 1e-3);
        assert!(ang.abs() < 1e-4);
        assert!((left + width / 2.0 - 50.0).abs() < 1e-3);
        assert!((top + height / 2.0).abs() < 1e-3);
        assert!(left.abs() < 1e-3);
        assert!((top + 1.0).abs() < 1e-3);
    }

    #[test]
    fn line_bar_diagonal_rotation_and_centre() {
        // 3-4-5 triangle: length 50, midpoint (15, 20).
        let (left, top, width, height, ang) = line_bar((0.0, 0.0), (30.0, 40.0), 2.0).unwrap();
        assert!((width - 50.0).abs() < 1e-3);
        assert!((ang - 40.0f32.atan2(30.0)).abs() < 1e-5);
        assert!((left + width / 2.0 - 15.0).abs() < 1e-3);
        assert!((top + height / 2.0 - 20.0).abs() < 1e-3);
    }

    #[test]
    fn line_bar_degenerate_segment_is_none() {
        assert!(line_bar((10.0, 10.0), (10.0, 10.0), 2.0).is_none());
        assert!(line_bar((10.0, 10.0), (10.5, 10.0), 2.0).is_none());
    }

    #[test]
    fn node_state_matches_tech_state() {
        let tech = TechState::new(); // only `start` unlocked
        // start is unlocked.
        assert_eq!(node_state(&tech, "start", None), NodeVisual::Unlocked);
        // basicRocketry: parent (start) unlocked -> researchable.
        assert_eq!(
            node_state(&tech, "basicRocketry", None),
            NodeVisual::Researchable
        );
        // stability: parents locked -> locked.
        assert_eq!(node_state(&tech, "stability", None), NodeVisual::Locked);
        // Selection always wins.
        assert_eq!(
            node_state(&tech, "stability", Some("stability")),
            NodeVisual::Selected
        );
        assert_eq!(
            node_state(&tech, "start", Some("start")),
            NodeVisual::Selected
        );
    }

    #[test]
    fn short_title_truncates_long_titles() {
        assert_eq!(short_title("Start"), "Start");
        assert_eq!(short_title("Advanced Meta-Materials"), "Advanced Meta…");
        assert!(short_title("Advanced Meta-Materials").chars().count() <= 14);
    }

    #[test]
    fn tech_error_messages_are_readable() {
        assert_eq!(
            format_tech_error(&TechError::AlreadyUnlocked("x".into()), "x"),
            "x is already researched."
        );
        assert_eq!(
            format_tech_error(
                &TechError::InsufficientScience {
                    need: 10.0,
                    have: 4.0
                },
                "y"
            ),
            "Need 10 science, have 4."
        );
    }
}
