//! M5 chunk 5 — runtime contract generation (sim side).
//!
//! Turns [`contract_defs`] templates into offered contract instances the
//! way stock Mission Control does. Stock semantics verified 2026-12-30
//! against KSPDocsSite (`Contracts.ContractSystem`, `Contracts.Contract`)
//! and the stock multiplier table (DMagic forum post, mirrored in the
//! ContractConfigurator wiki):
//!
//! - Difficulty is **prestige**: `Trivial` / `Significant` / `Exceptional`
//!   (the cfg's own comments confirm the mapping — "easy/medium/hard
//!   difficulty" ↔ Trivial/Significant/Exceptional parameters).
//! - Rewards, advances and failure penalties scale by
//!   `prestige_multiplier × body_multiplier`.
//! - Stock `ContractSystem.GenerateContract(int seed, ...)` is
//!   seed-driven; the offer pool is chosen by per-type **weight**
//!   (`Dictionary<string, int>` in stock — ints, matching our cfg's
//!   integer weights), adjusted +12 on accept / −8 on decline / −2, −1
//!   on withdraw, clamped to [10, 90].
//! - Stock state machine: Generated → Offered → (Declined |
//!   OfferExpired | Active → (Completed | Failed | DeadlineExpired |
//!   Cancelled | Withdrawn)).
//!
//! Scope notes (documented, not guessed):
//! - The reputation-driven offer-count curve (`GameVariables.
//!   GetContractCounts(rep, avgContracts, …)`) needs the PC-only
//!   `GameVariables` code; until then every prestige tier offers the
//!   same pool (weights only).
//! - Planet-specific *objective* parameters (waypoint counts, survey
//!   ranges, …) live in the generated extras; **M5 chunk 10** wires a
//!   generic event-count completion model (below) — the per-type
//!   parameter decode (e.g. Survey's prestige-tier waypoint counts
//!   1/2/3) is still a follow-up.
//! - No `rand` dependency: stock passes a seed, and a seeded xorshift64*
//!   keeps generation deterministic and testable.

use crate::career::CareerState;
use crate::contract_defs::{ContractTypeDef, WEIGHTS, by_id};

/// Stock `Contract.ContractPrestige` — the difficulty tiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prestige {
    Trivial,
    Significant,
    Exceptional,
}

impl Prestige {
    /// Stock prestige reward multiplier (Trivial 1.00, Significant
    /// 1.25, Exceptional 1.50).
    pub fn multiplier(self) -> f64 {
        match self {
            Prestige::Trivial => 1.00,
            Prestige::Significant => 1.25,
            Prestige::Exceptional => 1.50,
        }
    }
}

/// Stock body reward multiplier table (rewards/advances/penalties all
/// scale with it). Bodies we have not modelled yet are still listed —
/// the table is stock data, independent of our body set.
pub fn body_multiplier(body: &str) -> f64 {
    match body {
        "Sun" | "Kerbol" => 4.0,
        "Moho" => 7.0,
        "Eve" => 5.0,
        "Gilly" => 6.0,
        "Kerbin" => 1.0,
        "Mun" => 2.0,
        "Minmus" => 2.0,
        "Duna" => 5.0,
        "Ike" => 5.0,
        "Jool" => 6.0,
        "Laythe" => 8.0,
        "Vall" => 8.0,
        "Bop" => 8.0,
        "Tylo" => 8.0,
        "Pol" => 8.0,
        "Dres" => 6.0,
        "Eeloo" => 10.0,
        _ => 1.0, // unknown body: stock treats missing entries as 1.0 (documented assumption)
    }
}

/// Stock `Contract.State` (the subset Mission Control tracks for us).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContractState {
    Generated,
    Offered,
    OfferExpired,
    Declined,
    Cancelled,
    Active,
    Completed,
    DeadlineExpired,
    Failed,
    Withdrawn,
}

/// A generated contract instance.
#[derive(Clone, Debug)]
pub struct ContractInstance {
    pub type_id: &'static str,
    pub prestige: Prestige,
    /// Target body for the objectives (stock picks a weighted body;
    /// callers pass it in until the weighted-choice chunk lands).
    pub body: String,
    /// Funds paid on acceptance (base × multipliers).
    pub advance: f64,
    /// Funds paid on completion (base × multipliers).
    pub reward_funds: f64,
    /// Reputation paid on completion (base × multipliers).
    pub reward_reputation: f64,
    /// Science paid on completion (base × multipliers).
    pub reward_science: f64,
    /// Funds penalty on failure (base × multipliers).
    pub failure_funds: f64,
    /// Reputation penalty on failure (base × multipliers).
    pub failure_reputation: f64,
    /// Days the player gets to complete it (template's DeadlineDays;
    /// `None` = the template omits it — stock `DeadlineType.None`).
    pub deadline_days: Option<i64>,
    /// Days it sits in Mission Control before expiring (uniform in the
    /// template's [expire_min, expire_max] range, seeded).
    pub expires_in_days: i64,
    pub state: ContractState,
    /// Objective progress (M5 chunk 10 — generic event-count model).
    pub progress: u32,
}

/// Seeded xorshift64* — deterministic stand-in for stock's seeded
/// `System.Random` (stock `GenerateContract` takes a seed).
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    /// Uniform integer in `[lo, hi]` inclusive.
    pub fn range(&mut self, lo: i64, hi: i64) -> i64 {
        debug_assert!(lo <= hi);
        // xorshift64*
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        let scaled = x.wrapping_mul(0x2545_F491_4F6C_DD1D);
        let span = (hi - lo + 1) as u64;
        lo + (scaled % span) as i64
    }
    /// Weighted choice over (item, weight) pairs; weights ≤ 0 skipped.
    pub fn weighted<'a, T>(
        &mut self,
        items: impl IntoIterator<Item = (&'a str, i64, T)>,
    ) -> Option<(&'a str, T)> {
        let mut total = 0i64;
        let mut kept: Vec<(&'a str, i64, T)> = Vec::new();
        for (name, w, t) in items {
            if w > 0 {
                total += w;
                kept.push((name, w, t));
            }
        }
        if kept.is_empty() {
            return None;
        }
        let pick = self.range(0, total - 1);
        let mut acc = 0;
        let mut last: Option<(&'a str, T)> = None;
        for (name, w, t) in kept {
            acc += w;
            if pick < acc {
                return Some((name, t));
            }
            last = Some((name, t));
        }
        // Unreachable when pick < total; kept as a safety net.
        last
    }
}

/// Generate one contract instance from a template. `rng` drives the
/// offer-expiry draw; rewards are pure template × multipliers.
pub fn generate(
    template: &ContractTypeDef,
    prestige: Prestige,
    body: &str,
    rng: &mut Rng,
) -> ContractInstance {
    let m = prestige.multiplier() * body_multiplier(body);
    let scale = |v: Option<f64>| v.unwrap_or(0.0) * m;
    let lo = template.expire_min_days.unwrap_or(1).max(1);
    let hi = template.expire_max_days.unwrap_or(lo).max(lo);
    ContractInstance {
        type_id: template.id,
        prestige,
        body: body.to_string(),
        advance: scale(template.funds_base_advance),
        reward_funds: scale(template.funds_base_reward),
        reward_reputation: scale(template.reputation_base_reward),
        reward_science: scale(template.science_base_reward),
        failure_funds: scale(template.funds_base_failure),
        failure_reputation: scale(template.reputation_base_failure),
        deadline_days: template.deadline_days,
        expires_in_days: rng.range(lo, hi),
        state: ContractState::Offered,
        progress: 0,
    }
}

/// Per-type offer weights (stock `ContractSystem.ContractWeights` —
/// ints). Initialised to the cfg default; clamped to [minimum, maximum].
#[derive(Clone, Debug)]
pub struct WeightBook {
    weights: std::collections::HashMap<String, i64>,
}

impl WeightBook {
    pub fn new() -> Self {
        let mut weights = std::collections::HashMap::new();
        for t in crate::contract_defs::CONTRACT_TYPES {
            weights.insert(t.id.to_string(), WEIGHTS.default as i64);
        }
        WeightBook { weights }
    }

    pub fn get(&self, type_id: &str) -> i64 {
        *self
            .weights
            .get(type_id)
            .unwrap_or(&(WEIGHTS.default as i64))
    }

    /// Stock `WeightAdjustment(name, delta)` — clamped to the cfg's
    /// [minimum, maximum].
    pub fn adjust(&mut self, type_id: &str, delta: i64) {
        if let Some(w) = self.weights.get_mut(type_id) {
            *w = (*w + delta).clamp(WEIGHTS.minimum as i64, WEIGHTS.maximum as i64);
        }
    }

    /// Pick a type by weight (stock `WeightedContractChoice`), returning
    /// the template. Weights ≤ 0 are skipped; all-zero ⇒ None.
    pub fn pick<'a>(&mut self, rng: &mut Rng) -> Option<&'a ContractTypeDef> {
        let pairs: Vec<(&str, i64, ())> = crate::contract_defs::CONTRACT_TYPES
            .iter()
            .map(|t| (t.id, self.get(t.id), ()))
            .collect();
        let (name, ()) = rng.weighted(pairs)?;
        by_id(name)
    }

    /// Stock outcome adjustments: accept +12, decline −8, withdraw
    /// (read) −2 / (seen) −1.
    pub fn on_accept(&mut self, type_id: &str) {
        self.adjust(type_id, WEIGHTS.accept_delta as i64);
    }
    pub fn on_decline(&mut self, type_id: &str) {
        self.adjust(type_id, WEIGHTS.decline_delta as i64);
    }
    pub fn on_withdraw(&mut self, type_id: &str, seen: bool) {
        self.adjust(
            type_id,
            if seen {
                WEIGHTS.withdraw_seen_delta as i64
            } else {
                WEIGHTS.withdraw_read_delta as i64
            },
        );
    }
}

// ── M5 chunk 10 — contract objectives and completion ───────────────────
//
// Stock: every contract type implements its own completion rules
// (Survey = visit N waypoints, Satellite = reach orbit parameters
// around a body, Science = run experiments at a body, …). The
// generated extras carry the raw per-type cfg values; decoding them
// into structured objectives is a follow-up. Until then this is a
// documented **generic event-count model**: body-aware events advance
// an active contract's progress; reaching the type's target completes
// it and pays the (already-scaled) rewards.

/// A stock-style event that can advance an active contract.
#[derive(Clone, Debug)]
pub enum ContractEvent {
    /// A vessel was launched (body-agnostic; advances any contract).
    Launched,
    /// Reached orbit around `body`.
    ReachedOrbit { body: String },
    /// Touched down on `body`.
    Landed { body: String },
    /// Splashed down on `body`.
    SplashedDown { body: String },
    /// Collected `points` of science at `body`.
    ScienceCollected { body: String, points: f64 },
    /// Recovered a vessel (`pid`).
    VesselRecovered { pid: String },
}

impl ContractInstance {
    /// Stock: accepting activates the contract (the advance payout is
    /// the caller's job — [`CareerState::earn_funds`]).
    pub fn accept(&mut self) -> bool {
        if self.state == ContractState::Offered {
            self.state = ContractState::Active;
            true
        } else {
            false
        }
    }

    /// Generic objective target per type (documented simplification:
    /// stock's per-type parameters live in the generated extras —
    /// e.g. Survey's prestige-tier waypoint counts 1/2/3 wire in a
    /// follow-up; Survey defaults to the hardest tier's 3 here).
    fn target(&self) -> u32 {
        match self.type_id {
            "Survey" => 3,
            "Science" => 2,
            _ => 1,
        }
    }

    /// Does this event advance this contract? Body-aware for
    /// destination/science contracts; generic otherwise (documented).
    fn matches(&self, event: &ContractEvent) -> bool {
        match event {
            ContractEvent::Launched | ContractEvent::VesselRecovered { .. } => true,
            ContractEvent::ReachedOrbit { body }
            | ContractEvent::Landed { body }
            | ContractEvent::SplashedDown { body }
            | ContractEvent::ScienceCollected { body, .. } => body == &self.body,
        }
    }

    /// Apply an event to an ACTIVE contract. Returns true when the
    /// contract completed on this event (state → Completed).
    pub fn apply(&mut self, event: &ContractEvent) -> bool {
        if self.state != ContractState::Active || !self.matches(event) {
            return false;
        }
        self.progress += 1;
        if self.progress >= self.target() {
            self.state = ContractState::Completed;
            return true;
        }
        false
    }

    /// Pay the completion rewards into the career. Stock scales funds
    /// and reputation by the gain multipliers — [`CareerState::
    /// earn_funds`] / [`CareerState::change_reputation`] apply them;
    /// the science reward is banked by the caller's `ScienceStore`.
    pub fn payout(&self, career: &mut CareerState) {
        career.earn_funds(self.reward_funds);
        career.change_reputation(self.reward_reputation);
    }

    /// Pay the failure penalties (loss multipliers via the career
    /// helpers; a failed contract whose penalty exceeds the bank simply
    /// floors at 0 funds — stock behaviour).
    pub fn penalty(&self, career: &mut CareerState) {
        career.spend_funds(self.failure_funds);
        career.change_reputation(-self.failure_reputation);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prestige_and_body_mults_match_the_stock_table() {
        assert_eq!(Prestige::Trivial.multiplier(), 1.00);
        assert_eq!(Prestige::Significant.multiplier(), 1.25);
        assert_eq!(Prestige::Exceptional.multiplier(), 1.50);
        assert_eq!(body_multiplier("Kerbin"), 1.0);
        assert_eq!(body_multiplier("Mun"), 2.0);
        assert_eq!(body_multiplier("Eve"), 5.0);
        assert_eq!(body_multiplier("Jool"), 6.0);
        assert_eq!(body_multiplier("Eeloo"), 10.0);
        assert_eq!(body_multiplier("Kerbol"), 4.0); // Sun entry, our name
    }

    #[test]
    fn generate_scales_by_prestige_and_body_and_stays_in_range() {
        let flag = by_id("Flag").unwrap();
        // Trivial × Kerbin = 1.0 ⇒ base values pass through.
        let mut rng = Rng::new(1);
        let c = generate(flag, Prestige::Trivial, "Kerbin", &mut rng);
        assert_eq!(c.advance, 23000.0);
        assert_eq!(c.reward_funds, 58000.0);
        assert_eq!(c.reward_reputation, 14.0);
        assert_eq!(c.deadline_days, Some(2130));
        assert!((1..=7).contains(&c.expires_in_days));
        assert_eq!(c.state, ContractState::Offered);
        // Exceptional × Eeloo = 1.50 × 10.0 = 15.0.
        let c2 = generate(flag, Prestige::Exceptional, "Eeloo", &mut rng);
        assert_eq!(c2.advance, 23000.0 * 15.0);
        assert_eq!(c2.reward_reputation, 14.0 * 15.0);
    }

    #[test]
    fn generate_is_deterministic_for_a_seed() {
        let arm = by_id("ARM").unwrap();
        let mut a = Rng::new(42);
        let mut b = Rng::new(42);
        let ca = generate(arm, Prestige::Significant, "Duna", &mut a);
        let cb = generate(arm, Prestige::Significant, "Duna", &mut b);
        assert_eq!(ca.expires_in_days, cb.expires_in_days);
        assert_eq!(ca.reward_funds, cb.reward_funds);
        // Duna × Significant = 5.0 × 1.25 = 6.25 on the ARM base.
        assert_eq!(ca.reward_funds, 120000.0 * 6.25);
    }

    #[test]
    fn weight_book_clamps_and_adjusts_like_stock() {
        let mut wb = WeightBook::new();
        assert_eq!(wb.get("Flag"), 30);
        wb.on_accept("Flag");
        assert_eq!(wb.get("Flag"), 42); // 30 + 12
        for _ in 0..20 {
            wb.on_accept("Flag");
        }
        assert_eq!(wb.get("Flag"), 90); // clamped at maximum
        for _ in 0..30 {
            wb.on_decline("Flag");
        }
        assert_eq!(wb.get("Flag"), 10); // clamped at minimum
        wb.on_withdraw("Flag", false);
        assert_eq!(wb.get("Flag"), 10); // still clamped
        wb.on_withdraw("Flag", true);
        assert_eq!(wb.get("Flag"), 10);
    }

    #[test]
    fn weighted_pick_respects_weights() {
        let mut rng = Rng::new(7);
        // Deterministic: with all weights equal the pick is in range and
        // every type is reachable over many draws.
        let mut wb = WeightBook::new();
        let mut seen = std::collections::HashSet::new();
        for _ in 0..200 {
            let t = wb.pick(&mut rng).expect("some type");
            seen.insert(t.id);
        }
        assert!(seen.len() >= 10, "only reached {} types", seen.len());
        // Zero-weight types are skipped.
        wb.adjust("Flag", -100); // clamps to 10, not 0 — stock clamps too
        assert_eq!(wb.get("Flag"), 10);
    }

    #[test]
    fn accept_activates_and_matching_event_completes() {
        let flag = by_id("Flag").unwrap();
        let mut rng = Rng::new(1);
        let mut c = generate(flag, Prestige::Trivial, "Kerbin", &mut rng);
        // Not active yet: events do nothing.
        assert!(!c.apply(&ContractEvent::Launched));
        assert!(c.accept());
        assert!(!c.accept()); // already active
        // Flag's target is 1 (generic): the first matching event wins.
        assert!(c.apply(&ContractEvent::Launched));
        assert_eq!(c.state, ContractState::Completed);
        assert_eq!(c.progress, 1);
    }

    #[test]
    fn events_are_body_aware() {
        let flag = by_id("Flag").unwrap();
        let mut rng = Rng::new(2);
        let mut c = generate(flag, Prestige::Trivial, "Mun", &mut rng);
        c.accept();
        // Wrong body: no progress.
        assert!(!c.apply(&ContractEvent::Landed {
            body: "Kerbin".into()
        }));
        assert_eq!(c.progress, 0);
        // Right body: completes.
        assert!(c.apply(&ContractEvent::Landed { body: "Mun".into() }));
        assert_eq!(c.state, ContractState::Completed);
    }

    #[test]
    fn survey_needs_three_events() {
        let survey = by_id("Survey").unwrap();
        let mut rng = Rng::new(3);
        let mut c = generate(survey, Prestige::Trivial, "Kerbin", &mut rng);
        c.accept();
        assert!(!c.apply(&ContractEvent::ReachedOrbit {
            body: "Kerbin".into()
        }));
        assert!(!c.apply(&ContractEvent::Landed {
            body: "Kerbin".into()
        }));
        assert_eq!(c.progress, 2);
        assert!(c.apply(&ContractEvent::SplashedDown {
            body: "Kerbin".into()
        }));
        assert_eq!(c.state, ContractState::Completed);
    }

    #[test]
    fn payout_and_penalty_move_the_career() {
        // Flag, Trivial × Kerbin: advance 23 000, reward 58 000 funds,
        // +14 rep on completion, −7 rep on failure (cfg values pass
        // through at multiplier 1.0).
        let flag = by_id("Flag").unwrap();
        let mut rng = Rng::new(4);
        let mut c = generate(flag, Prestige::Trivial, "Kerbin", &mut rng);
        let mut career = CareerState::new();
        // Accept advance (caller's job).
        career.earn_funds(c.advance);
        assert_eq!(career.funds, 48_000.0);
        // Complete + payout.
        c.accept();
        assert!(c.apply(&ContractEvent::Launched));
        c.payout(&mut career);
        assert_eq!(career.funds, 48_000.0 + 58_000.0);
        assert_eq!(career.reputation, 14.0);
        // Failure penalty on a second career.
        let mut c2 = generate(flag, Prestige::Trivial, "Kerbin", &mut rng);
        let mut career2 = CareerState::new();
        c2.accept();
        c2.state = ContractState::Failed;
        c2.penalty(&mut career2);
        assert_eq!(career2.funds, 25_000.0); // Flag failure funds = 0
        assert_eq!(career2.reputation, -7.0);
    }
}
