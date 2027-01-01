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
//! - **Phase 1 #2** decodes the prestige-tiered objective parameters
//!   from the generated extras into structured per-type [`Objective`]s
//!   and evaluates stock-equivalent completion rules (below). Where a
//!   stock objective needs a mechanic this build does not have yet
//!   (asteroids, comets, construction, EVA, crew, damage), the rule
//!   is the closest stock-equivalent, documented at its arm — every
//!   type stays completable in the current game.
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
    /// Objective progress (phase 1 #2: multi-step objectives count
    /// hits toward their target; single-shot objectives complete on
    /// the first satisfying event and land on 1).
    pub progress: u32,
    /// The decoded per-type objective (phase 1 #2). Stock fixes a
    /// contract's parameters when it is created.
    pub objective: Objective,
    /// Bodies visited so far (`DistinctBodies` objectives — Grand).
    pub visited: Vec<String>,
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
/// offer-expiry draw; rewards are pure template × multipliers; the
/// objective is decoded from the template + prestige (phase 1 #2).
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
        objective: decode_objective(template, prestige),
        visited: Vec::new(),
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

// ── Phase 1 #2 — per-type objectives and completion ────────────────────
//
// Stock: every contract type implements its own completion rules
// (Survey = scan N waypoints, Satellite = reach orbit parameters around
// a body, Base = deliver a base of N mass, …), driven by
// `ContractParameter` states — a contract completes when all of its
// parameters reach `ParameterState.Complete`. M5 chunk 10 wired a
// generic event-count model as a placeholder; this chunk decodes the
// prestige-tiered cfg parameters into structured per-type
// [`Objective`]s and evaluates stock-equivalent rules. Where a stock
// objective needs a mechanic this build does not have yet (asteroids,
// comets, construction, EVA, crew, damage), the rule is the closest
// stock-equivalent, documented at its arm — every type stays
// completable in the current game.

/// Vessel context attached to orbit/touchdown events. The app-side
/// emitters fill this from the live vessel + catalog; the rules read
/// it for cargo requirements (flag parts, wheel parts, delivered
/// mass). [`Default`] gives an empty cargo profile (tests, and events
/// emitted without vessel context).
#[derive(Clone, Debug, Default)]
pub struct VesselInfo {
    pub pid: String,
    pub name: String,
    /// Wet mass at event time, kg.
    pub mass_kg: f64,
    /// Total part cost, funds (catalog `cost`).
    pub cost_funds: f64,
    /// Carrying a flag part (flagPart*).
    pub has_flag: bool,
    /// Carrying a wheel / landing-gear part.
    pub has_wheels: bool,
    pub part_count: usize,
}

/// A stock-style event that can advance an active contract.
#[derive(Clone, Debug)]
pub enum ContractEvent {
    /// A vessel was launched. Phase 1 #2: a prerequisite, not an
    /// objective — no per-type contract completes on a bare launch.
    Launched,
    /// Reached a stable orbit around `body`.
    ReachedOrbit {
        body: String,
        eccentricity: f64,
        vessel: VesselInfo,
    },
    /// Touched down on `body`.
    Landed { body: String, vessel: VesselInfo },
    /// Splashed down on `body`.
    SplashedDown { body: String, vessel: VesselInfo },
    /// Collected `points` of science at `body`.
    ScienceCollected { body: String, points: f64 },
    /// Recovered a vessel (`pid`).
    VesselRecovered { pid: String },
    /// Tested `count` parts in the VAB (Test contracts).
    PartsTested { count: usize },
    /// A flight beat a stock record threshold (Progression contracts).
    RecordFlight { speed_ms: f64, distance_m: f64 },
    /// Rendezvoused with a placed asteroid within encounter range
    /// (Phase 1 #6 — the ARM objective; stock redirects to a
    /// specific asteroid, v1 any placed asteroid counts).
    AsteroidEncounter { vessel: VesselInfo },
}

/// What a contract's objective demands (decoded from the type
/// template + prestige at generation — stock fixes a contract's
/// parameters when it is created).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ObjectiveKind {
    /// Reach orbit around the contract body.
    Orbit,
    /// Reach orbit around the contract body; vessel mass ≥ target.
    OrbitWithMass,
    /// Reach orbit around ANY body but Kerbin — the legacy ARM
    /// deep-space proxy (pre-#6 active contracts keep it; new ARM
    /// contracts decode to [`ObjectiveKind::AsteroidRendezvous`]).
    DeepSpaceOrbit,
    /// Rendezvous with a placed asteroid within encounter range —
    /// the ARM objective (Phase 1 #6 replaced the deep-space proxy).
    AsteroidRendezvous,
    /// Reach an orbit at least [`COMET_ECCENTICITY`] eccentric — the
    /// CometDetection proxy (comets exist as placeable eccentric
    /// asteroids since phase 1 #6; the objective stays orbit-based —
    /// documented).
    EccentricOrbit,
    /// Reach the contract body (orbit, touchdown or splashdown).
    Reach,
    /// Touch down on the contract body.
    Landing,
    /// Touch down on the contract body; vessel mass ≥ target.
    LandingWithMass,
    /// Touch down on the contract body carrying a flag part.
    LandingWithFlag,
    /// Touch down on the contract body carrying wheel parts — the
    /// RoverConstruction delivery (driving itself is deferred).
    LandingWithWheels,
    /// Collect `target` science transmissions at the contract body
    /// (Survey = the prestige tier's waypoint count 1/2/3 — each
    /// waypoint scan proxies a science run; Science = 2).
    ScienceOnBody,
    /// Visit `target` distinct bodies (orbit / land / splash) — Grand.
    DistinctBodies,
    /// Recover a vessel.
    Recovery,
    /// Test parts in the VAB.
    PartsTest,
    /// Beat a stock record in one flight: speed ≥ target m/s OR
    /// downrange ≥ aux m (Progression).
    Record,
}

/// A decoded objective: [`ObjectiveKind`] + a prestige-tiered target
/// (count, mass, threshold …) and an optional aux threshold.
#[derive(Clone, Copy, Debug)]
pub struct Objective {
    pub kind: ObjectiveKind,
    pub target: f64,
    pub aux: f64,
}

/// Comet-like orbit threshold (documented design choice: comets
/// themselves land with phase 1 #6; an orbit at least this eccentric
/// counts as "comet-like" for CometDetection).
pub const COMET_ECCENTICITY: f64 = 0.5;

/// Decode a type template + prestige into the contract's objective.
/// The prestige tier selects the cfg's per-tier values (Survey
/// waypoints 1/2/3, Base/Station amounts 500/1000/2000, …); stock
/// fixes these when the contract is created.
pub fn decode_objective(template: &ContractTypeDef, prestige: Prestige) -> Objective {
    let tier = match prestige {
        Prestige::Trivial => "Trivial",
        Prestige::Significant => "Significant",
        Prestige::Exceptional => "Exceptional",
    };
    // Look up a prestige-tiered extra ("<Type>.<Tier><Suffix>").
    let tiered = |suffix: &str| -> f64 {
        let key = format!("{tier}{suffix}");
        template
            .extra_numeric
            .iter()
            .find(|(k, _)| k.ends_with(key.as_str()))
            .map(|&(_, v)| v)
            .unwrap_or(0.0)
    };
    // Look up an exact extra key with a fallback default.
    let plain = |key: &str, default: f64| -> f64 {
        template
            .extra_numeric
            .iter()
            .find(|(k, _)| *k == key)
            .map(|&(_, v)| v)
            .unwrap_or(default)
    };
    let obj = |kind: ObjectiveKind, target: f64, aux: f64| Objective { kind, target, aux };
    match template.id {
        // Asteroid redirect (Phase 1 #6): rendezvous with a placed
        // asteroid — the encounter event completes it.
        "ARM" => obj(ObjectiveKind::AsteroidRendezvous, 0.0, 0.0),
        // Deliver a base of at least the tier's Amount (kg — documented
        // unit assumption; stock checks the delivered base mass).
        "Base" => obj(ObjectiveKind::LandingWithMass, tiered(".Amount"), 0.0),
        // Plant the flag: touchdown carrying a flag part.
        "Flag" => obj(ObjectiveKind::LandingWithFlag, 0.0, 0.0),
        // Grand tour: visit three distinct bodies (Rarity is flavour).
        "Grand" => obj(ObjectiveKind::DistinctBodies, 3.0, 0.0),
        // Establish ISRU operations: touchdown (resource extraction
        // itself is deferred with the resource model).
        "ISRU" => obj(ObjectiveKind::Landing, 0.0, 0.0),
        // Beat a stock record in one flight (cfg MaxSpeedRecord /
        // MaxDistanceRecord; career-best tracking is deferred — the
        // thresholds are absolute).
        "Progression" => obj(
            ObjectiveKind::Record,
            plain("Progression.MaxSpeedRecord", 2500.0),
            plain("Progression.MaxDistanceRecord", 100_000.0),
        ),
        // Recover a vessel (stock targets specific vessel classes; any
        // recovery completes — documented).
        "Recovery" => obj(ObjectiveKind::Recovery, 0.0, 0.0),
        // Place a satellite in orbit around the body (stock's
        // orbit-type variants scale rewards, not completion).
        "Satellite" => obj(ObjectiveKind::Orbit, 0.0, 0.0),
        // Collect science at the body (stock: per-site; 2 runs).
        "Science" => obj(ObjectiveKind::ScienceOnBody, 2.0, 0.0),
        // Sentinel: orbit (asteroid scans deferred to phase 1 #6).
        "Sentinel" => obj(ObjectiveKind::Orbit, 0.0, 0.0),
        // Confirm a comet-like orbit (comets themselves land with
        // phase 1 #6).
        "CometDetection" => obj(ObjectiveKind::EccentricOrbit, COMET_ECCENTICITY, 0.0),
        // Station: orbit with a station of at least the tier's Amount.
        "Station" => obj(ObjectiveKind::OrbitWithMass, tiered(".Amount"), 0.0),
        // Survey the body's waypoints: the tier's waypoint count
        // (1/2/3) — each waypoint scan proxies a science run.
        "Survey" => obj(ObjectiveKind::ScienceOnBody, tiered("Waypoints").max(1.0), 0.0),
        // Test parts in the VAB (stock tests individual parts; the
        // VAB aggregates the design's tests into one event).
        "Test" => obj(ObjectiveKind::PartsTest, 0.0, 0.0),
        // Tourist excursion: reach the body (the crew model is
        // deferred — reaching counts for the tourists).
        "Tour" => obj(ObjectiveKind::Reach, 0.0, 0.0),
        // Comet sample: touchdown (comets themselves land with
        // phase 1 #6).
        "CometSample" => obj(ObjectiveKind::Landing, 0.0, 0.0),
        // Deliver and roll out a rover: touchdown carrying wheels
        // (driving the waypoints is deferred).
        "RoverConstruction" => obj(ObjectiveKind::LandingWithWheels, 0.0, 0.0),
        // Repair a vessel in orbit (the damage model is deferred —
        // reaching the body's orbit is the proxy).
        "VesselRepair" => obj(ObjectiveKind::Orbit, 0.0, 0.0),
        // Orbital construction (construction mechanics deferred).
        "OrbitalConstruction" => obj(ObjectiveKind::Orbit, 0.0, 0.0),
        // Unknown type: the most generic stock-equivalent (documented).
        _ => obj(ObjectiveKind::Reach, 0.0, 0.0),
    }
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

    /// The body of a visit event (orbit / land / splash), if any.
    fn visit_body(event: &ContractEvent) -> Option<&str> {
        match event {
            ContractEvent::ReachedOrbit { body, .. }
            | ContractEvent::Landed { body, .. }
            | ContractEvent::SplashedDown { body, .. } => Some(body),
            _ => None,
        }
    }

    /// Does this single-shot event satisfy the objective? (The
    /// multi-step kinds — ScienceOnBody, DistinctBodies — are handled
    /// in [`Self::apply`] and never reach here.)
    fn hit(&self, event: &ContractEvent) -> bool {
        match self.objective.kind {
            ObjectiveKind::Orbit => match event {
                ContractEvent::ReachedOrbit { body, .. } => body == &self.body,
                _ => false,
            },
            ObjectiveKind::OrbitWithMass => match event {
                ContractEvent::ReachedOrbit { body, vessel, .. } => {
                    body == &self.body && vessel.mass_kg >= self.objective.target
                }
                _ => false,
            },
            ObjectiveKind::DeepSpaceOrbit => match event {
                ContractEvent::ReachedOrbit { body, .. } => body != "Kerbin",
                _ => false,
            },
            ObjectiveKind::EccentricOrbit => match event {
                ContractEvent::ReachedOrbit { eccentricity, .. } => {
                    *eccentricity >= self.objective.target
                }
                _ => false,
            },
            ObjectiveKind::Reach => match Self::visit_body(event) {
                Some(body) => body == self.body.as_str(),
                None => false,
            },
            ObjectiveKind::Landing => match event {
                ContractEvent::Landed { body, .. } => body == &self.body,
                _ => false,
            },
            ObjectiveKind::LandingWithMass => match event {
                ContractEvent::Landed { body, vessel, .. } => {
                    body == &self.body && vessel.mass_kg >= self.objective.target
                }
                _ => false,
            },
            ObjectiveKind::LandingWithFlag => match event {
                ContractEvent::Landed { body, vessel, .. } => {
                    body == &self.body && vessel.has_flag
                }
                _ => false,
            },
            ObjectiveKind::LandingWithWheels => match event {
                ContractEvent::Landed { body, vessel, .. } => {
                    body == &self.body && vessel.has_wheels
                }
                _ => false,
            },
            ObjectiveKind::Recovery => matches!(event, ContractEvent::VesselRecovered { .. }),
            ObjectiveKind::PartsTest => matches!(event, ContractEvent::PartsTested { .. }),
            ObjectiveKind::AsteroidRendezvous => {
                matches!(event, ContractEvent::AsteroidEncounter { .. })
            }
            ObjectiveKind::Record => match event {
                ContractEvent::RecordFlight {
                    speed_ms,
                    distance_m,
                } => *speed_ms >= self.objective.target || *distance_m >= self.objective.aux,
                _ => false,
            },
            ObjectiveKind::ScienceOnBody | ObjectiveKind::DistinctBodies => false,
        }
    }

    /// Apply an event to an ACTIVE contract. Returns true when the
    /// contract completed on this event (state → Completed).
    pub fn apply(&mut self, event: &ContractEvent) -> bool {
        if self.state != ContractState::Active {
            return false;
        }
        match self.objective.kind {
            // Multi-step: each satisfying hit advances progress toward
            // the decoded target.
            ObjectiveKind::ScienceOnBody => {
                let body = match event {
                    ContractEvent::ScienceCollected { body, .. } => body,
                    _ => return false,
                };
                if body != &self.body {
                    return false;
                }
                self.progress += 1;
                if (self.progress as f64) >= self.objective.target {
                    self.state = ContractState::Completed;
                    return true;
                }
                false
            }
            ObjectiveKind::DistinctBodies => {
                let body = match Self::visit_body(event) {
                    Some(b) => b.to_string(),
                    None => return false,
                };
                if self.visited.contains(&body) {
                    return false;
                }
                self.visited.push(body);
                self.progress = self.visited.len() as u32;
                if self.progress >= self.objective.target as u32 {
                    self.state = ContractState::Completed;
                    return true;
                }
                false
            }
            // Single-shot: the first satisfying event completes it.
            _ => {
                if !self.hit(event) {
                    return false;
                }
                self.progress = 1;
                self.state = ContractState::Completed;
                true
            }
        }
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

    // ── Event builders (tests only) ────────────────────────────────────

    fn vessel(mass_kg: f64, has_flag: bool, has_wheels: bool) -> VesselInfo {
        VesselInfo {
            mass_kg,
            has_flag,
            has_wheels,
            ..Default::default()
        }
    }
    fn orbited(body: &str, e: f64) -> ContractEvent {
        ContractEvent::ReachedOrbit {
            body: body.to_string(),
            eccentricity: e,
            vessel: VesselInfo::default(),
        }
    }
    fn orbited_mass(body: &str, e: f64, mass_kg: f64) -> ContractEvent {
        ContractEvent::ReachedOrbit {
            body: body.to_string(),
            eccentricity: e,
            vessel: vessel(mass_kg, false, false),
        }
    }
    fn landed(body: &str, has_flag: bool, mass_kg: f64) -> ContractEvent {
        ContractEvent::Landed {
            body: body.to_string(),
            vessel: vessel(mass_kg, has_flag, false),
        }
    }
    fn landed_wheels(body: &str) -> ContractEvent {
        ContractEvent::Landed {
            body: body.to_string(),
            vessel: vessel(0.0, false, true),
        }
    }
    fn science(body: &str) -> ContractEvent {
        ContractEvent::ScienceCollected {
            body: body.to_string(),
            points: 5.0,
        }
    }

    // ── Generation, weights, multipliers (unchanged behaviour) ─────────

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

    // ── Phase 1 #2 — objective decoding ────────────────────────────────

    #[test]
    fn decode_objective_reads_the_prestige_tier_values() {
        // Base/Station amounts: Trivial 500, Significant 1000,
        // Exceptional 2000 (cfg values).
        let base = by_id("Base").unwrap();
        assert_eq!(
            decode_objective(base, Prestige::Trivial).kind,
            ObjectiveKind::LandingWithMass
        );
        assert_eq!(decode_objective(base, Prestige::Trivial).target, 500.0);
        assert_eq!(decode_objective(base, Prestige::Significant).target, 1000.0);
        assert_eq!(decode_objective(base, Prestige::Exceptional).target, 2000.0);
        let station = by_id("Station").unwrap();
        assert_eq!(
            decode_objective(station, Prestige::Trivial).kind,
            ObjectiveKind::OrbitWithMass
        );
        assert_eq!(decode_objective(station, Prestige::Trivial).target, 500.0);
        // Survey waypoints: 1/2/3 by tier.
        let survey = by_id("Survey").unwrap();
        assert_eq!(decode_objective(survey, Prestige::Trivial).target, 1.0);
        assert_eq!(decode_objective(survey, Prestige::Significant).target, 2.0);
        assert_eq!(decode_objective(survey, Prestige::Exceptional).target, 3.0);
        // Progression records come from the cfg extras.
        let prog = by_id("Progression").unwrap();
        let o = decode_objective(prog, Prestige::Trivial);
        assert_eq!(o.kind, ObjectiveKind::Record);
        assert_eq!(o.target, 2500.0); // MaxSpeedRecord
        assert_eq!(o.aux, 100_000.0); // MaxDistanceRecord
        // Every type decodes to a concrete kind (no panics, no zeros
        // where a target is required).
        for t in crate::contract_defs::CONTRACT_TYPES {
            let o = decode_objective(t, Prestige::Trivial);
            match o.kind {
                ObjectiveKind::ScienceOnBody | ObjectiveKind::DistinctBodies => {
                    assert!(o.target >= 1.0, "{} target {}", t.id, o.target);
                }
                ObjectiveKind::LandingWithMass | ObjectiveKind::OrbitWithMass => {
                    assert!(o.target > 0.0, "{} target {}", t.id, o.target);
                }
                ObjectiveKind::Record => {
                    assert!(o.target > 0.0 && o.aux > 0.0, "{}", t.id);
                }
                _ => {}
            }
        }
    }

    // ── Phase 1 #2 — per-type completion ───────────────────────────────

    fn encountered() -> ContractEvent {
        ContractEvent::AsteroidEncounter {
            vessel: VesselInfo::default(),
        }
    }

    /// Drive one completion-appropriate event sequence per type; the
    /// caller asserts the contract completed.
    fn complete_with(c: &mut ContractInstance, type_id: &str) -> bool {
        match type_id {
            "ARM" => {
                c.apply(&encountered());
            }
            "Base" => {
                c.apply(&landed("Mun", false, 600.0));
            }
            "Flag" => {
                c.apply(&landed("Mun", true, 0.0));
            }
            "Grand" => {
                c.apply(&orbited("Kerbin", 0.1));
                c.apply(&orbited("Mun", 0.1));
                c.apply(&orbited("Minmus", 0.1));
            }
            "ISRU" | "CometSample" => {
                c.apply(&landed("Mun", false, 0.0));
            }
            "Progression" => {
                c.apply(&ContractEvent::RecordFlight {
                    speed_ms: 2600.0,
                    distance_m: 0.0,
                });
            }
            "Recovery" => {
                c.apply(&ContractEvent::VesselRecovered { pid: "p".into() });
            }
            "Satellite" | "Sentinel" | "VesselRepair" | "OrbitalConstruction" => {
                c.apply(&orbited("Mun", 0.1));
            }
            "Science" => {
                c.apply(&science("Mun"));
                c.apply(&science("Mun"));
            }
            "Station" => {
                c.apply(&orbited_mass("Mun", 0.1, 600.0));
            }
            "Survey" => {
                c.apply(&science("Mun")); // Trivial = 1 waypoint
            }
            "Test" => {
                c.apply(&ContractEvent::PartsTested { count: 1 });
            }
            "Tour" => {
                c.apply(&landed("Mun", false, 0.0)); // Reach: landing counts
            }
            "CometDetection" => {
                c.apply(&orbited("Kerbin", 0.6)); // e ≥ 0.5
            }
            "RoverConstruction" => {
                c.apply(&landed_wheels("Mun"));
            }
            other => panic!("no completion recipe for {other}"),
        }
        c.state == ContractState::Completed
    }

    #[test]
    fn every_type_is_completable() {
        // Phase 1 #2 acceptance: all 19 types complete through their
        // stock-equivalent objective in the current game.
        for t in crate::contract_defs::CONTRACT_TYPES {
            let mut rng = Rng::new(99);
            let mut c = generate(t, Prestige::Trivial, "Mun", &mut rng);
            c.accept();
            assert!(complete_with(&mut c, t.id), "{} did not complete", t.id);
            assert_eq!(c.state, ContractState::Completed, "{}", t.id);
        }
    }

    #[test]
    fn accept_activates_and_objective_events_complete() {
        let flag = by_id("Flag").unwrap();
        let mut rng = Rng::new(1);
        let mut c = generate(flag, Prestige::Trivial, "Kerbin", &mut rng);
        // Not active yet: events do nothing.
        assert!(!c.apply(&ContractEvent::Launched));
        assert!(c.accept());
        assert!(!c.accept()); // already active
        // Phase 1 #2: a bare launch is a prerequisite, not an
        // objective — Flag needs a touchdown carrying a flag part.
        assert!(!c.apply(&ContractEvent::Launched));
        assert!(!c.apply(&landed("Kerbin", false, 0.0))); // no flag aboard
        // Right body + flag aboard: completes.
        assert!(c.apply(&landed("Kerbin", true, 0.0)));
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
        assert!(!c.apply(&landed("Kerbin", true, 0.0)));
        assert_eq!(c.progress, 0);
        // Right body: completes.
        assert!(c.apply(&landed("Mun", true, 0.0)));
        assert_eq!(c.state, ContractState::Completed);
    }

    #[test]
    fn survey_waypoint_counts_follow_the_prestige_tier() {
        // Stock: Trivial 1, Significant 2, Exceptional 3 waypoints.
        for (prestige, count) in [
            (Prestige::Trivial, 1u32),
            (Prestige::Significant, 2),
            (Prestige::Exceptional, 3),
        ] {
            let survey = by_id("Survey").unwrap();
            let mut rng = Rng::new(3);
            let mut c = generate(survey, prestige, "Kerbin", &mut rng);
            c.accept();
            for i in 1..count {
                assert!(!c.apply(&science("Kerbin")), "completed early");
                assert_eq!(c.progress, i);
            }
            // Wrong body does not count.
            assert!(!c.apply(&science("Mun")));
            // The final transmission completes it.
            assert!(c.apply(&science("Kerbin")));
            assert_eq!(c.state, ContractState::Completed);
        }
    }

    #[test]
    fn cargo_requirements_are_enforced() {
        // Base Trivial needs ≥ 500 kg delivered.
        let base = by_id("Base").unwrap();
        let mut rng = Rng::new(5);
        let mut c = generate(base, Prestige::Trivial, "Mun", &mut rng);
        c.accept();
        assert!(!c.apply(&landed("Mun", false, 400.0))); // too light
        assert_eq!(c.progress, 0);
        assert!(c.apply(&landed("Mun", false, 500.0))); // exactly at target
        assert_eq!(c.state, ContractState::Completed);
        // Station Trivial needs ≥ 500 kg in orbit.
        let station = by_id("Station").unwrap();
        let mut c2 = generate(station, Prestige::Trivial, "Mun", &mut rng);
        c2.accept();
        assert!(!c2.apply(&orbited_mass("Mun", 0.1, 400.0)));
        assert!(c2.apply(&orbited_mass("Mun", 0.1, 500.0)));
        assert_eq!(c2.state, ContractState::Completed);
    }

    #[test]
    fn flag_and_rover_cargo_are_enforced() {
        let mut rng = Rng::new(6);
        // Flag without a flag part does not complete.
        let flag = by_id("Flag").unwrap();
        let mut c = generate(flag, Prestige::Trivial, "Mun", &mut rng);
        c.accept();
        assert!(!c.apply(&landed("Mun", false, 0.0)));
        // Rover without wheels does not complete.
        let rover = by_id("RoverConstruction").unwrap();
        let mut c2 = generate(rover, Prestige::Trivial, "Mun", &mut rng);
        c2.accept();
        assert!(!c2.apply(&landed("Mun", false, 0.0)));
        assert!(c2.apply(&landed_wheels("Mun")));
        assert_eq!(c2.state, ContractState::Completed);
    }

    #[test]
    fn eccentric_orbit_needs_a_comet_like_orbit() {
        let cd = by_id("CometDetection").unwrap();
        let mut rng = Rng::new(8);
        let mut c = generate(cd, Prestige::Trivial, "Kerbin", &mut rng);
        c.accept();
        assert!(!c.apply(&orbited("Kerbin", 0.3)));
        assert!(c.apply(&orbited("Kerbin", 0.5))); // at threshold
        assert_eq!(c.state, ContractState::Completed);
    }

    #[test]
    fn asteroid_rendezvous_completes_arm() {
        let arm = by_id("ARM").unwrap();
        let mut rng = Rng::new(9);
        let mut c = generate(arm, Prestige::Significant, "Kerbin", &mut rng);
        c.accept();
        // Phase 1 #6: an orbit alone no longer completes the redirect.
        assert!(!c.apply(&orbited("Duna", 0.2)));
        assert!(c.apply(&encountered()));
        assert_eq!(c.state, ContractState::Completed);
    }

    #[test]
    fn grand_tour_counts_distinct_bodies_only() {
        let grand = by_id("Grand").unwrap();
        let mut rng = Rng::new(10);
        let mut c = generate(grand, Prestige::Trivial, "Kerbin", &mut rng);
        c.accept();
        assert!(!c.apply(&orbited("Kerbin", 0.1)));
        assert!(!c.apply(&orbited("Kerbin", 0.1))); // repeat: no progress
        assert_eq!(c.progress, 1);
        assert!(!c.apply(&orbited("Mun", 0.1)));
        assert_eq!(c.progress, 2);
        assert!(c.apply(&orbited("Minmus", 0.1)));
        assert_eq!(c.state, ContractState::Completed);
        assert_eq!(c.progress, 3);
    }

    #[test]
    fn progression_records_use_the_cfg_thresholds() {
        let prog = by_id("Progression").unwrap();
        let mut rng = Rng::new(11);
        let mut c = generate(prog, Prestige::Trivial, "Kerbin", &mut rng);
        c.accept();
        assert!(!c.apply(&ContractEvent::RecordFlight {
            speed_ms: 2400.0,
            distance_m: 50_000.0,
        }));
        assert!(!c.apply(&ContractEvent::RecordFlight {
            speed_ms: 0.0,
            distance_m: 99_999.0,
        }));
        assert!(c.apply(&ContractEvent::RecordFlight {
            speed_ms: 2500.0,
            distance_m: 0.0,
        })); // at the speed threshold
        assert_eq!(c.state, ContractState::Completed);
    }

    #[test]
    fn launch_is_a_prerequisite_not_an_objective() {
        // Phase 1 #2: no type completes on a bare launch any more.
        for t in crate::contract_defs::CONTRACT_TYPES {
            let mut rng = Rng::new(12);
            let mut c = generate(t, Prestige::Trivial, "Mun", &mut rng);
            c.accept();
            assert!(
                !c.apply(&ContractEvent::Launched),
                "{} completed on launch",
                t.id
            );
        }
    }

    #[test]
    fn recovery_and_part_test_events_complete_their_types() {
        let rec = by_id("Recovery").unwrap();
        let mut rng = Rng::new(13);
        let mut c = generate(rec, Prestige::Trivial, "Kerbin", &mut rng);
        c.accept();
        assert!(c.apply(&ContractEvent::VesselRecovered {
            pid: "abc".into()
        }));

        let test = by_id("Test").unwrap();
        let mut c2 = generate(test, Prestige::Trivial, "Kerbin", &mut rng);
        c2.accept();
        assert!(c2.apply(&ContractEvent::PartsTested { count: 2 }));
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
        assert!(c.apply(&landed("Kerbin", true, 0.0)));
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