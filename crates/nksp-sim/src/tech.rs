//! M5 chunk 1: tech tree domain logic.
//!
//! Stock KSP 1.x rules (verified 2026-12-29 against the stock behaviour —
//! Fog-Of-Tech mod docs + KSPDocsSite RDNode class):
//!
//! - The tree is rooted at `start` (cost 0), unlocked from the beginning.
//! - A node is **researchable** when its parents satisfy its
//!   `anyToUnlock` flag: `true` (stock default for most nodes) needs ANY
//!   parent unlocked; `false` needs ALL parents. Example from stock:
//!   Stability needs Basic Rocketry OR Engineering 101.
//! - Researching spends science points equal to the node's `cost` from
//!   the science bank (the R&D facility's currency in career mode).
//!
//! Part gating (per-part `TechRequired`) is a separate M5 follow-up —
//! fully data-backed: 353/359 part cfgs carry the field (only the 5
//! Prebuilt EVA/flag parts and VariantThemes.cfg lack it).

use crate::science::ScienceStore;
use crate::tech_tree::{NODES, by_id};
use bevy_ecs::prelude::*;

/// One career's research state: which nodes are unlocked.
#[derive(Clone, Debug, Default, PartialEq, Resource)]
pub struct TechState {
    unlocked: Vec<&'static str>,
}

/// Why a research attempt failed.
#[derive(Clone, Debug, PartialEq)]
pub enum TechError {
    /// No node with that id exists in the tree.
    UnknownNode(String),
    /// The node is already researched.
    AlreadyUnlocked(String),
    /// Parent prerequisites not met (any/all rule per the node).
    NotResearchable(String),
    /// The science bank cannot cover the node's cost.
    InsufficientScience { need: f64, have: f64 },
}

impl TechState {
    /// Fresh career: only `start` is unlocked (stock behaviour).
    pub fn new() -> Self {
        Self {
            unlocked: vec!["start"],
        }
    }

    pub fn is_unlocked(&self, id: &str) -> bool {
        self.unlocked.iter().any(|u| *u == id)
    }

    /// Restore from parsed save data (M5 chunk 11): unknown ids are
    /// skipped (closed tree) and duplicates collapse. Stock derives
    /// locked nodes from TechTree.cfg + parent state — they are never
    /// persisted (RDTech.State is {Unavailable, Available} only).
    pub fn restore(ids: &[&'static str]) -> Self {
        let mut unlocked: Vec<&'static str> = Vec::new();
        for id in ids {
            if crate::tech_tree::by_id(id).is_some() && !unlocked.contains(id) {
                unlocked.push(id);
            }
        }
        Self { unlocked }
    }

    /// Unlocked node ids (save/persistence order).
    pub fn unlocked(&self) -> &[&'static str] {
        &self.unlocked
    }

    /// Stock availability rule: parentless nodes (start) are researchable
    /// from the beginning; otherwise the node's `any_to_unlock` flag
    /// decides any-vs-all over its parents.
    pub fn researchable(&self, id: &str) -> bool {
        let Some(node) = by_id(id) else {
            return false;
        };
        if node.parents.is_empty() {
            return true;
        }
        if node.any_to_unlock {
            node.parents.iter().any(|p| self.is_unlocked(p))
        } else {
            node.parents.iter().all(|p| self.is_unlocked(p))
        }
    }

    /// Researchable-but-unlocked nodes (the R&D screen's clickable set).
    pub fn researchable_ids(&self) -> Vec<&'static str> {
        NODES
            .iter()
            .filter(|n| !self.is_unlocked(n.id) && self.researchable(n.id))
            .map(|n| n.id)
            .collect()
    }

    /// Check + spend + unlock. Returns the science spent.
    pub fn research(&mut self, id: &str, store: &mut ScienceStore) -> Result<f64, TechError> {
        let node = by_id(id).ok_or_else(|| TechError::UnknownNode(id.to_string()))?;
        if self.is_unlocked(id) {
            return Err(TechError::AlreadyUnlocked(id.to_string()));
        }
        if !self.researchable(id) {
            return Err(TechError::NotResearchable(id.to_string()));
        }
        let have = store.points;
        if have < node.cost {
            return Err(TechError::InsufficientScience {
                need: node.cost,
                have,
            });
        }
        store.spend(node.cost);
        self.unlocked.push(node.id);
        Ok(node.cost)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::science::ScienceStore;
    use crate::tech_tree::by_id;

    #[test]
    fn fresh_state_has_only_start_unlocked() {
        let st = TechState::new();
        assert!(st.is_unlocked("start"));
        assert!(st.researchable("start"));
        // basicRocketry's only parent is start -> researchable.
        assert!(st.researchable("basicRocketry"));
        // stability's parents (engineering101, basicRocketry) are locked.
        assert!(!st.researchable("stability"));
        assert_eq!(st.unlocked(), &["start"]);
    }

    #[test]
    fn research_spends_science_and_unlocks() {
        let mut st = TechState::new();
        let mut store = ScienceStore::new();
        store.points = 100.0;
        let cost = by_id("basicRocketry").unwrap().cost;
        let spent = st.research("basicRocketry", &mut store).unwrap();
        assert_eq!(spent, cost);
        assert_eq!(store.points, 100.0 - cost);
        assert!(st.is_unlocked("basicRocketry"));
        // Re-research fails.
        assert_eq!(
            st.research("basicRocketry", &mut store),
            Err(TechError::AlreadyUnlocked("basicRocketry".into()))
        );
    }

    #[test]
    fn failure_modes_are_typed() {
        let mut st = TechState::new();
        let mut store = ScienceStore::new();
        store.points = 0.0;
        assert_eq!(
            st.research("basicRocketry", &mut store),
            Err(TechError::InsufficientScience {
                need: by_id("basicRocketry").unwrap().cost,
                have: 0.0
            })
        );
        assert_eq!(
            st.research("nonexistent", &mut store),
            Err(TechError::UnknownNode("nonexistent".into()))
        );
        // stability: parents locked -> NotResearchable (even if funded).
        store.points = 1000.0;
        assert_eq!(
            st.research("stability", &mut store),
            Err(TechError::NotResearchable("stability".into()))
        );
        assert_eq!(store.points, 1000.0, "failed research spends nothing");
    }

    #[test]
    fn any_to_unlock_rule_matches_stock() {
        // Stock example (Fog-Of-Tech docs): Stability needs Basic Rocketry
        // OR Engineering 101 — its cfg carries anyToUnlock = True.
        let node = by_id("stability").unwrap();
        assert!(node.any_to_unlock);
        let mut st = TechState::new();
        // Unlock ONLY engineering101 (bypassing the parent chain via the
        // internal list — the rule under test is the any-parent check).
        st.unlocked.push("engineering101");
        assert!(st.researchable("stability"), "any parent must suffice");
        // And the all-parents variant: nuclearPropulsion (anyToUnlock
        // = False) needs BOTH advFuelSystems and heavierRocketry.
        let np = by_id("nuclearPropulsion").unwrap();
        assert!(!np.any_to_unlock);
        st.unlocked.push("heavierRocketry");
        assert!(!st.researchable("nuclearPropulsion"), "all parents needed");
        st.unlocked.push("advFuelSystems");
        assert!(st.researchable("nuclearPropulsion"));
    }

    #[test]
    fn researchable_ids_exclude_unlocked_nodes() {
        let st = TechState::new();
        let ids = st.researchable_ids();
        assert!(ids.contains(&"basicRocketry"));
        assert!(!ids.contains(&"start"), "start is already unlocked");
        assert!(!ids.contains(&"stability"), "parents locked");
    }
}
