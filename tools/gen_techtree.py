#!/usr/bin/env python3
"""Generate crates/nksp-sim/src/tech_tree.rs from the stock TechTree.cfg.

Machine-generated (the project rule): every stock-data-derived file comes
from a generator with its tests embedded, so a cfg edit regenerates the
data and re-checks it in one step.

Parses game-data/Squad/Resources/TechTree.cfg (KSP 1.x RDNode format):
  - RDNode fields: id, title, description, cost, hideEmpty, nodeName,
    anyToUnlock, icon, pos, scale
  - Parent sub-blocks: parentID (+ lineFrom/lineTo, visual only — skipped)
  - Titles/descriptions resolve the "#autoLOC_x = <English>" comment form.

Stock unlock semantics (verified 2026-12-29, Fog-Of-Tech + KSPDocsSite):
  anyToUnlock = True  -> node researchable when ANY parent is unlocked
                         (stock default for most nodes)
  anyToUnlock = False -> ALL parents required
Parts are gated separately by per-part TechRequired (M5 follow-up; the
repo's part cfgs carry it on only 8 files — flagged for PC cross-check).
"""

import re
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
SRC = REPO / "game-data/Squad/Resources/TechTree.cfg"
OUT = REPO / "crates/nksp-sim/src/tech_tree.rs"


def strip_comment(line: str) -> str:
    """Remove a trailing // comment (keeps the comment text separately)."""
    idx = line.find("//")
    if idx < 0:
        return line, ""
    return line[:idx], line[idx + 2 :]


def resolve_loc(value: str, comment: str) -> str:
    """'#autoLOC_x //#autoLOC_x = English' -> 'English'."""
    comment = comment.strip()
    m = re.match(r"#autoLOC_\d+\s*=\s*(.*)", comment)
    if m:
        return m.group(1).strip()
    return value.strip()


def parse_cfg_two_pass(text: str):
    lines = text.splitlines()
    nodes = []
    # Pass 1: collect tag lines in order with line numbers.
    tag_at = {}  # line index -> tag name
    for i, raw in enumerate(lines):
        s = raw.strip()
        if s in ("RDNode", "Parent", "Line", "TechTree"):
            tag_at[i] = s
    # Pass 2: walk with a stack; when a "{" opens, use the most recent tag.
    stack = []  # list of dicts: {"kind":..., "data":..., "parents":[...]}
    last_tag = None
    root = {"kind": "root", "data": {}, "parents": []}
    stack = [root]
    for i, raw in enumerate(lines):
        s = raw.strip()
        if not s:
            continue
        if i in tag_at:
            last_tag = tag_at[i]
            continue
        if s == "{":
            kind = last_tag or "unknown"
            stack.append({"kind": kind, "data": {}, "parents": []})
            last_tag = None
            continue
        if s == "}":
            if len(stack) > 1:
                done = stack.pop()
                if done["kind"] == "Parent":
                    pid = done["data"].get("parentID", ("", ""))[0]
                    if pid:
                        # attach to the enclosing node
                        for j in range(len(stack) - 1, -1, -1):
                            if stack[j]["kind"] == "RDNode":
                                stack[j]["parents"].append(pid)
                                break
                elif done["kind"] == "RDNode":
                    nodes.append(done)
            continue
        if "=" in s:
            key, _, rest = s.partition("=")
            key = key.strip()
            value, comment = strip_comment(rest.strip())
            stack[-1]["data"][key] = (value.strip(), comment.strip())
    return nodes


def num(value: str) -> float:
    v, _ = strip_comment(value)
    return float(v.strip())


def rs_str(s: str) -> str:
    return '"' + s.replace("\\", "\\\\").replace('"', '\\"') + '"'


def main() -> int:
    text = SRC.read_text(encoding="utf-8-sig")
    nodes = parse_cfg_two_pass(text)
    if not nodes:
        print("no RDNode blocks parsed", file=sys.stderr)
        return 1

    ids = [n["data"]["id"][0] for n in nodes]
    if len(set(ids)) != len(ids):
        print("duplicate node ids", file=sys.stderr)
        return 1
    id_set = set(ids)
    for n in nodes:
        for p in n["parents"]:
            if p not in id_set:
                print(f"unresolved parent {p} in {n['data']['id'][0]}", file=sys.stderr)
                return 1

    entries = []
    n_any = n_all = 0
    for n in nodes:
        d = n["data"]
        nid = d["id"][0]
        title = resolve_loc(*d.get("title", ("", "")))
        desc = resolve_loc(*d.get("description", ("", "")))
        cost = num(d.get("cost", ("0", ""))[0])
        hide_empty = d.get("hideEmpty", ("False", ""))[0].lower() == "true"
        any_to_unlock = d.get("anyToUnlock", ("True", ""))[0].lower() == "true"
        n_any += any_to_unlock
        n_all += not any_to_unlock
        pos_raw = d.get("pos", ("0,0,0", ""))[0]
        px, py, _pz = [float(x) for x in pos_raw.split(",")[:3]]
        scale = num(d.get("scale", ("1", ""))[0])
        parents = ", ".join(rs_str(p) for p in n["parents"])
        entries.append(
            f"""    TechNode {{
        id: {rs_str(nid)},
        title: {rs_str(title)},
        description: {rs_str(desc)},
        cost: {cost!r},
        parents: &[{parents}],
        any_to_unlock: {str(any_to_unlock).lower()},
        hide_empty: {str(hide_empty).lower()},
        pos: ({px!r}, {py!r}),
        scale: {scale!r},
    }},"""
        )

    # Sanity: `start` must be free and parentless; every other node needs
    # at least one parent (KSP's tree is rooted at start).
    start = next((n for n in nodes if n["data"]["id"][0] == "start"), None)
    if start is None:
        print("no 'start' node", file=sys.stderr)
        return 1
    if num(start["data"].get("cost", ("0", ""))[0]) != 0.0 or start["parents"]:
        print("start node must cost 0 and have no parents", file=sys.stderr)
        return 1
    for n in nodes:
        if n["data"]["id"][0] != "start" and not n["parents"]:
            print(f"node {n['data']['id'][0]} has no parent", file=sys.stderr)
            return 1
    # Reachability from start (walking parents upward must reach start).
    by_id = {n["data"]["id"][0]: n for n in nodes}
    for nid in ids:
        seen = set()
        cur = nid
        while cur not in seen:
            seen.add(cur)
            node = by_id[cur]
            if cur == "start":
                break
            cur = node["parents"][0]
        else:
            print(f"node {nid} unreachable from start", file=sys.stderr)
            return 1

    out = f"""//! GENERATED by tools/gen_techtree.py from
//! game-data/Squad/Resources/TechTree.cfg — DO NOT EDIT BY HAND.
//!
//! The stock KSP 1.x tech tree: {len(nodes)} nodes rooted at `start`
//! (cost 0, unlocked from the beginning). Unlock semantics (verified
//! against stock behaviour): `any_to_unlock = true` (stock default for
//! most nodes) makes a node researchable when ANY parent is unlocked;
//! `false` requires ALL parents. Research spends science points equal
//! to the node's `cost` from the science bank (see `crate::science`).

/// One stock tech tree node (TechTree.cfg RDNode).
pub struct TechNode {{
    /// Config id (e.g. `basicRocketry`).
    pub id: &'static str,
    /// Resolved English title (the cfg's `#autoLOC` comment form).
    pub title: &'static str,
    /// Resolved English description.
    pub description: &'static str,
    /// Research cost in science points.
    pub cost: f64,
    /// Parent node ids (empty only for `start`).
    pub parents: &'static [&'static str],
    /// Stock `anyToUnlock`: true = any parent suffices, false = all.
    pub any_to_unlock: bool,
    /// Stock `hideEmpty` (UI hint; carried for fidelity).
    pub hide_empty: bool,
    /// Tree layout position (x, y) from the cfg's `pos`.
    pub pos: (f32, f32),
    /// UI scale from the cfg.
    pub scale: f32,
}}

pub const NODE_COUNT: usize = {len(nodes)};

pub const NODES: &[TechNode] = &[
{chr(10).join(entries)}
];

/// Look up a node by config id.
pub fn by_id(id: &str) -> Option<&'static TechNode> {{
    NODES.iter().find(|n| n.id == id)
}}

#[cfg(test)]
mod tests {{
    use super::*;

    #[test]
    fn tree_shape_matches_the_cfg() {{
        assert_eq!(NODES.len(), NODE_COUNT);
        assert_eq!(NODE_COUNT, {len(nodes)});
        // Ids unique.
        let mut seen = std::collections::HashSet::new();
        for n in NODES {{
            assert!(seen.insert(n.id), "duplicate id {{}}", n.id);
        }}
        // start: free, parentless, present.
        let start = by_id("start").expect("start node");
        assert_eq!(start.cost, 0.0);
        assert!(start.parents.is_empty());
        // Every other node has >= 1 parent, all resolvable.
        for n in NODES {{
            if n.id == "start" {{
                continue;
            }}
            assert!(!n.parents.is_empty(), "{{}} has no parent", n.id);
            for p in n.parents {{
                assert!(by_id(p).is_some(), "{{}}: unresolved parent {{}}", n.id, p);
            }}
        }}
        // Titles resolved (no raw #autoLOC keys left).
        for n in NODES {{
            assert!(!n.title.contains("#autoLOC"), "{{}}: {{}}", n.id, n.title);
            assert!(!n.title.is_empty(), "{{}}: empty title", n.id);
        }}
        // Costs sane.
        for n in NODES {{
            assert!(n.cost >= 0.0, "{{}}: negative cost", n.id);
        }}
        // Spot check against the cfg: experimentalElectrics costs 1000.
        assert_eq!(by_id("experimentalElectrics").unwrap().cost, 1000.0);
    }}

    #[test]
    fn any_to_unlock_distribution_matches_the_cfg() {{
        let any = NODES.iter().filter(|n| n.any_to_unlock).count();
        let all = NODES.len() - any;
        // Stock cfg: 39 anyToUnlock=True, 24 False (verified 2026-12-29).
        assert_eq!(any, 39, "any_to_unlock count");
        assert_eq!(all, 24, "all-parents count");
    }}

    #[test]
    fn every_node_is_reachable_from_start() {{
        // Walk parents upward; must reach `start` (KSP's tree is rooted).
        for n in NODES {{
            let mut seen = std::collections::HashSet::new();
            let mut cur = n.id;
            let mut reached = false;
            while !seen.contains(cur) {{
                seen.insert(cur);
                let node = by_id(cur).unwrap();
                if cur == "start" {{
                    reached = true;
                    break;
                }}
                cur = node.parents[0];
            }}
            assert!(reached, "{{}} unreachable from start", n.id);
        }}
    }}
}}
"""
    OUT.write_text(out, encoding="utf-8")
    print(f"wrote {OUT} ({len(nodes)} nodes; {n_any} any / {n_all} all)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())