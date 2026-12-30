//! M5 chunk 12: persist the career through the SFS pipeline.
//!
//! Stock KSP1 writes `persistent.sfs` on quit (and on scene changes)
//! and restores the career from it at startup. This module carries the
//! career triple — funds/reputation/multipliers (`CAREER` + `SCENARIO`
//! nodes), unlocked tech (`Tech` entries under the R&D scenario) and
//! banked science (`sci`) — via [`nksp_sim::save::career_to_nodes`] /
//! [`nksp_sim::save::career_from_nodes`], plus the stock `GAME` root.
//!
//! Scope note: the app's flight vessel is a launch placeholder, so
//! vessel/facility saving (`VESSEL`, `FIELDSCENE`…) is a later
//! milestone; only the career triple persists for now.

use std::path::{Path, PathBuf};

use nksp_sim::career::CareerState;
use nksp_sim::save::{self, CareerPersistence};
use nksp_sim::science::ScienceStore;
use nksp_sim::sfs;
use nksp_sim::tech::TechState;

/// Stock-shaped save file, written to the app's working directory
/// (stock writes `<game>/saves/default/persistent.sfs`; the app has no
/// save menu yet — the CWD keeps it discoverable and gitignorable).
pub fn save_path() -> PathBuf {
    PathBuf::from("persistent.sfs")
}

/// A loaded save: everything needed to restore a career.
pub struct LoadedCareer {
    pub career: CareerState,
    pub tech: TechState,
    pub science: ScienceStore,
}

/// Write the career triple as stock root nodes
/// (`[GAME, CAREER, SCENARIO×3]`). Atomic: write to a sibling `.tmp`
/// and rename, so a crash mid-write cannot truncate a good save.
pub fn save_career(
    career: &CareerState,
    tech: &TechState,
    science: &ScienceStore,
) -> std::io::Result<()> {
    save_career_to(&save_path(), career, tech, science)
}

/// [`save_career`] against an explicit path (tests).
pub fn save_career_to(
    path: &Path,
    career: &CareerState,
    tech: &TechState,
    science: &ScienceStore,
) -> std::io::Result<()> {
    let mut roots = vec![save::game_node()];
    roots.extend(save::career_to_nodes(career, tech, science.points));
    let text = sfs::to_sfs(&roots);
    let tmp = path.with_extension("sfs.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Load the career triple from the save file. `Ok(None)` when no save
/// exists (fresh career); `Err` only on a corrupt file or a save
/// missing the `CAREER` node.
pub fn load_career() -> Result<Option<LoadedCareer>, String> {
    load_career_from(&save_path())
}

/// [`load_career`] against an explicit path (tests).
pub fn load_career_from(path: &Path) -> Result<Option<LoadedCareer>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("reading save: {e}")),
    };
    let roots = sfs::parse(&text).map_err(|e| format!("parsing save: {e}"))?;
    let cp: CareerPersistence =
        save::career_from_nodes(&roots).map_err(|e| format!("career nodes: {e}"))?;
    Ok(Some(LoadedCareer {
        career: cp.career,
        tech: TechState::restore(&cp.unlocked),
        science: ScienceStore { points: cp.science },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("nksp-persist-{name}-{}.sfs", std::process::id()))
    }

    fn sample() -> (CareerState, TechState, ScienceStore) {
        let mut career = CareerState::new();
        career.funds = 12_345.6;
        career.reputation = 3.5;
        career.funds_gain_mult = 1.25;
        let tech = TechState::restore(&["start", "basicRocketry"]);
        let science = ScienceStore { points: 42.0 };
        (career, tech, science)
    }

    #[test]
    fn round_trip_restores_career_tech_and_science() {
        let (career, tech, science) = sample();
        let path = temp_path("roundtrip");
        save_career_to(&path, &career, &tech, &science).unwrap();
        let loaded = load_career_from(&path).unwrap().expect("save exists");
        assert!((loaded.career.funds - career.funds).abs() < 1e-9);
        assert!((loaded.career.reputation - career.reputation).abs() < 1e-9);
        assert!(
            (loaded.career.funds_gain_mult - career.funds_gain_mult).abs() < 1e-9,
            "multiplier round-trip"
        );
        let a: Vec<&str> = tech.unlocked().iter().copied().collect();
        let b: Vec<&str> = loaded.tech.unlocked().iter().copied().collect();
        assert_eq!(a, b, "unlocked tech round-trip");
        assert!((loaded.science.points - science.points).abs() < 1e-9);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn missing_save_is_none_not_error() {
        let path = temp_path("missing");
        std::fs::remove_file(&path).ok();
        assert!(load_career_from(&path).unwrap().is_none());
    }

    #[test]
    fn save_without_career_node_is_an_error() {
        let path = temp_path("nocareer");
        std::fs::write(&path, "NO_CAREER_HERE = 1\n").unwrap();
        assert!(load_career_from(&path).is_err());
        std::fs::remove_file(&path).ok();
    }
}
