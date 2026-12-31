//! Phase 1 #1 (commit A): persist the flight vessel + the active scene.
//!
//! Stock KSP writes `persistent.sfs` on quit and restores the career — and
//! the vessels — from it at startup, resuming into the scene the player left.
//! This module extends the M5 chunk-12 career pipeline with two pieces:
//!
//! 1. **Vessel persistence** — the launched flight vessel is serialized as a
//!    stock `VESSEL` node (the same format [`nksp_sim::save`] already writes
//!    and round-trip tests) and stored in `persistent.sfs` alongside the
//!    career nodes. On startup, if the saved scene was `Flight`, the vessel +
//!    its state vector are restored and the game resumes straight into the
//!    flight scene instead of the VAB.
//!
//! 2. **Scene marker** — a `NEXSCENE` node records which screen the player
//!    was on when the game was saved, so the correct scene is restored. Only
//!    `Vab` and `Flight` are distinguished for now (R&D / contracts /
//!    tracking all boot back into the VAB, from which they are one click
//!    away, exactly like the stock space center).
//!
//! The VAB *design library* (saving built craft as `.craft` files) is commit
//! B of this chunk and lands separately. Facility persistence is deferred:
//! the app has no facility upgrades yet, so there is nothing to save.
//!
//! All serialization goes through [`nksp_sim::sfs`] (the stock ConfigNode
//! format), so saves stay readable by stock-shaped tools.

use std::path::{Path, PathBuf};

use nksp_sim::bodies::KERBIN;
use nksp_sim::career::CareerState;
use nksp_sim::flight::VesselState;
use nksp_sim::rails::RailsFlight;
use nksp_sim::save::{self, CareerPersistence};
use nksp_sim::science::ScienceStore;
use nksp_sim::sfs;
use nksp_sim::tech::TechState;
use nksp_sim::vessel::Vessel;

/// Stock-shaped save file, written to the app's working directory
/// (stock writes `<game>/saves/default/persistent.sfs`; the app has no save
/// menu yet — the CWD keeps it discoverable and gitignorable).
pub fn save_path() -> PathBuf {
    PathBuf::from("persistent.sfs")
}

/// A loaded save: everything needed to restore the game.
pub struct LoadedGame {
    pub career: CareerState,
    pub tech: TechState,
    pub science: ScienceStore,
    /// The scene to resume into (`"Vab"` or `"Flight"`).
    pub scene: String,
    /// The flight vessel, when one was saved.
    pub vessel: Option<Vessel>,
    /// Its kinematic state vector (pos/vel/pitch), when a vessel was saved.
    pub vessel_state: Option<VesselState>,
}

/// Write the full game state as stock root nodes
/// (`[GAME, CAREER, SCENARIO×3, NEXSCENE, VESSEL?]`).
///
/// Atomic: write to a sibling `.sfs.tmp` and rename, so a crash mid-write
/// cannot truncate a good save.
pub fn save_game(
    path: &Path,
    career: &CareerState,
    tech: &TechState,
    science: &ScienceStore,
    scene: &str,
    vessel: Option<&RailsFlight>,
) -> std::io::Result<()> {
    let mut roots = vec![save::game_node()];
    roots.extend(save::career_to_nodes(career, tech, science.points));

    // Scene marker: which screen was the player on when they saved?
    let mut scene_node = sfs::ConfigNode::new("NEXSCENE");
    scene_node.set("scene", scene);
    roots.push(scene_node);

    // Vessel persistence: the launched vessel rides along as a stock VESSEL.
    if let Some(flight) = vessel {
        roots.push(save::vessel_to_node(flight));
    }

    let text = sfs::to_sfs(&roots);
    let tmp = path.with_extension("sfs.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// [`save_game`] against the default save path.
pub fn save_game_default(
    career: &CareerState,
    tech: &TechState,
    science: &ScienceStore,
    scene: &str,
    vessel: Option<&RailsFlight>,
) -> std::io::Result<()> {
    save_game(&save_path(), career, tech, science, scene, vessel)
}

/// Load the full game state from the save file.
///
/// `Ok(None)` when no save exists (fresh career); `Err` on a corrupt file or
/// a save missing the `CAREER` node. A corrupt *vessel* never bricks the
/// career: it is discarded with a warning instead.
pub fn load_game(path: &Path) -> Result<Option<LoadedGame>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("reading save: {e}")),
    };
    let roots = sfs::parse(&text).map_err(|e| format!("parsing save: {e}"))?;

    // Career triple (the critical payload).
    let cp: CareerPersistence =
        save::career_from_nodes(&roots).map_err(|e| format!("career nodes: {e}"))?;

    // Scene marker (older saves without one default to the VAB).
    let scene = roots
        .iter()
        .find(|n| n.name == "NEXSCENE")
        .and_then(|n| n.get("scene"))
        .unwrap_or("Vab")
        .to_string();

    // Vessel (optional). Only attempt a parse when a VESSEL node is present,
    // so a career-only save is not an error; a corrupt vessel is discarded.
    let has_vessel = roots.iter().any(|r| sfs::find_node(r, "VESSEL").is_some());
    let (vessel, vessel_state) = if has_vessel {
        match save::flight_from_nodes(&roots) {
            Ok(flight) => {
                let RailsFlight { vessel, state, .. } = flight;
                (Some(vessel), Some(state))
            }
            Err(e) => {
                eprintln!("warning: saved vessel is corrupt ({e}) — discarding it");
                (None, None)
            }
        }
    } else {
        (None, None)
    };

    Ok(Some(LoadedGame {
        career: cp.career,
        tech: TechState::restore(&cp.unlocked),
        science: ScienceStore { points: cp.science },
        scene,
        vessel,
        vessel_state,
    }))
}

/// [`load_game`] against the default save path.
pub fn load_game_default() -> Result<Option<LoadedGame>, String> {
    load_game(&save_path())
}

/// Wrap a vessel + state vector into the `RailsFlight` shape that
/// [`nksp_sim::save`] serializes. The app's `Sim` keeps them separate; this
/// is the bridge for the quit-time save. `met` restarts at 0 (the app does
/// not track mission elapsed time yet — a documented infidelity).
pub fn flight_from_parts(vessel: &Vessel, state: &VesselState) -> RailsFlight {
    RailsFlight::new(vessel.clone(), *state, &KERBIN)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "nksp-persist-phase1-{name}-{}.sfs",
            std::process::id()
        ))
    }

    fn sample_career() -> (CareerState, TechState, ScienceStore) {
        let mut career = CareerState::new();
        career.funds = 54_321.0;
        career.reputation = 7.0;
        let tech = TechState::restore(&["start", "basicRocketry"]);
        let science = ScienceStore { points: 15.0 };
        (career, tech, science)
    }

    #[test]
    fn round_trip_career_scene_and_vessel() {
        let (career, tech, science) = sample_career();
        let path = temp_path("roundtrip");

        // Build a vessel + state, wrap into RailsFlight.
        let vessel = nksp_sim::vab::build_vessel(
            "TestCraft",
            &[
                nksp_sim::vab::VabPartSpec {
                    name: "mk1pod_v2",
                    stage: -1,
                },
                nksp_sim::vab::VabPartSpec {
                    name: "liquidEngineMainsail_v2",
                    stage: 0,
                },
            ],
        )
        .unwrap();
        let state = VesselState::on_pad();
        let flight = flight_from_parts(&vessel, &state);

        save_game(&path, &career, &tech, &science, "Flight", Some(&flight)).unwrap();
        let loaded = load_game(&path).unwrap().expect("save exists");

        assert_eq!(loaded.scene, "Flight");
        assert!((loaded.career.funds - career.funds).abs() < 1e-9);
        assert!((loaded.career.reputation - career.reputation).abs() < 1e-9);
        assert!(loaded.vessel.is_some(), "vessel restored");
        assert!(loaded.vessel_state.is_some(), "vessel state restored");
        let restored_vessel = loaded.vessel.unwrap();
        let restored_state = loaded.vessel_state.unwrap();
        assert_eq!(restored_vessel.name, "TestCraft");
        assert_eq!(restored_vessel.parts.len(), 2);
        assert!((restored_state.pos[0] - state.pos[0]).abs() < 1e-6);
        assert!((restored_state.pitch - state.pitch).abs() < 1e-9);

        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn round_trip_career_only_no_vessel() {
        let (career, tech, science) = sample_career();
        let path = temp_path("no-vessel");

        save_game(&path, &career, &tech, &science, "Vab", None).unwrap();
        let loaded = load_game(&path).unwrap().expect("save exists");

        assert_eq!(loaded.scene, "Vab");
        assert!((loaded.career.funds - career.funds).abs() < 1e-9);
        assert!(loaded.vessel.is_none(), "no vessel saved");
        assert!(loaded.vessel_state.is_none());

        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn missing_save_is_none_not_error() {
        let path = temp_path("missing");
        std::fs::remove_file(&path).ok();
        assert!(load_game(&path).unwrap().is_none());
    }

    #[test]
    fn scene_defaults_to_vab_when_marker_absent() {
        let path = temp_path("no-scene-marker");
        let (career, tech, science) = sample_career();
        // Write a save without the NEXSCENE node (simulating an older save).
        let mut roots = vec![save::game_node()];
        roots.extend(save::career_to_nodes(&career, &tech, science.points));
        let text = sfs::to_sfs(&roots);
        std::fs::write(&path, text).unwrap();

        let loaded = load_game(&path).unwrap().expect("save exists");
        assert_eq!(loaded.scene, "Vab", "defaults to Vab for old saves");

        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn corrupt_vessel_does_not_brace_the_career() {
        let path = temp_path("corrupt-vessel");
        let (career, tech, science) = sample_career();
        // A career-only save, then hand-splice a VESSEL node that is missing
        // its required NEXSTATE — the career must survive, the vessel drop.
        let mut roots = vec![save::game_node()];
        roots.extend(save::career_to_nodes(&career, &tech, science.points));
        let mut bad = sfs::ConfigNode::new("VESSEL");
        bad.set("pid", "x");
        bad.set("name", "Broken");
        roots.push(bad);
        let text = sfs::to_sfs(&roots);
        std::fs::write(&path, text).unwrap();

        let loaded = load_game(&path).unwrap().expect("save exists");
        assert!(
            (loaded.career.funds - career.funds).abs() < 1e-9,
            "career kept"
        );
        assert!(loaded.vessel.is_none(), "corrupt vessel discarded");

        std::fs::remove_file(&path).ok();
    }
}
