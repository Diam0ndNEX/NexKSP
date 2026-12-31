//! KSP-shaped `.craft` design serialization (Phase 1 #1 commit B).
//!
//! The VAB design library persists each build as a KSP ConfigNode craft
//! file: loose `ship`/`version`/`description` header lines followed by one
//! `PART` block per part — the same layout stock KSP writes (verified
//! against `testdata/bug_e_buggy.craft`; parsed by [`crate::sfs`]).
//!
//! Documented deviation from stock: the NexKSP VAB is a linear root-first
//! stack, so PART blocks carry only `name` (the catalog id) and `istg`
//! (the KSP inverse-stage value) — no `pos`/`rot`/`modCost` etc. Those
//! arrive with the 3D editor and .mu meshes (Phase 2). Loading resolves
//! part names through the catalog, so a design referencing an unknown
//! part is an error rather than a silent drop.

use crate::catalog;
use crate::sfs;
use crate::vab::VabPartSpec;

/// Serialize one design as a stock-layout `.craft` file (CRLF, KSP style).
pub fn design_to_sfs(name: &str, parts: &[VabPartSpec]) -> String {
    let mut out = String::new();
    out.push_str(&format!("ship = {name}\r\n"));
    out.push_str(&format!("version = {}\r\n", env!("CARGO_PKG_VERSION")));
    out.push_str("description = NexKSP VAB design\r\n");
    for p in parts {
        out.push_str("PART\r\n{\r\n");
        out.push_str(&format!("\tname = {}\r\n", p.name));
        out.push_str(&format!("\tistg = {}\r\n", p.stage));
        out.push_str("}\r\n");
    }
    out
}

/// Parse a `.craft` file back into a design.
///
/// `Err` on unparseable files, PART blocks without a `name`, or part names
/// the catalog does not know. A missing `ship` key defaults to "Unnamed".
pub fn design_from_sfs(text: &str) -> Result<(String, Vec<VabPartSpec>), String> {
    let roots = sfs::parse(text).map_err(|e| e.to_string())?;
    let mut name = String::from("Unnamed");
    let mut parts: Vec<VabPartSpec> = Vec::new();
    for root in &roots {
        if let Some(s) = root.get("ship") {
            name = s.to_string();
        }
        for pn in root.nodes_named("PART") {
            let raw = pn
                .get("name")
                .ok_or_else(|| "PART block without a name".to_string())?;
            let cp = catalog::by_name(raw).ok_or_else(|| format!("unknown part \"{raw}\""))?;
            let stage = pn.get_i64("istg").unwrap_or(0) as i32;
            parts.push(VabPartSpec {
                name: cp.name,
                stage,
            });
        }
    }
    Ok((name, parts))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vab::PASSIVE;

    fn sample() -> Vec<VabPartSpec> {
        vec![
            VabPartSpec {
                name: "mk1pod_v2",
                stage: 0,
            },
            VabPartSpec {
                name: "liquidEngineMainsail_v2",
                stage: 2,
            },
            VabPartSpec {
                name: "Size3MediumTank",
                stage: PASSIVE,
            },
        ]
    }

    #[test]
    fn round_trip_preserves_name_and_parts() {
        let parts = sample();
        let text = design_to_sfs("Design 3", &parts);
        let (name, loaded) = design_from_sfs(&text).unwrap();
        assert_eq!(name, "Design 3");
        assert_eq!(loaded, parts);
    }

    #[test]
    fn empty_design_round_trips() {
        let text = design_to_sfs("Empty", &[]);
        let (name, parts) = design_from_sfs(&text).unwrap();
        assert_eq!(name, "Empty");
        assert!(parts.is_empty());
    }

    #[test]
    fn parses_stock_style_craft_with_extra_keys() {
        // Stock craft files carry extra header keys and PART extras; the
        // reader takes only `ship` / PART `name` / `istg`.
        let text = "ship = Ariane 5\r\nversion = 1.12.3\r\ndescription = t\r\n\
type = A\r\nPART\r\n{\r\n\tname = mk1pod_v2\r\n\tistg = 0\r\n\textra = x\r\n}\r\n\
PART\r\n{\r\n\tname = tailfin\r\n\tistg = -1\r\n}\r\n";
        let (name, parts) = design_from_sfs(text).unwrap();
        assert_eq!(name, "Ariane 5");
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].name, "mk1pod_v2");
        assert_eq!(parts[0].stage, 0);
        assert_eq!(parts[1].name, "tailfin");
        assert_eq!(parts[1].stage, PASSIVE);
    }

    #[test]
    fn lf_line_endings_parse_too() {
        let text = "ship = LF\nPART\n{\n\tname = mk1pod_v2\n\tistg = 0\n}\n";
        let (_, parts) = design_from_sfs(text).unwrap();
        assert_eq!(parts.len(), 1);
    }

    #[test]
    fn unknown_part_is_an_error() {
        let text = "ship = Bad\r\nPART\r\n{\r\n\tname = notARealPart\r\n}\r\n";
        assert!(design_from_sfs(text).is_err());
    }

    #[test]
    fn part_without_name_is_an_error() {
        let text = "ship = Bad\r\nPART\r\n{\r\n\tistg = 0\r\n}\r\n";
        assert!(design_from_sfs(text).is_err());
    }

    #[test]
    fn output_uses_the_stock_craft_layout() {
        let text = design_to_sfs(
            "X",
            &[VabPartSpec {
                name: "mk1pod_v2",
                stage: 0,
            }],
        );
        assert!(text.starts_with("ship = X\r\n"));
        assert!(text.contains("PART\r\n{\r\n\tname = mk1pod_v2\r\n\tistg = 0\r\n}\r\n"));
    }
}
