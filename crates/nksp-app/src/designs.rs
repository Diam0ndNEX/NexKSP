//! VAB design-library file I/O (Phase 1 #1 commit B).
//!
//! Each built design persists as a stock-layout KSP `.craft` file under
//! `Ships/VAB/` (KSP's own craft directory, relative to the working
//! directory where `persistent.sfs` lives). Slots, not free names: the app
//! has no text-input widget yet, so the library is a fixed set of
//! [`DESIGN_SLOTS`] slots (KSP-style named libraries arrive with the SPH
//! hangar, Phase 1 #4). Serialization lives in [`nksp_sim::designs`].

use std::path::{Path, PathBuf};

use nksp_sim::vab::VabPartSpec;

/// Number of design-library slots (the VAB UI cycles through them).
pub const DESIGN_SLOTS: usize = 8;

/// KSP's craft directory, relative to the working directory.
pub fn designs_dir() -> PathBuf {
    PathBuf::from("Ships").join("VAB")
}

/// The `.craft` file for one slot (the file name carries slot+1, 1-based
/// like the UI shows).
pub fn design_path(slot: usize) -> PathBuf {
    designs_dir().join(format!("design-{}.craft", slot + 1))
}

/// Write one design to its slot file. Creates `Ships/VAB/` on demand;
/// atomic (sibling `.craft.tmp` + rename) like the career save.
pub fn save_design(path: &Path, name: &str, parts: &[VabPartSpec]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let text = nksp_sim::designs::design_to_sfs(name, parts);
    let tmp = path.with_extension("craft.tmp");
    std::fs::write(&tmp, &text).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(())
}

/// Read one design. `Ok(None)` when the slot file does not exist yet;
/// `Err` on a corrupt file (the UI surfaces it and keeps the build).
pub fn load_design(path: &Path) -> Result<Option<(String, Vec<VabPartSpec>)>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    nksp_sim::designs::design_from_sfs(&text).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nksp_sim::vab::{PASSIVE, VabPartSpec};

    fn temp_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "nexksp-designs-test-{}-{name}.craft",
            std::process::id()
        ))
    }

    fn sample() -> Vec<VabPartSpec> {
        vec![
            VabPartSpec {
                name: "mk1pod_v2",
                stage: 0,
            },
            VabPartSpec {
                name: "liquidEngineMainsail_v2",
                stage: 1,
            },
            VabPartSpec {
                name: "Size3MediumTank",
                stage: PASSIVE,
            },
        ]
    }

    #[test]
    fn save_load_round_trip() {
        let path = temp_path("roundtrip");
        let _ = std::fs::remove_file(&path);
        let parts = sample();
        save_design(&path, "Design 1", &parts).unwrap();
        let (name, loaded) = load_design(&path).unwrap().expect("file exists");
        assert_eq!(name, "Design 1");
        assert_eq!(loaded, parts);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn missing_slot_is_none() {
        let path = temp_path("missing");
        let _ = std::fs::remove_file(&path);
        assert!(load_design(&path).unwrap().is_none());
    }

    #[test]
    fn save_creates_missing_parent_dirs() {
        let dir =
            std::env::temp_dir().join(format!("nexksp-designs-nested-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("Ships").join("VAB").join("design-1.craft");
        let parts = vec![VabPartSpec {
            name: "mk1pod_v2",
            stage: 0,
        }];
        save_design(&path, "Nested", &parts).unwrap();
        let (name, loaded) = load_design(&path).unwrap().unwrap();
        assert_eq!(name, "Nested");
        assert_eq!(loaded, parts);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn slot_paths_are_distinct_and_named() {
        assert_ne!(design_path(0), design_path(1));
        assert_eq!(
            design_path(0).file_name().unwrap().to_str().unwrap(),
            "design-1.craft"
        );
        assert_eq!(
            design_path(DESIGN_SLOTS - 1)
                .file_name()
                .unwrap()
                .to_str()
                .unwrap(),
            "design-8.craft"
        );
    }
}
