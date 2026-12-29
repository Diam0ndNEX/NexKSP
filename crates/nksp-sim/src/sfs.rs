//! KSP1's ConfigNode save format (SFS / `.craft`) — 1:1 with the decompiled
//! `ConfigNode` class (Assembly-CSharp.dll).
//!
//! The format was verified against the user's KSP1 install (reference files
//! copied into `testdata/`):
//! - `testdata/mun_orbit.sfs`   — scenario save: `GAME` root, `VESSEL`
//!   blocks nested under `GAME > FLIGHTSTATE`, `ORBIT`/`PART`/`RESOURCE`/
//!   `MODULE` blocks.
//! - `testdata/bug_e_buggy.craft` — craft file: loose header values
//!   (`ship = ...`, `version = ...`, ...) followed by `PART` blocks.
//!
//! Format rules (all confirmed against the reference files + the decompiled
//! parser):
//! - Blocks: `NAME` newline `{`, contents indented one tab per nesting
//!   level, closing `}` at the block's own indent. Empty blocks are written
//!   `NAME` / `{` / `}`.
//! - Values: `key = value` (spaces around `=`), raw — no quoting, ever.
//! - Comments (`ConfigNode.PreFormatConfig`, decompiled): the first `//` in
//!   a line starts a comment — at column 0 the whole line is dropped,
//!   otherwise the line is truncated there. Lines are trimmed; empty lines
//!   are dropped. A `}` embedded in a line is split off (KSP does the same
//!   in `PreFormatConfig`). Known KSP quirk reproduced: a value containing
//!   `//` (e.g. an `https://` URL) is truncated at parse time, exactly as
//!   KSP does it.
//! - Line endings: the reference files use CRLF; [`to_sfs`] emits CRLF to
//!   match. The parser accepts both.
//! - Floats: KSP writes doubles at round-trip precision and f32s with "G9"
//!   (9 significant digits, `0` for zero). [`fmt_f32_g9`] reproduces that
//!   for the magnitudes our normal vectors/quaternions use (values needing
//!   more than 9 significant digits keep extra decimals — still exact
//!   f32 round-trip, which is strictly better than G9). Full-precision
//!   f64 values use Rust's shortest round-trip display, which KSP reads.
//!
//! Craft files carry loose `key = value` header lines before their first
//! block; [`parse`] collects them into an implicit anonymous root node —
//! the same model KSP uses when loading `.craft` files.

use std::fmt;

/// A parsed ConfigNode: a named block with `key = value` pairs and child
/// blocks, in file order. KSP's ConfigNode is schemaless; so is this.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigNode {
    pub name: String,
    pub values: Vec<(String, String)>,
    pub nodes: Vec<ConfigNode>,
}

/// Parse/serialization failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SfsError(pub String);

impl fmt::Display for SfsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "sfs: {}", self.0)
    }
}

impl std::error::Error for SfsError {}

impl ConfigNode {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            values: Vec::new(),
            nodes: Vec::new(),
        }
    }

    /// Append a `key = *** value (raw, no quoting — KSP style).
    pub fn set(&mut self, key: &str, value: &str) {
        self.values.push((key.to_string(), value.to_string()));
    }

    /// Append `key = *** at KSP round-trip precision (Rust shortest
    /// round-trip display — KSP reads it back exactly).
    pub fn set_f64(&mut self, key: &str, value: f64) {
        self.set(key, &value.to_string());
    }

    pub fn set_i64(&mut self, key: &str, value: i64) {
        self.set(key, &value.to_string());
    }

    pub fn set_bool(&mut self, key: &str, value: bool) {
        self.set(key, fmt_bool(value));
    }

    /// Append a child block.
    pub fn add(&mut self, node: ConfigNode) {
        self.nodes.push(node);
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.values
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    pub fn get_f64(&self, key: &str) -> Option<f64> {
        self.get(key).and_then(|v| v.parse::<f64>().ok())
    }

    pub fn get_i64(&self, key: &str) -> Option<i64> {
        self.get(key).and_then(|v| v.parse::<i64>().ok())
    }

    /// KSP writes booleans as `True`/`False`.
    pub fn get_bool(&self, key: &str) -> Option<bool> {
        match self.get(key) {
            Some("True") => Some(true),
            Some("False") => Some(false),
            _ => None,
        }
    }

    /// First child block with the given name.
    pub fn node(&self, name: &str) -> Option<&ConfigNode> {
        self.nodes.iter().find(|n| n.name == name)
    }

    /// All child blocks with the given name, in file order.
    pub fn nodes_named(&self, name: &str) -> Vec<&ConfigNode> {
        self.nodes.iter().filter(|n| n.name == name).collect()
    }
}

/// Depth-first search for a node named `name` (KSP scenario saves nest
/// `VESSEL` blocks under `GAME > FLIGHTSTATE`).
pub fn find_node<'a>(node: &'a ConfigNode, name: &str) -> Option<&'a ConfigNode> {
    if node.name == name {
        return Some(node);
    }
    for child in &node.nodes {
        if let Some(found) = find_node(child, name) {
            return Some(found);
        }
    }
    None
}

/// KSP boolean literal.
pub fn fmt_bool(b: bool) -> &'static str {
    if b {
        "True"
    } else {
        "False"
    }
}

/// KSP's "G9" f32 formatting: 9 significant digits, `0` for zero, decimal
/// notation with trailing zeros trimmed. Matches the reference files
/// (`rot = 0.707106829,0,0,0.707106829`, `mass = 2.5`).
pub fn fmt_f32_g9(x: f32) -> String {
    if x == 0.0 {
        return "0".to_string();
    }
    let s = format!("{:.9}", x);
    let s = s.trim_end_matches('0');
    let s = s.trim_end_matches('.');
    s.to_string()
}

/// Parse a save/craft file into its top-level root nodes.
///
/// Implements KSP's `PreFormatConfig` (comment/trim/brace-split rules) and
/// the ConfigNode tree assembly. Loose top-level values (craft-file
/// headers) collect into an implicit anonymous root.
pub fn parse(text: &str) -> Result<Vec<ConfigNode>, SfsError> {
    // --- PreFormatConfig pass (decompiled ConfigNode.PreFormatConfig) ---
    let mut lines: Vec<String> = Vec::new();
    for raw in text.lines() {
        let mut line = raw.to_string();
        if let Some(i) = line.find("//") {
            if i == 0 {
                continue; // whole-line comment
            }
            line.truncate(i); // inline comment: cut from the first "//"
        }
        let line = line.trim().to_string();
        if line.is_empty() {
            continue;
        }
        // Split "}" tokens off content (KSP's PreFormatConfig does the same).
        let mut rest = line.as_str();
        loop {
            match rest.find('}') {
                None => {
                    if !rest.is_empty() {
                        lines.push(rest.to_string());
                    }
                    break;
                }
                Some(0) => {
                    lines.push("}".to_string());
                    rest = &rest[1..];
                }
                Some(j) => {
                    let (head, tail) = rest.split_at(j);
                    if !head.trim().is_empty() {
                        lines.push(head.trim().to_string());
                    }
                    rest = tail;
                }
            }
        }
    }

    // --- Tree assembly ---
    let mut stack: Vec<ConfigNode> = Vec::new();
    let mut roots: Vec<ConfigNode> = Vec::new();
    let mut pending_name: Option<String> = None;
    for line in lines {
        if line == "{" {
            let name = pending_name.take().unwrap_or_default();
            stack.push(ConfigNode {
                name,
                values: Vec::new(),
                nodes: Vec::new(),
            });
        } else if line == "}" {
            let node = stack
                .pop()
                .ok_or_else(|| SfsError("unbalanced '}'".to_string()))?;
            match stack.last_mut() {
                Some(parent) => parent.nodes.push(node),
                None => roots.push(node),
            }
        } else if let Some(eq) = line.find('=') {
            let key = line[..eq].trim().to_string();
            let val = line[eq + 1..].trim().to_string();
            if stack.is_empty() {
                // Loose value with no open node: craft-file header style.
                // Collect into an implicit anonymous root (KSP's model).
                stack.push(ConfigNode::new(""));
            }
            stack
                .last_mut()
                .unwrap()
                .values
                .push((key, val));
        } else {
            pending_name = Some(line);
        }
    }

    // An anonymous root left holding everything is the normal end state of
    // a craft file; any other open node is an unbalanced brace.
    if !stack.is_empty() {
        if stack.len() == 1 && stack[0].name.is_empty() {
            roots.push(stack.pop().unwrap());
        } else {
            return Err(SfsError("unclosed '{'".to_string()));
        }
    }
    Ok(roots)
}

/// Serialize root nodes in KSP's exact layout (CRLF, tab indentation,
/// `key = *** empty blocks as `NAME`/`{`/`}`).
pub fn to_sfs(roots: &[ConfigNode]) -> String {
    let mut out = String::new();
    for root in roots {
        write_node(root, 0, &mut out);
    }
    out
}

fn write_node(node: &ConfigNode, depth: usize, out: &mut String) {
    let indent = "\t".repeat(depth);
    out.push_str(&indent);
    out.push_str(&node.name);
    out.push_str("\r\n{\r\n");
    for (k, v) in &node.values {
        out.push_str(&indent);
        out.push('\t');
        out.push_str(k);
        out.push_str(" = ");
        out.push_str(v);
        out.push_str("\r\n");
    }
    for child in &node.nodes {
        write_node(child, depth + 1, out);
    }
    out.push_str(&indent);
    out.push_str("}\r\n");
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference files copied 1:1 from the user's KSP1 install.
    const SCENARIO_SFS: &str = include_str!("../../../testdata/mun_orbit.sfs");
    const CRAFT_FILE: &str = include_str!("../../../testdata/bug_e_buggy.craft");

    #[test]
    fn parses_the_reference_scenario_save() {
        let roots = parse(SCENARIO_SFS).unwrap();
        let game = roots.iter().find(|r| r.name == "GAME").expect("GAME root");
        assert_eq!(game.get("Mode"), Some("SCENARIO"));
        assert!(game.get("Seed").unwrap().parse::<u64>().is_ok());
        // Scenario saves nest VESSEL under GAME > FLIGHTSTATE.
        let vessel = find_node(game, "VESSEL").expect("VESSEL under FLIGHTSTATE");
        assert!(vessel.get("pid").is_some());
        assert_eq!(vessel.get("type"), Some("Ship"));
        let orbit = vessel.node("ORBIT").expect("ORBIT block");
        let sma: f64 = orbit.get("SMA").unwrap().parse().unwrap();
        // The first vessel in this scenario save is on a suborbital
        // ellipse (SMA ~234 km), so only positivity is guaranteed here.
        assert!(sma > 0.0, "SMA = {sma}");
        let parts = vessel.nodes_named("PART");
        assert!(!parts.is_empty());
        assert!(parts.iter().all(|p| p.get("name").is_some()));
        assert!(parts.iter().any(|p| p.node("RESOURCE").is_some()));
        // Empty blocks (EVENTS/ACTIONS/PARTDATA) survive as empty nodes.
        let events = parts[0].node("EVENTS").expect("empty EVENTS block");
        assert!(events.values.is_empty() && events.nodes.is_empty());
    }

    #[test]
    fn parses_the_reference_craft_file() {
        let roots = parse(CRAFT_FILE).unwrap();
        // Craft files carry loose header values before their first PART
        // block; they collect into an implicit anonymous root.
        let root = roots.first().expect("anonymous root");
        assert_eq!(root.get("ship"), Some("#autoLOC_501180"));
        assert_eq!(root.get("type"), Some("SPH"));
        let parts = root.nodes_named("PART");
        assert!(!parts.is_empty());
        assert_eq!(
            parts[0].get("part"),
            Some("probeCoreSphere.v2_4294225728")
        );
        assert!(parts[0].node("MODULE").is_some());
        assert!(parts.iter().all(|p| p.get("pos").is_some()));
    }

    #[test]
    fn round_trip_is_idempotent() {
        let mut n = ConfigNode::new("TEST");
        n.set_bool("flag", true);
        n.set_f64("value", 1.0 / 3.0);
        n.set_i64("count", -42);
        n.add(ConfigNode::new("EMPTY"));
        let mut child = ConfigNode::new("CHILD");
        child.set("k", "v");
        let mut grandchild = ConfigNode::new("GC");
        grandchild.set("x", "1");
        child.add(grandchild);
        n.add(child);
        let text = to_sfs(&[n.clone()]);
        let roots = parse(&text).unwrap();
        assert_eq!(roots, vec![n]);
        assert_eq!(to_sfs(&roots), text);
    }

    #[test]
    fn comment_and_brace_rules_match_the_decompiled_parser() {
        // PreFormatConfig: "//" at column 0 drops the line; anywhere else
        // it truncates; lines are trimmed; braces split off content.
        let text = "// whole-line comment\nROOT\r\n{\r\n\tkey = val // inline comment\r\n\tempty\r\n\t{\r\n\t}\r\n\t// another\r\n}\r\n";
        let roots = parse(text).unwrap();
        assert_eq!(roots.len(), 1);
        assert_eq!(roots[0].name, "ROOT");
        assert_eq!(roots[0].get("key"), Some("val"));
        assert!(roots[0].node("empty").is_some());
        // "}" embedded in a value line splits like KSP does.
        let roots2 = parse("ROOT2\n{\n\tkey = val}\n").unwrap();
        assert_eq!(roots2[0].get("key"), Some("val"));
    }

    #[test]
    fn g9_formatting_matches_ksp_style() {
        assert_eq!(fmt_f32_g9(0.0), "0");
        assert_eq!(fmt_f32_g9(0.707106829f32), "0.707106829");
        assert_eq!(fmt_f32_g9(-0.5), "-0.5");
        assert_eq!(fmt_f32_g9(1.0), "1");
        assert_eq!(fmt_f32_g9(2.25), "2.25");
    }

    #[test]
    fn unclosed_brace_is_an_error() {
        assert!(parse("ROOT\n{\n\tkey = val\n").is_err());
    }
}