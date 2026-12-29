#!/usr/bin/env python3
"""Generate crates/nksp-sim/src/contract_defs.rs from the stock Contracts.cfg.

Machine-generated (the project rule): every stock-data-derived file comes
from a generator with its tests embedded.

Parses game-data/Squad/Contracts/Contracts.cfg (KSP 1.x):
  - Top-level contract weights (WeightDefault/Minimum/Maximum,
    accept/decline/withdraw deltas, AverageAvailableContracts) — the
    Mission Control weight dynamics.
  - The 19 contract TYPE templates (ARM, Base, Flag, Grand, ISRU,
    Progression, Recovery, Satellite, Science, Sentinel,
    CometDetection, Station, Survey, Test, Tour, CometSample,
    RoverConstruction, VesselRepair, OrbitalConstruction), each with
    an optional common schema (MaximumExistent, Expiration, Funds,
    Science, Reputation) — field presence varies per type, so the
    generated struct uses Options.
  - Type-specific numeric/bool parameters outside the common schema
    are captured as path-qualified extras (e.g.
    "ARM.SignificantSolarEjectionChance").

Runtime contract *generation* (random planets/orbits/difficulty) is the
next chunk — it consumes these templates plus the planet list.
"""

import re
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
SRC = REPO / "game-data/Squad/Contracts/Contracts.cfg"
OUT = REPO / "crates/nksp-sim/src/contract_defs.rs"

# Common-schema keys we lift into typed fields; everything else numeric/bool
# becomes a path-qualified extra.
KNOWN = {
    ("Expiration", "MinimumExpireDays"),
    ("Expiration", "MaximumExpireDays"),
    ("Expiration", "DeadlineDays"),
    ("Funds", "BaseAdvance"),
    ("Funds", "BaseReward"),
    ("Funds", "BaseFailure"),
    ("Science", "BaseReward"),
    ("Reputation", "BaseReward"),
    ("Reputation", "BaseFailure"),
}
TOP_WEIGHTS = [
    "WeightDefault",
    "WeightMinimum",
    "WeightMaximum",
    "WeightAcceptDelta",
    "WeightDeclineDelta",
    "WeightWithdrawReadDelta",
    "WeightWithdrawSeenDelta",
    "AverageAvailableContracts",
]


def strip_comment(s: str) -> str:
    idx = s.find("//")
    return (s[:idx] if idx >= 0 else s).strip()


def parse2(text: str):
    """Parse the regular cfg layout: Contracts > TYPE > (SUBBLOCK) > key.

    Returns (root_scalars, types). `types` is a list of
    (type_name, {(block_or_None, key): value}) with paths relative to the
    type frame: keys directly under the type get block=None, keys inside
    a sub-block (Expiration/Funds/Science/Reputation/...) get that
    block's name. Deeper nesting is flattened with the innermost frame
    name (does not occur in the stock cfg).
    """
    root_scalars = {}
    types = []
    stack = []  # frames: [kind, name, data]; stack[0]=Contracts, [1]=TYPE
    pending_tag = None
    for raw in text.splitlines():
        line = raw.strip()
        if not line:
            continue
        if line == "{":
            stack.append([pending_tag or "block", pending_tag, {}])
            pending_tag = None
            continue
        if line == "}":
            if len(stack) > 1:
                # A TYPE frame closes when the stack was [Contracts, TYPE]
                # before the pop; sub-blocks (Expiration/...) close deeper.
                was_top_type = len(stack) == 2
                kind, name, data = stack.pop()
                if was_top_type and kind != "block":
                    types.append((name, data))
                elif data and stack:
                    # Sub-block closed: merge its path-qualified keys into
                    # the parent (the type's data dict).
                    stack[-1][2].update(data)
            continue
        m = re.match(r"^([A-Z][A-Za-z]*)\s*(?://.*)?$", line)
        if m and "=" not in line:
            pending_tag = m.group(1)
            continue
        if "=" in line:
            key, _, rest = line.partition("=")
            key = key.strip()
            value = strip_comment(rest)
            if len(stack) == 1:
                # Inside the Contracts frame: top-level weight scalar.
                root_scalars[key] = value
            elif len(stack) == 2 and stack[1][1] is not None:
                # Directly under a TYPE frame: type-level key.
                stack[-1][2][(None, key)] = value
            else:
                # Under a sub-block (or deeper): path-qualify.
                block = stack[-1][1]
                stack[-1][2][(block, key)] = value
    return root_scalars, types


def num(v: str):
    return float(v)


def rs_str(s: str) -> str:
    return '"' + s.replace("\\", "\\\\").replace('"', '\\"') + '"'


def opt_i64(v):
    return "None" if v is None else f"Some({int(num(v))})"


def opt_f64(v):
    return "None" if v is None else f"Some({num(v)!r})"


def main() -> int:
    text = SRC.read_text(encoding="utf-8-sig")
    root_scalars, types = parse2(text)
    if len(types) != 19:
        print(f"expected 19 contract types, got {len(types)}", file=sys.stderr)
        return 1
    names = [t[0] for t in types]
    if len(set(names)) != len(names):
        print("duplicate type names", file=sys.stderr)
        return 1

    # Top-level weights must all be present.
    missing = [k for k in TOP_WEIGHTS if k not in root_scalars]
    if missing:
        print(f"missing top-level weights: {missing}", file=sys.stderr)
        return 1

    entries = []
    # Survey-style aliases: Base* -> Default* (Survey contracts name their
    # reward keys "DefaultReward"/"DefaultAdvance"/"DefaultFailure").
    ALIAS = {
        "BaseAdvance": "DefaultAdvance",
        "BaseReward": "DefaultReward",
        "BaseFailure": "DefaultFailure",
    }
    for name, data in types:
        def grab(block, key):
            v = data.get((block, key))
            if v is not None:
                return v
            alias = ALIAS.get(key)
            return data.get((block, alias)) if alias else None

        maximum_existent = grab(None, "MaximumExistent")
        exp_min = grab("Expiration", "MinimumExpireDays")
        exp_max = grab("Expiration", "MaximumExpireDays")
        deadline = grab("Expiration", "DeadlineDays")
        f_adv = grab("Funds", "BaseAdvance")
        f_rew = grab("Funds", "BaseReward")
        f_fail = grab("Funds", "BaseFailure")
        s_rew = grab("Science", "BaseReward")
        r_rew = grab("Reputation", "BaseReward")
        r_fail = grab("Reputation", "BaseFailure")
        # Extras: unknown numeric/bool params, path-qualified.
        known_keys = {
            (None, "MaximumExistent"),
        } | {
            (b, k)
            for (b, k) in KNOWN
        } | {
            (b, ALIAS[k])
            for (b, k) in KNOWN
            if k in ALIAS
        }
        extras_num = []
        extras_bool = []
        for (block, key), value in data.items():
            if (block, key) in known_keys:
                continue
            path = f"{name}.{block + '.' if block else ''}{key}"
            if value in ("True", "False"):
                extras_bool.append((path, value == "True"))
            else:
                try:
                    v = num(value)
                except ValueError:
                    continue  # strings skipped (documented)
                extras_num.append((path, v))
        extras_num.sort()
        extras_bool.sort()
        en = ", ".join(f"({rs_str(k)}, {v!r})" for k, v in extras_num)
        eb = ", ".join(f"({rs_str(k)}, {str(v).lower()})" for k, v in extras_bool)
        entries.append(
            f"""    ContractTypeDef {{
        id: {rs_str(name)},
        maximum_existent: {opt_i64(maximum_existent)},
        expire_min_days: {opt_i64(exp_min)},
        expire_max_days: {opt_i64(exp_max)},
        deadline_days: {opt_i64(deadline)},
        funds_base_advance: {opt_f64(f_adv)},
        funds_base_reward: {opt_f64(f_rew)},
        funds_base_failure: {opt_f64(f_fail)},
        science_base_reward: {opt_f64(s_rew)},
        reputation_base_reward: {opt_f64(r_rew)},
        reputation_base_failure: {opt_f64(r_fail)},
        extra_numeric: &[{en}],
        extra_bool: &[{eb}],
    }},"""
        )

    w = {k: num(root_scalars[k]) for k in TOP_WEIGHTS}
    out = f"""//! GENERATED by tools/gen_contracts.py from
//! game-data/Squad/Contracts/Contracts.cfg — DO NOT EDIT BY HAND.
//!
//! The stock KSP 1.x career contract system's two data halves:
//!
//! 1. [`WEIGHTS`] — Mission Control's per-type weight dynamics (a type's
//!    weight rises when accepted, falls when declined/expired; contracts
//!    are offered by weight).
//! 2. [`CONTRACT_TYPES`] — the 19 contract type templates. Field presence
//!    varies per type (verified against the cfg), so sparse fields are
//!    `Option`s. Type-specific parameters outside the common schema are
//!    captured path-qualified in `extra_numeric`/`extra_bool` (string
//!    parameters are skipped — documented; runtime generation will need
//!    them and will extend the generator).
//!
//! Runtime contract generation (random planets/orbits/difficulty from
//! these templates) is the next chunk.

/// One contract parameter outside the common schema, path-qualified
/// (e.g. `ARM.SignificantSolarEjectionChance`).
pub type ExtraParam = (&'static str, f64);

/// A stock contract type template (Contracts.cfg top-level block).
pub struct ContractTypeDef {{
    /// Type id (the cfg block name, e.g. `ARM`).
    pub id: &'static str,
    /// `MaximumExistent` — max active+inactive of this type (None = the
    /// type omits it; stock then treats it as unbounded — documented).
    pub maximum_existent: Option<i64>,
    /// `Expiration.MinimumExpireDays`.
    pub expire_min_days: Option<i64>,
    /// `Expiration.MaximumExpireDays`.
    pub expire_max_days: Option<i64>,
    /// `Expiration.DeadlineDays`.
    pub deadline_days: Option<i64>,
    /// `Funds.BaseAdvance` (paid on acceptance, before modifiers).
    pub funds_base_advance: Option<f64>,
    /// `Funds.BaseReward` (paid on completion, before modifiers).
    pub funds_base_reward: Option<f64>,
    /// `Funds.BaseFailure` (penalty on failure, before modifiers).
    pub funds_base_failure: Option<f64>,
    /// `Science.BaseReward`.
    pub science_base_reward: Option<f64>,
    /// `Reputation.BaseReward`.
    pub reputation_base_reward: Option<f64>,
    /// `Reputation.BaseFailure`.
    pub reputation_base_failure: Option<f64>,
    /// Type-specific numeric parameters (path-qualified, cfg order).
    pub extra_numeric: &'static [ExtraParam],
    /// Type-specific boolean parameters (path-qualified, cfg order).
    pub extra_bool: &'static [(&'static str, bool)],
}}

pub const CONTRACT_COUNT: usize = {len(types)};

pub const CONTRACT_TYPES: &[ContractTypeDef] = &[
{chr(10).join(entries)}
];

/// Mission Control contract weights (Contracts.cfg top level).
pub struct ContractWeights {{
    pub default: f64,
    pub minimum: f64,
    pub maximum: f64,
    pub accept_delta: f64,
    pub decline_delta: f64,
    pub withdraw_read_delta: f64,
    pub withdraw_seen_delta: f64,
    pub average_available: f64,
}}

pub const WEIGHTS: ContractWeights = ContractWeights {{
    default: {w['WeightDefault']!r},
    minimum: {w['WeightMinimum']!r},
    maximum: {w['WeightMaximum']!r},
    accept_delta: {w['WeightAcceptDelta']!r},
    decline_delta: {w['WeightDeclineDelta']!r},
    withdraw_read_delta: {w['WeightWithdrawReadDelta']!r},
    withdraw_seen_delta: {w['WeightWithdrawSeenDelta']!r},
    average_available: {w['AverageAvailableContracts']!r},
}};

/// Look up a contract type by id.
pub fn by_id(id: &str) -> Option<&'static ContractTypeDef> {{
    CONTRACT_TYPES.iter().find(|t| t.id == id)
}}

#[cfg(test)]
mod tests {{
    use super::*;

    #[test]
    fn contract_types_match_the_cfg() {{
        assert_eq!(CONTRACT_TYPES.len(), CONTRACT_COUNT);
        assert_eq!(CONTRACT_COUNT, {len(types)});
        let mut seen = std::collections::HashSet::new();
        for t in CONTRACT_TYPES {{
            assert!(seen.insert(t.id), "duplicate {{}}", t.id);
        }}
        // Spot checks against the cfg (Flag block, verified 2026-12-29).
        let flag = by_id("Flag").unwrap();
        assert_eq!(flag.maximum_existent, Some(9999));
        assert_eq!(flag.expire_min_days, Some(1));
        assert_eq!(flag.expire_max_days, Some(7));
        assert_eq!(flag.deadline_days, Some(2130));
        assert_eq!(flag.funds_base_advance, Some(23000.0));
        assert_eq!(flag.funds_base_reward, Some(58000.0));
        assert_eq!(flag.funds_base_failure, Some(0.0));
        assert_eq!(flag.reputation_base_reward, Some(14.0));
        assert_eq!(flag.reputation_base_failure, Some(7.0));
        // ARM carries its solar-ejection parameters as extras.
        let arm = by_id("ARM").unwrap();
        assert!(arm
            .extra_numeric
            .iter()
            .any(|(k, _)| *k == "ARM.SignificantSolarEjectionChance"));
        // Every type carries a Reputation sub-block (verified presence).
        for t in CONTRACT_TYPES {{
            assert!(
                t.reputation_base_reward.is_some(),
                "{{}} lacks Reputation.BaseReward",
                t.id
            );
        }}
    }}

    #[test]
    fn weights_match_the_cfg() {{
        assert_eq!(WEIGHTS.default, 30.0);
        assert_eq!(WEIGHTS.minimum, 10.0);
        assert_eq!(WEIGHTS.maximum, 90.0);
        assert_eq!(WEIGHTS.accept_delta, 12.0);
        assert_eq!(WEIGHTS.decline_delta, -8.0);
        assert_eq!(WEIGHTS.withdraw_read_delta, -2.0);
        assert_eq!(WEIGHTS.withdraw_seen_delta, -1.0);
        assert_eq!(WEIGHTS.average_available, 10.0);
        assert!(WEIGHTS.minimum < WEIGHTS.default && WEIGHTS.default < WEIGHTS.maximum);
    }}
}}
"""
    OUT.write_text(out, encoding="utf-8")
    print(f"wrote {OUT} ({len(types)} types)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())