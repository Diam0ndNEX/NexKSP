//! Save/load for [`RailsFlight`] in KSP1's field vocabulary.
//!
//! Writes the same structure KSP1's `persistent.sfs` uses — a `GAME`
//! block plus `VESSEL` blocks with `ORBIT`/`PART`/`RESOURCE` sub-blocks
//! (see [`crate::sfs`] for the format itself and `testdata/` for the
//! reference files) — so NexKSP saves are readable by the same rules KSP
//! applies, and KSP saves parse with the same code.
//!
//! Field mapping (NexKSP → KSP1):
//! - `pid` — KSP-style vessel id (32 hex chars), generated at vessel
//!   creation and persisted, exactly like KSP's `pid`.
//! - `name`/`type`/`sit`/`met`/`lastUT`/`stg`/`ref`/`lat`/`lon`/`alt`/
//!   `nrm`/`rot`/`CoM` — direct counterparts; `sit` is derived from the
//!   flight mode + orbit (PRELAUNCH/SPLASHED arrive with the launch-site
//!   and water models).
//! - `ORBIT {SMA,ECC,INC,LPE,LAN,MNA,EPH,REF}` — the internal Kepler
//!   elements under KSP's names (LPE = argp, LAN = lan, MNA = mean
//!   anomaly, EPH = epoch). `ref`/`REF` index [`PROGRESSION`] (NexKSP's
//!   body catalog order: Kerbin=0, Mun=1, Minmus=2 — KSP's own index
//!   space differs).
//! - `PART` blocks — KSP's part fields (`name`, `uid`/`mid`, `parent`,
//!   `position`/`rotation`, `istg`/`dstg` staging, `mass`, `rTrf`,
//!   empty `EVENTS`/`ACTIONS`/`PARTDATA`, `RESOURCE`). Staging maps
//!   directly: `istg` = burn stage (-1 never), `dstg` = drop stage
//!   (0 never) — the same convention KSP uses.
//! - `lct`, `landedAt`, temperature fields, `srfN`/`attN` attach nodes,
//!   `MODULE` blocks: not written yet (no launch-site epoch, thermal
//!   model, attach-node model, or part modules — they arrive with M3/M4;
//!   the parser accepts them when present).
//!
//! Documented deviations (all in clearly-marked extension blocks so a KSP
//! reader ignores them):
//! - `NEXSTATE` sub-block: the exact resume state (`mode`, `pos`, `vel`,
//!   `pitch`, `pitchRate`, `throttle`, `atmRatio`) at full f64 precision.
//!   KSP derives its state from ORBIT + the attitude quaternion; the
//!   2D pitch model has no exact quaternion counterpart, so the
//!   authoritative state is stored directly and the KSP-visible fields
//!   (`lat`/`lon`/`alt`/`nrm`/`rot`/ORBIT) are written alongside for
//!   fidelity. A loaded flight resumes bit-identically.
//! - `NEXPART` sub-block: part-definition stats (`fuelCapacity`,
//!   `lengthM`, `radiusM`, `dragCd`, `dragAreaM2`, `liftAreaM2`,
//!   `ignited`, `ENGINE` (+ `airBreathing`).
//!   KSP rebuilds parts from its catalog by name; NexKSP has no catalog
//!   yet (M3), so defs are stored inline. The `name` field already
//!   follows the catalog-id convention for a later migration.
//! - `GAME` block carries only the fields that exist so far (version,
//!   Mode, Seed, flag, launchID); KSP's localization/scenario fields are
//!   written as those features land. `Seed` is 0 until a seeded RNG
//!   exists (M4).

use crate::bodies::{Body, PROGRESSION};
use crate::career::CareerState;
use crate::flight::{ControlInput, VesselState};
use crate::orbit::{self, Elements};
use crate::rails::{FlightMode, RailsFlight};
#[cfg(test)]
use crate::science::ScienceStore;
use crate::sfs::{self, ConfigNode, SfsError, fmt_f32_g9};
use crate::tech::TechState;
use crate::vessel::{EngineDef, Part, PartDef, Vessel};

/// Generate a KSP-style vessel id: 32 hex chars like the `pid` values in
/// KSP saves. Time + process-counter based; no external RNG dependency.
pub fn new_pid() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u128)
        .unwrap_or(0);
    let c = COUNTER.fetch_add(1, Ordering::Relaxed) as u128;
    let id = (nanos << 64) | c | 1; // never all-zero
    format!("{:032x}", id)
}

/// Deterministic per-part uid (KSP's `uid`): FNV-1a over (vessel name,
/// part index). Stable across saves, so round-trips preserve identity
/// without storing extra state.
fn part_uid(vessel_name: &str, index: usize) -> i64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in vessel_name
        .as_bytes()
        .iter()
        .chain(format!(":{index}").as_bytes())
    {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash as i64
}

fn norm3(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn f64_triple(v: [f64; 3]) -> String {
    format!("{},{},{}", v[0], v[1], v[2])
}

fn g9_triple(v: [f64; 3]) -> String {
    format!(
        "{},{},{}",
        fmt_f32_g9(v[0] as f32),
        fmt_f32_g9(v[1] as f32),
        fmt_f32_g9(v[2] as f32)
    )
}

fn parse_triple(s: Option<&str>, key: &str) -> Result<[f64; 3], SfsError> {
    let s = s.ok_or_else(|| SfsError(format!("missing '{key}'")))?;
    let mut parts = s.split(',');
    let mut out = [0.0; 3];
    for slot in out.iter_mut() {
        let p = parts
            .next()
            .ok_or_else(|| SfsError(format!("'{key}' is not a triple: {s}")))?;
        *slot = p
            .trim()
            .parse::<f64>()
            .map_err(|_| SfsError(format!("bad float in '{key}': {p}")))?;
    }
    Ok(out)
}

/// KSP-style situation string for the current flight state.
///
/// KSP's full enum (PRELAUNCH/ORBITING/SUB_ORBITAL/ESCAPING/FLYING/
/// LANDED/SPLASHED/...) collapses to what the current mode machine can
/// distinguish: PRELAUNCH vs LANDED needs a launch-site model, SPLASHED
/// needs water — both arrive with M4.
pub fn situation(f: &RailsFlight) -> &'static str {
    let alt = norm3(f.state.pos) - f.dominant.radius_m;
    let speed = norm3(f.state.vel);
    match f.mode {
        FlightMode::Physics => {
            if alt <= 1.0 && speed < 3.0 {
                "LANDED"
            } else {
                "FLYING"
            }
        }
        FlightMode::Rails => {
            if f.elements.e >= 1.0 {
                "ESCAPING"
            } else if orbit::periapsis_alt_m(&f.elements, f.dominant) > 0.0 {
                "ORBITING"
            } else {
                "SUB_ORBITAL"
            }
        }
    }
}

/// The `GAME` block (KSP's game-settings root). Only fields that exist so
/// far are written; see the module docs.
pub fn game_node() -> ConfigNode {
    let mut g = ConfigNode::new("GAME");
    g.set("version", env!("CARGO_PKG_VERSION"));
    g.set("Mode", "SANDBOX");
    g.set("Seed", "0");
    g.set("flag", "Squad/Flags/default");
    g.set("launchID", "0");
    g
}

/// Serialize a flight as KSP root nodes: `[GAME, VESSEL]`.
pub fn flight_to_nodes(f: &RailsFlight) -> Vec<ConfigNode> {
    vec![game_node(), vessel_to_node(f)]
}

/// Serialize a flight to the KSP save-file text.
pub fn flight_to_sfs(f: &RailsFlight) -> String {
    sfs::to_sfs(&flight_to_nodes(f))
}

/// Serialize one flight as a stock `VESSEL` node (no `GAME` wrapper).
///
/// Public since Phase 1 #1: the app's persistence layer writes the launched
/// vessel into `persistent.sfs` alongside the career nodes, and needs the
/// bare `VESSEL` node (it composes its own `GAME` node with the scene marker).
pub fn vessel_to_node(f: &RailsFlight) -> ConfigNode {
    let v = &f.vessel;
    let mut n = ConfigNode::new("VESSEL");
    n.set("pid", &v.pid);
    n.set("name", &v.name);
    n.set("type", "Ship");
    let sit = situation(f);
    n.set("sit", sit);
    n.set_bool("landed", v.landed);
    n.set("landedAt", "");
    n.set_bool("splashed", v.splashed);
    n.set_bool("destroyed", v.destroyed);
    n.set_f64("met", f.t);
    n.set("lct", "0");
    n.set_f64("lastUT", f.t);
    n.set("root", "0");

    // Geodetic state (KSP lat/lon/alt). Physics ignores body rotation
    // (M1 simplification, kept), so lon is the inertial angle.
    let r = norm3(f.state.pos);
    let lat = (f.state.pos[2] / r).asin();
    let lon = f.state.pos[1].atan2(f.state.pos[0]);
    n.set_f64("lat", lat);
    n.set_f64("lon", lon);
    n.set_f64("alt", r - f.dominant.radius_m);
    n.set("hgt", "-1");
    n.set(
        "nrm",
        &g9_triple([f.state.pos[0] / r, f.state.pos[1] / r, f.state.pos[2] / r]),
    );

    // Attitude quaternion (KSP `rot`, x,y,z,w). The 2D pitch model has no
    // exact counterpart; this is the rotation about the orbit normal by
    // the pitch angle — informational. NEXSTATE carries the authoritative
    // pitch.
    let (s, c) = (f.state.pitch / 2.0).sin_cos();
    n.set(
        "rot",
        &format!(
            "{},{},{},{}",
            fmt_f32_g9(0.0),
            fmt_f32_g9(0.0),
            fmt_f32_g9(s as f32),
            fmt_f32_g9(c as f32)
        ),
    );

    // Center of mass relative to the vessel base (KSP's CoM is relative
    // to the root part; the root sits at the base of a linear stack).
    n.set(
        "CoM",
        &format!(
            "{},{},{}",
            fmt_f32_g9(0.0),
            fmt_f32_g9(v.com_y() as f32),
            fmt_f32_g9(0.0)
        ),
    );

    n.set_i64("stg", v.next_stage as i64);
    n.set("prst", "False");
    let ref_idx = PROGRESSION
        .iter()
        .position(|b| std::ptr::eq(*b, f.dominant))
        .unwrap_or(0);
    n.set_i64("ref", ref_idx as i64);
    n.set("ctrl", "True");
    n.set("cPch", "0.2");
    n.set("cHdg", "0.3");
    n.set("cMod", "0");

    // ORBIT — the internal elements under KSP's field names.
    let mut orb = ConfigNode::new("ORBIT");
    orb.set_f64("SMA", f.elements.a_m);
    orb.set_f64("ECC", f.elements.e);
    orb.set_f64("INC", f.elements.inc_rad);
    orb.set_f64("LPE", f.elements.argp_rad);
    orb.set_f64("LAN", f.elements.lan_rad);
    orb.set_f64("MNA", f.elements.m0_rad);
    orb.set_f64("EPH", f.elements.epoch_s);
    orb.set_i64("REF", ref_idx as i64);
    n.add(orb);

    // PART blocks, bottom-to-top. `position` is the part's base height in
    // vessel-base coordinates (KSP stores part positions relative to the
    // parent in a y-up frame; a linear stack reproduces that exactly).
    let mut y = 0.0;
    for (i, p) in v.parts.iter().enumerate() {
        n.add(part_to_node(p, i, &v.name, y));
        y += p.def.length_m;
    }

    // NEXSTATE — exact resume state (documented deviation).
    let mut nex = ConfigNode::new("NEXSTATE");
    nex.set(
        "mode",
        match f.mode {
            FlightMode::Physics => "Physics",
            FlightMode::Rails => "Rails",
        },
    );
    nex.set("pos", &f64_triple(f.state.pos));
    nex.set("vel", &f64_triple(f.state.vel));
    nex.set_f64("pitch", f.state.pitch);
    nex.set_f64("pitchRate", f.state.pitch_rate);
    nex.set_f64("throttle", v.throttle);
    nex.set_f64("atmRatio", v.atm_ratio);
    n.add(nex);

    n
}

fn part_to_node(p: &Part, index: usize, vessel_name: &str, base_y: f64) -> ConfigNode {
    let mut n = ConfigNode::new("PART");
    n.set("name", p.def.name);
    n.set("cid", "0");
    let uid = part_uid(vessel_name, index);
    n.set_i64("uid", uid);
    n.set_i64("mid", uid);
    n.set("launchID", "0");
    // parent = index of the parent part; the bottom part self-references
    // as 0, matching KSP's root-part convention in the reference saves.
    n.set_i64("parent", index.saturating_sub(1) as i64);
    n.set(
        "position",
        &format!(
            "{},{},{}",
            fmt_f32_g9(0.0),
            fmt_f32_g9(base_y as f32),
            fmt_f32_g9(0.0)
        ),
    );
    n.set("rotation", "0,0,0,1");
    n.set("mirror", "1,1,1");
    n.set("symMethod", "Mirror");
    n.set("autostrutMode", "Off");
    n.set("rigidAttachment", "False");
    // Staging: istg = burn stage (-1 never), dstg = drop stage (0 never)
    // — KSP's convention.
    n.set_i64("istg", p.burn_stage.map_or(-1, |s| s as i64));
    n.set("resPri", "0");
    n.set_i64("dstg", p.drop_stage.map_or(0, |s| s as i64));
    n.set("sqor", "-1");
    n.set("sepI", "-1");
    n.set("sidx", "-1");
    n.set("attm", "0");
    n.set_f64("mass", p.def.mass_dry_kg);
    n.set("state", "0");
    n.set("attached", "True");
    n.set("rTrf", &format!("{} ({})", p.def.name, vessel_name));
    n.set("modCost", "0");
    // KSP always writes these empty blocks.
    n.add(ConfigNode::new("EVENTS"));
    n.add(ConfigNode::new("ACTIONS"));
    n.add(ConfigNode::new("PARTDATA"));

    // Fuel. Single-pool model: KSP splits LiquidFuel/Oxidizer; the LF+OX
    // split arrives with the M4 resource model.
    if p.def.fuel_kg > 0.0 {
        let mut res = ConfigNode::new("RESOURCE");
        res.set("name", "LiquidFuel");
        res.set_f64("amount", p.fuel_kg);
        res.set_f64("maxAmount", p.def.fuel_kg);
        res.set("flowState", "True");
        res.set("isTweakable", "True");
        res.set("hideFlow", "False");
        res.set("isVisible", "True");
        res.set("flowMode", "Both");
        n.add(res);
    }

    // NEXPART — part-definition extras (documented deviation).
    let mut np = ConfigNode::new("NEXPART");
    np.set_f64("fuelCapacity", p.def.fuel_kg);
    np.set_f64("lengthM", p.def.length_m);
    np.set_f64("radiusM", p.def.radius_m);
    np.set_f64("dragCd", p.def.drag_cd);
    np.set_f64("dragAreaM2", p.def.drag_area_m2);
    np.set_f64("liftAreaM2", p.def.lift_area_m2);
    np.set_bool("ignited", p.ignited);
    if let Some(ls) = p.leg_state {
        np.set_i64(
            "legState",
            match ls {
                crate::landing::LegState::Retracted => 0,
                crate::landing::LegState::Deploying => 1,
                crate::landing::LegState::Deployed => 2,
                crate::landing::LegState::Retracting => 3,
            },
        );
    }
    if let Some(e) = &p.def.engine {
        let mut en = ConfigNode::new("ENGINE");
        en.set_f64("thrustN", e.thrust_n);
        en.set_f64("ispSl", e.isp_s);
        en.set_f64("ispVac", e.vac_isp_s);
        en.set_bool("airBreathing", e.air_breathing);
        np.add(en);
    }
    n.add(np);

    n
}

/// Reconstruct a flight from parsed save roots (finds the `VESSEL` block
/// wherever it is nested — top level as in `persistent.sfs`, or under
/// `GAME > FLIGHTSTATE` as in scenario saves).
pub fn flight_from_nodes(roots: &[ConfigNode]) -> Result<RailsFlight, SfsError> {
    let vessel_node = roots
        .iter()
        .find_map(|r| sfs::find_node(r, "VESSEL"))
        .ok_or_else(|| SfsError("no VESSEL node in save".to_string()))?;
    flight_from_vessel_node(vessel_node)
}

fn flight_from_vessel_node(n: &ConfigNode) -> Result<RailsFlight, SfsError> {
    let ref_idx = n
        .get_i64("ref")
        .ok_or_else(|| SfsError("VESSEL missing 'ref'".to_string()))?;
    let dominant: &'static Body = *PROGRESSION
        .get(usize::try_from(ref_idx).map_err(|_| SfsError("bad 'ref' index".to_string()))?)
        .ok_or_else(|| SfsError("bad 'ref' index".to_string()))?;

    let t = n
        .get_f64("met")
        .ok_or_else(|| SfsError("VESSEL missing 'met'".to_string()))?;
    let next_stage = u32::try_from(
        n.get_i64("stg")
            .ok_or_else(|| SfsError("VESSEL missing 'stg'".to_string()))?,
    )
    .map_err(|_| SfsError("bad 'stg'".to_string()))?;

    let nex = n
        .node("NEXSTATE")
        .ok_or_else(|| SfsError("VESSEL missing NEXSTATE".to_string()))?;
    let mode = match nex.get("mode") {
        Some("Rails") => FlightMode::Rails,
        _ => FlightMode::Physics,
    };
    let pos = parse_triple(nex.get("pos"), "NEXSTATE.pos")?;
    let vel = parse_triple(nex.get("vel"), "NEXSTATE.vel")?;
    let pitch = nex
        .get_f64("pitch")
        .ok_or_else(|| SfsError("NEXSTATE missing 'pitch'".to_string()))?;
    let pitch_rate = nex
        .get_f64("pitchRate")
        .ok_or_else(|| SfsError("NEXSTATE missing 'pitchRate'".to_string()))?;
    let throttle = nex
        .get_f64("throttle")
        .ok_or_else(|| SfsError("NEXSTATE missing 'throttle'".to_string()))?;
    let atm_ratio = nex
        .get_f64("atmRatio")
        .ok_or_else(|| SfsError("NEXSTATE missing 'atmRatio'".to_string()))?;
    // M4 landing state (documented extension — KSP carries `landed` /
    // `splashed` at the VESSEL level too; old saves default to false).
    let landed = n.get_bool("landed").unwrap_or(false);
    let splashed = n.get_bool("splashed").unwrap_or(false);
    let destroyed = n.get_bool("destroyed").unwrap_or(false);

    let orb = n
        .node("ORBIT")
        .ok_or_else(|| SfsError("VESSEL missing ORBIT".to_string()))?;
    let elements = Elements {
        a_m: orb
            .get_f64("SMA")
            .ok_or_else(|| SfsError("ORBIT missing SMA".to_string()))?,
        e: orb
            .get_f64("ECC")
            .ok_or_else(|| SfsError("ORBIT missing ECC".to_string()))?,
        inc_rad: orb
            .get_f64("INC")
            .ok_or_else(|| SfsError("ORBIT missing INC".to_string()))?,
        lan_rad: orb
            .get_f64("LAN")
            .ok_or_else(|| SfsError("ORBIT missing LAN".to_string()))?,
        argp_rad: orb
            .get_f64("LPE")
            .ok_or_else(|| SfsError("ORBIT missing LPE".to_string()))?,
        m0_rad: orb
            .get_f64("MNA")
            .ok_or_else(|| SfsError("ORBIT missing MNA".to_string()))?,
        epoch_s: orb
            .get_f64("EPH")
            .ok_or_else(|| SfsError("ORBIT missing EPH".to_string()))?,
    };

    let mut parts = Vec::new();
    for p in n.nodes_named("PART") {
        parts.push(part_from_node(p)?);
    }

    let vessel = Vessel {
        pid: n
            .get("pid")
            .ok_or_else(|| SfsError("VESSEL missing 'pid'".to_string()))?
            .to_string(),
        name: n
            .get("name")
            .ok_or_else(|| SfsError("VESSEL missing 'name'".to_string()))?
            .to_string(),
        parts,
        next_stage,
        throttle,
        atm_ratio,
        landed,
        splashed,
        destroyed,
    };

    Ok(RailsFlight {
        vessel,
        state: VesselState {
            pos,
            vel,
            pitch,
            pitch_rate,
        },
        mode,
        dominant,
        elements,
        t,
    })
}

fn part_from_node(n: &ConfigNode) -> Result<Part, SfsError> {
    let name = n
        .get("name")
        .ok_or_else(|| SfsError("PART missing 'name'".to_string()))?
        .to_string();
    let mass = n
        .get_f64("mass")
        .ok_or_else(|| SfsError("PART missing 'mass'".to_string()))?;

    let np = n
        .node("NEXPART")
        .ok_or_else(|| SfsError("PART missing NEXPART".to_string()))?;
    let fuel_capacity = np
        .get_f64("fuelCapacity")
        .ok_or_else(|| SfsError("NEXPART missing fuelCapacity".to_string()))?;
    let length = np
        .get_f64("lengthM")
        .ok_or_else(|| SfsError("NEXPART missing lengthM".to_string()))?;
    let radius = np
        .get_f64("radiusM")
        .ok_or_else(|| SfsError("NEXPART missing radiusM".to_string()))?;
    let drag_cd = np
        .get_f64("dragCd")
        .ok_or_else(|| SfsError("NEXPART missing dragCd".to_string()))?;
    let drag_area = np
        .get_f64("dragAreaM2")
        .ok_or_else(|| SfsError("NEXPART missing dragAreaM2".to_string()))?;
    // Phase 1 #4: wing lift area — absent in pre-#4 saves (the wing
    // then carries no lift on resume; re-launch to rebuild the part).
    let lift_area = np.get_f64("liftAreaM2").unwrap_or(0.0);
    let ignited = np.get_bool("ignited").unwrap_or(false);
    let engine = match np.node("ENGINE") {
        Some(e) => Some(EngineDef {
            thrust_n: e
                .get_f64("thrustN")
                .ok_or_else(|| SfsError("ENGINE missing thrustN".to_string()))?,
            isp_s: e
                .get_f64("ispSl")
                .ok_or_else(|| SfsError("ENGINE missing ispSl".to_string()))?,
            vac_isp_s: e
                .get_f64("ispVac")
                .ok_or_else(|| SfsError("ENGINE missing ispVac".to_string()))?,
            air_breathing: e.get_bool("airBreathing").unwrap_or(false),
        }),
        None => None,
    };

    // Staging: istg = burn stage (-1 never), dstg = drop stage (0 never).
    let istg = n.get_i64("istg").unwrap_or(-1);
    let dstg = n.get_i64("dstg").unwrap_or(0);

    // Fuel from the LiquidFuel RESOURCE block; absent = empty tank.
    let fuel = n
        .nodes_named("RESOURCE")
        .iter()
        .find_map(|r| {
            (r.get("name") == Some("LiquidFuel")).then(|| r.get_f64("amount").unwrap_or(0.0))
        })
        .unwrap_or(0.0);

    // M4 thermal state: fresh on load (temperature/damage are not part of
    // the KSP save format; the shield ablator is rebuilt from the thermal
    // table exactly like `vessel::part()` does).
    let leaked_name: &'static str = Box::leak(name.into_boxed_str());
    let is_shield = crate::thermal::by_name(leaked_name).map_or(false, |t| t.is_heat_shield);
    let chute_state = None; // chutes arm at runtime (parachutes::step_parachutes)
    let leg_state = np.get_i64("legState").and_then(|s| match s {
        0 => Some(crate::landing::LegState::Retracted),
        1 => Some(crate::landing::LegState::Deploying),
        2 => Some(crate::landing::LegState::Deployed),
        3 => Some(crate::landing::LegState::Retracting),
        _ => None,
    });

    Ok(Part {
        def: PartDef {
            // PartDef.name is &'static str until the M3 catalog replaces
            // inline defs; one leak per loaded part is negligible.
            name: leaked_name,
            mass_dry_kg: mass,
            fuel_kg: fuel_capacity,
            length_m: length,
            radius_m: radius,
            engine,
            drag_cd,
            drag_area_m2: drag_area,
            lift_area_m2: lift_area,
        },
        fuel_kg: fuel,
        ignited,
        drop_stage: if dstg > 0 { Some(dstg as u32) } else { None },
        burn_stage: if istg > 0 { Some(istg as u32) } else { None },
        temperature_k: crate::heating::AMBIENT_K,
        damage: 0.0,
        shield_mass_kg: if is_shield { mass * 0.5 } else { 0.0 },
        chute_state,
        leg_state,
    })
}

/// Idle control input (coast).
pub fn idle_input() -> ControlInput {
    ControlInput::default()
}

// ── M5 chunk 11 — career persistence (CAREER + SCENARIO nodes) ──────────
//
// Stock layout (cross-checked against three independent persistent.sfs
// samples + KSPDocsSite): the `CAREER` node carries the starting values
// and the gain/loss multipliers; the live funds/reputation/science/tech
// state lives in SCENARIO modules:
//   SCENARIO { name = Funding … funds = <f64> }
//   SCENARIO { name = Reputation … rep = <f64> }
//   SCENARIO { name = ResearchAndDevelopment … sci = <f64>
//              Tech { id = <id> state = Available cost = <int> } … }
// RDTech.State is only {Unavailable, Available} — stock persists UNLOCKED
// nodes only (locked ones derive from TechTree.cfg + parent state),
// written as `state = Available`.

/// Everything a save must carry to restore a career.
pub struct CareerPersistence {
    pub career: CareerState,
    pub unlocked: Vec<&'static str>,
    pub science: f64,
}

/// Serialize career state as stock root nodes: `[CAREER, SCENARIO×3]`.
///
/// `ScienceGainMultiplier` and `RepLossDeclined` are written as stock's
/// constant 1 — NexKSP does not model them yet (documented gap).
pub fn career_to_nodes(
    career: &CareerState,
    tech: &TechState,
    science_points: f64,
) -> Vec<ConfigNode> {
    let mut c = ConfigNode::new("CAREER");
    // Stock value; the sample saves show the ModuleManager-rewritten path.
    c.set("TechTreeUrl", "GameData\\Squad\\Resources\\TechTree.cfg");
    c.set_f64("StartingFunds", crate::career::STARTING_FUNDS);
    c.set_f64("StartingScience", 0.0);
    c.set_f64("StartingReputation", crate::career::STARTING_REPUTATION);
    c.set_f64("FundsGainMultiplier", career.funds_gain_mult);
    c.set_f64("RepGainMultiplier", career.rep_gain_mult);
    c.set_f64("ScienceGainMultiplier", 1.0);
    c.set_f64("FundsLossMultiplier", career.funds_loss_mult);
    c.set_f64("RepLossMultiplier", career.rep_loss_mult);
    c.set_f64("RepLossDeclined", 1.0);

    let mut funding = ConfigNode::new("SCENARIO");
    funding.set("name", "Funding");
    funding.set("scene", "7, 8, 5, 6");
    funding.set_f64("funds", career.funds);

    let mut rep = ConfigNode::new("SCENARIO");
    rep.set("name", "Reputation");
    rep.set("scene", "7, 8, 5, 6");
    rep.set_f64("rep", career.reputation);

    let mut rnd = ConfigNode::new("SCENARIO");
    rnd.set("name", "ResearchAndDevelopment");
    rnd.set("scene", "7, 8, 5, 6");
    rnd.set_f64("sci", science_points);
    for id in tech.unlocked() {
        let mut t = ConfigNode::new("Tech");
        t.set("id", id);
        t.set("state", "Available"); // RDTech.State is {Unavailable, Available}
        if let Some(node) = crate::tech_tree::by_id(id) {
            t.set_i64("cost", node.cost as i64); // stock costs are ints
        }
        rnd.add(t);
    }

    vec![c, funding, rep, rnd]
}

/// Restore a career from stock root nodes. Unknown `Tech` ids are
/// skipped (closed tree: every stock id resolves against
/// [`crate::tech_tree::NODES`]); missing scenarios fall back to the
/// [`CareerState::new`] defaults.
pub fn career_from_nodes(roots: &[ConfigNode]) -> Result<CareerPersistence, SfsError> {
    let find = |name: &str| roots.iter().find(|n| n.name == name);
    let scenario = |name: &str| {
        roots
            .iter()
            .find(|n| n.name == "SCENARIO" && n.get("name") == Some(name))
    };
    let c = find("CAREER").ok_or_else(|| SfsError("missing CAREER node".into()))?;
    let mut career = CareerState {
        funds_gain_mult: c.get_f64("FundsGainMultiplier").unwrap_or(1.0),
        funds_loss_mult: c.get_f64("FundsLossMultiplier").unwrap_or(1.0),
        rep_gain_mult: c.get_f64("RepGainMultiplier").unwrap_or(1.0),
        rep_loss_mult: c.get_f64("RepLossMultiplier").unwrap_or(1.0),
        ..CareerState::new()
    };
    if let Some(f) = scenario("Funding") {
        if let Some(v) = f.get_f64("funds") {
            career.funds = v;
        }
    }
    if let Some(r) = scenario("Reputation") {
        if let Some(v) = r.get_f64("rep") {
            career.reputation = v;
        }
    }
    let mut science = 0.0;
    let mut unlocked_ids: Vec<&'static str> = Vec::new();
    if let Some(rnd) = scenario("ResearchAndDevelopment") {
        if let Some(v) = rnd.get_f64("sci") {
            science = v;
        }
        for t in rnd.nodes_named("Tech") {
            if let Some(id) = t.get("id") {
                if let Some(node) = crate::tech_tree::by_id(id) {
                    unlocked_ids.push(node.id);
                }
            }
        }
    }
    Ok(CareerPersistence {
        career,
        unlocked: TechState::restore(&unlocked_ids).unlocked().to_vec(),
        science,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bodies::KERBIN;
    use crate::flight::DT;
    use crate::vessel::template_rocket_orbital;

    #[test]
    fn career_persistence_round_trip() {
        let mut career = CareerState::new();
        career.funds = 123_456.789;
        career.reputation = 42.5;
        career.funds_gain_mult = 1.25;
        career.rep_loss_mult = 0.8;
        let mut tech = TechState::new();
        let mut store = ScienceStore { points: 77.5 };
        for id in ["basicRocketry", "engineering101"] {
            let _ = tech.research(id, &mut store);
        }
        let nodes = career_to_nodes(&career, &tech, store.points);
        let restored = career_from_nodes(&nodes).expect("parse");
        assert_eq!(restored.career.funds, 123_456.789);
        assert_eq!(restored.career.reputation, 42.5);
        assert_eq!(restored.career.funds_gain_mult, 1.25);
        assert_eq!(restored.career.rep_loss_mult, 0.8);
        assert_eq!(restored.science, store.points);
        let ts = TechState::restore(&restored.unlocked);
        assert!(ts.is_unlocked("start"));
        assert!(ts.is_unlocked("basicRocketry"));
        assert!(ts.is_unlocked("engineering101"));
        assert!(!ts.is_unlocked("advRocketry")); // untouched nodes stay locked
    }

    #[test]
    fn career_from_nodes_missing_career_errors() {
        let empty: Vec<ConfigNode> = vec![];
        assert!(career_from_nodes(&empty).is_err());
    }

    fn fuel_of(v: &Vessel, name: &str) -> f64 {
        v.parts
            .iter()
            .filter(|p| p.def.name == name)
            .map(|p| p.fuel_kg)
            .sum()
    }

    fn assert_parts_eq(a: &[Part], b: &[Part]) {
        assert_eq!(a.len(), b.len(), "part count");
        for (x, y) in a.iter().zip(b) {
            assert_eq!(x.def.name, y.def.name);
            assert_eq!(x.def.mass_dry_kg, y.def.mass_dry_kg);
            assert_eq!(x.def.fuel_kg, y.def.fuel_kg);
            assert_eq!(x.def.length_m, y.def.length_m);
            assert_eq!(x.def.radius_m, y.def.radius_m);
            assert_eq!(x.def.drag_cd, y.def.drag_cd);
            assert_eq!(x.def.drag_area_m2, y.def.drag_area_m2);
            assert_eq!(x.def.engine.is_some(), y.def.engine.is_some());
            if let (Some(e1), Some(e2)) = (&x.def.engine, &y.def.engine) {
                assert_eq!(e1.thrust_n, e2.thrust_n);
                assert_eq!(e1.isp_s, e2.isp_s);
                assert_eq!(e1.vac_isp_s, e2.vac_isp_s);
            }
            assert_eq!(x.fuel_kg, y.fuel_kg);
            assert_eq!(x.ignited, y.ignited);
            assert_eq!(x.drop_stage, y.drop_stage);
            assert_eq!(x.burn_stage, y.burn_stage);
        }
    }

    #[test]
    fn flight_round_trip_on_pad_is_exact() {
        let f = RailsFlight::new(
            template_rocket_orbital("Nex-2"),
            VesselState::on_pad(),
            &KERBIN,
        );
        let text = flight_to_sfs(&f);
        let roots = sfs::parse(&text).unwrap();
        let g = flight_from_nodes(&roots).unwrap();

        assert_eq!(g.vessel.pid, f.vessel.pid);
        assert_eq!(g.vessel.name, f.vessel.name);
        assert_eq!(g.vessel.next_stage, f.vessel.next_stage);
        assert_eq!(g.vessel.throttle, f.vessel.throttle);
        assert_eq!(g.vessel.atm_ratio, f.vessel.atm_ratio);
        assert_eq!(g.state.pos, f.state.pos);
        assert_eq!(g.state.vel, f.state.vel);
        assert_eq!(g.state.pitch, f.state.pitch);
        assert_eq!(g.state.pitch_rate, f.state.pitch_rate);
        assert_eq!(g.mode, f.mode);
        // Body identity by name — `Body` consts inline at each use site,
        // so reference equality does not hold across modules.
        assert_eq!(g.dominant.name, f.dominant.name);
        assert_eq!(g.elements, f.elements);
        assert_eq!(g.t, f.t);
        assert_parts_eq(&g.vessel.parts, &f.vessel.parts);

        // The save text is idempotent: re-serializing the restored flight
        // produces the same bytes.
        assert_eq!(flight_to_sfs(&g), text);
    }

    #[test]
    fn rails_mode_round_trip_and_resume() {
        let el = orbit::circular_equatorial(KERBIN.radius_m + 80_000.0, 1_000.0, 0.0);
        let f = RailsFlight::on_rails(template_rocket_orbital("Nex-RAILS"), el, &KERBIN, 1_000.0);
        let text = flight_to_sfs(&f);
        let roots = sfs::parse(&text).unwrap();
        let g = flight_from_nodes(&roots).unwrap();

        assert_eq!(g.mode, FlightMode::Rails);
        assert_eq!(g.elements, f.elements);
        assert_eq!(g.state.pos, f.state.pos);
        assert_eq!(g.state.vel, f.state.vel);
        assert_eq!(g.t, f.t);
        // Body identity by name — `Body` consts inline at each use site,
        // so reference equality does not hold across modules.
        assert_eq!(g.dominant.name, f.dominant.name);
        assert_parts_eq(&g.vessel.parts, &f.vessel.parts);

        // Continue propagating both: identical states tick after tick.
        let mut f2 = f.clone();
        let mut g2 = g.clone();
        for _ in 0..500 {
            f2.tick(&idle_input());
            g2.tick(&idle_input());
        }
        assert_eq!(g2.state.pos, f2.state.pos);
        assert_eq!(g2.state.vel, f2.state.vel);
        assert_eq!(g2.elements, f2.elements);
        assert_eq!(g2.mode, f2.mode);
    }

    /// One tick of the ascent autopilot (same profile as the full-mission
    /// test in rails.rs): gravity turn + fuel-threshold staging + the
    /// round-orbit cutoff gate + circularization.
    fn ascent_tick(f: &mut RailsFlight, phase: &mut u8, t: &mut f64) {
        const TARGET_APO_ALT: f64 = 80_000.0;
        let s = &f.state;
        let alt = s.altitude_m(&KERBIN);
        let el = orbit::elements_from_state(s.pos, s.vel, KERBIN.mu);
        let apo_alt = orbit::apoapsis_alt_m(&el, &KERBIN);
        let radial_vel = s.vel[0] * s.pos[0] + s.vel[1] * s.pos[1] + s.vel[2] * s.pos[2];
        let vel = s.vel;
        let v = norm3(vel);

        if fuel_of(&f.vessel, "Kerbodyne S3-14400 Fuel Tank") <= 50.0 && f.vessel.next_stage == 2 {
            f.vessel.fire_stage();
        }
        if fuel_of(&f.vessel, "Kerbodyne S3-14400 Fuel Tank (2)") <= 50.0
            && f.vessel.next_stage == 3
        {
            f.vessel.fire_stage();
        }
        if fuel_of(&f.vessel, "Kerbodyne S3-7200 Fuel Tank") <= 50.0 && f.vessel.next_stage == 4 {
            f.vessel.fire_stage();
        }

        let prograde_pitch = vel[1].atan2(vel[0]);
        let (pitch_target, throttle) = match *phase {
            0 => {
                let pitch = if alt < 1_000.0 || v < 60.0 {
                    0.0
                } else {
                    (1.45 * ((v - 60.0) / 1_040.0)).clamp(0.0, 1.45)
                };
                let rp = (s.pos[0] * s.pos[0] + s.pos[1] * s.pos[1]).sqrt();
                let v_rad = (vel[0] * s.pos[0] + vel[1] * s.pos[1]) / rp;
                let v_tan = (-vel[0] * s.pos[1] + vel[1] * s.pos[0]) / rp;
                let round = v_tan > 0.0 && v_rad * v_rad < 0.2 * v_tan * v_tan;
                if f.vessel.next_stage >= 5 && apo_alt >= TARGET_APO_ALT && round {
                    *phase = 1;
                }
                (pitch, 1.0)
            }
            1 => {
                if radial_vel <= 0.0 && alt > 50_000.0 {
                    *phase = 2;
                }
                (prograde_pitch, 0.0)
            }
            2 => {
                let r = norm3(s.pos);
                let v_circ = (KERBIN.mu / r).sqrt();
                if v >= v_circ {
                    *phase = 3;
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
        *t += DT;
    }

    #[test]
    fn save_load_resume_is_bit_identical() {
        // Fly the ascent autopilot, save mid-flight, reload, and fly both
        // continuations: the saved-and-restored flight must produce
        // bit-identical state from that point on. The guidance `phase`
        // lives outside the KSP-format save (KSP has no scripted
        // autopilot); the test carries it, as a game would carry its own
        // guidance state.
        let mut f = RailsFlight::new(
            template_rocket_orbital("Nex-SAVE"),
            VesselState::on_pad(),
            &KERBIN,
        );
        f.vessel.fire_stage(); // stage 1 ignition at liftoff
        let mut phase: u8 = 0;
        let mut t = 0.0;

        // 50 s of ascent — mid stage-1/2 flight (stage 2 fires ~27 s).
        for _ in 0..2_500 {
            ascent_tick(&mut f, &mut phase, &mut t);
        }
        assert_eq!(f.mode, FlightMode::Physics, "sanity: mid-ascent");
        assert_eq!(f.vessel.next_stage, 3, "sanity: staged once by save time");

        // Save -> text -> parse -> restore.
        let text = flight_to_sfs(&f);
        let roots = sfs::parse(&text).unwrap();
        let mut g = flight_from_nodes(&roots).unwrap();
        let mut phase2 = phase;

        // Fly both continuations for another 50 s (stage 3 fires ~76-82 s).
        for _ in 0..2_500 {
            ascent_tick(&mut f, &mut phase, &mut t);
        }
        for _ in 0..2_500 {
            ascent_tick(&mut g, &mut phase2, &mut t);
        }

        assert_eq!(g.vessel.pid, f.vessel.pid);
        assert_eq!(g.vessel.name, f.vessel.name);
        assert_eq!(g.vessel.next_stage, f.vessel.next_stage);
        assert_eq!(g.vessel.throttle, f.vessel.throttle);
        assert_eq!(g.vessel.atm_ratio, f.vessel.atm_ratio);
        assert_parts_eq(&g.vessel.parts, &f.vessel.parts);
        assert_eq!(g.state.pos, f.state.pos);
        assert_eq!(g.state.vel, f.state.vel);
        assert_eq!(g.state.pitch, f.state.pitch);
        assert_eq!(g.state.pitch_rate, f.state.pitch_rate);
        assert_eq!(g.t, f.t);
        assert_eq!(g.mode, f.mode);
        // Body identity by name — `Body` consts inline at each use site,
        // so reference equality does not hold across modules.
        assert_eq!(g.dominant.name, f.dominant.name);
        assert_eq!(g.elements, f.elements);
    }

    /// M4 landing: the landed/splashed/destroyed flags and per-part leg
    /// deployment state round-trip through the save (documented
    /// extensions — KSP carries `landed`/`splashed` on the vessel too;
    /// `legState` is a NEXPART extension like the other sim fields).
    #[test]
    fn landing_state_round_trips() {
        let mut parts: Vec<Part> = Vec::new();
        parts.push(crate::vessel::part(
            PartDef {
                name: "Mk1 Command Pod",
                mass_dry_kg: 4000.0,
                fuel_kg: 0.0,
                length_m: 1.0,
                radius_m: 0.6,
                engine: None,
                drag_cd: 0.8,
                drag_area_m2: 1.13,
                lift_area_m2: 0.0,
            },
            None,
            None,
        ));
        parts.push(crate::vessel::part(
            PartDef {
                name: "landingLeg1",
                mass_dry_kg: 50.0,
                fuel_kg: 0.0,
                length_m: 0.5,
                radius_m: 0.2,
                engine: None,
                drag_cd: 0.8,
                drag_area_m2: 0.3,
                lift_area_m2: 0.0,
            },
            None,
            None,
        ));
        let mut v = Vessel::new("Nex-LAND", parts);
        v.landed = true;
        v.parts[1].leg_state = Some(crate::landing::LegState::Deployed);
        let f = RailsFlight::new(v, VesselState::on_pad(), &KERBIN);
        let text = flight_to_sfs(&f);
        let roots = sfs::parse(&text).unwrap();
        let g = flight_from_nodes(&roots).unwrap();
        assert!(g.vessel.landed);
        assert!(!g.vessel.splashed);
        assert!(!g.vessel.destroyed);
        assert_eq!(
            g.vessel.parts[1].leg_state,
            Some(crate::landing::LegState::Deployed)
        );
        assert_eq!(g.vessel.parts[0].leg_state, None); // non-wheel part untouched
    }
}
