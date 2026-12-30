//! M5 chunk 3: career economy state (funds + reputation).
//!
//! Stock defaults from `GameParameters.CareerParams` (KSPDocsSite class
//! reference + stock persistent.sfs samples, verified 2026-12-29):
//!
//! ```text
//! StartingFunds = 25000    StartingReputation = 0    StartingScience = 0
//! FundsGainMultiplier = 1  FundsLossMultiplier = 1   RepGainMultiplier = 1
//! RepLossMultiplier = 1    RepLossDeclined = 1       ScienceGainMultiplier = 1
//! TechTreeUrl = GameData/Squad/Resources/TechTree.cfg
//! ```
//!
//! Reputation range: -1000..+1000 (displayed as -100%..+100%; the raw
//! value shows in the load-game window — Japanese KSP wiki).
//!
//! ## Documented scope
//!
//! - **In-memory only**: SFS persistence (the CAREER/SCENARIO nodes of
//!   persistent.sfs) is a follow-up — the stock save layout needs the
//!   PC install's persistent.sfs or an online sample to copy keys 1:1.
//! - **Recovery payouts not wired**: stock refunds part cost scaled by
//!   distance from the recovery site (pad/runway 100%, KSC grounds
//!   98%, otherwise distance-based — wiki); the sim has no launch-site
//!   distance model until M6 terrain, so `recovery::RecoveryReport::funds`
//!   stays 0 until then.
//! - Contracts/agencies/strategies (the remaining M5 pillars) consume
//!   this state when they land; `ScienceStore` and `TechState` stay
//!   independent modules — a `Career` aggregate is a tracking-station-
//!   chunk decision.

use bevy_ecs::prelude::*;

/// One career's economy state.
#[derive(Clone, Debug, PartialEq, Resource)]
pub struct CareerState {
    /// Funds (stock start: 25 000).
    pub funds: f64,
    /// Reputation, clamped to -1000..1000 (stock start: 0).
    pub reputation: f64,
    /// Stock `FundsGainMultiplier` (default 1).
    pub funds_gain_mult: f64,
    /// Stock `FundsLossMultiplier` (default 1).
    pub funds_loss_mult: f64,
    /// Stock `RepGainMultiplier` (default 1).
    pub rep_gain_mult: f64,
    /// Stock `RepLossMultiplier` (default 1).
    pub rep_loss_mult: f64,
}

pub const STARTING_FUNDS: f64 = 25_000.0;
pub const STARTING_REPUTATION: f64 = 0.0;
pub const REP_MIN: f64 = -1000.0;
pub const REP_MAX: f64 = 1000.0;

impl CareerState {
    /// Fresh career with the stock defaults.
    pub fn new() -> Self {
        Self {
            funds: STARTING_FUNDS,
            reputation: STARTING_REPUTATION,
            funds_gain_mult: 1.0,
            funds_loss_mult: 1.0,
            rep_gain_mult: 1.0,
            rep_loss_mult: 1.0,
        }
    }

    /// Income (contract rewards, milestones): scaled by the gain
    /// multiplier, floored at zero funds (stock never goes below 0).
    pub fn earn_funds(&mut self, amount: f64) {
        self.funds = (self.funds + amount * self.funds_gain_mult).max(0.0);
    }

    /// Expenditure (part costs, upgrades, crew): scaled by the loss
    /// multiplier. Returns false when funds cannot cover it (stock
    /// refuses the purchase rather than going negative).
    pub fn spend_funds(&mut self, amount: f64) -> bool {
        let cost = amount * self.funds_loss_mult;
        if self.funds >= cost {
            self.funds -= cost;
            true
        } else {
            false
        }
    }

    /// Reputation delta: positive scaled by the gain multiplier,
    /// negative by the loss multiplier; clamped to ±1000.
    pub fn change_reputation(&mut self, delta: f64) {
        let scaled = if delta >= 0.0 {
            delta * self.rep_gain_mult
        } else {
            delta * self.rep_loss_mult
        };
        self.reputation = (self.reputation + scaled).clamp(REP_MIN, REP_MAX);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_career_matches_stock_defaults() {
        let c = CareerState::new();
        assert_eq!(c.funds, 25_000.0);
        assert_eq!(c.reputation, 0.0);
        assert_eq!(c.funds_gain_mult, 1.0);
        assert_eq!(c.funds_loss_mult, 1.0);
        assert_eq!(c.rep_gain_mult, 1.0);
        assert_eq!(c.rep_loss_mult, 1.0);
    }

    #[test]
    fn funds_earn_and_spend_with_multipliers_and_floor() {
        let mut c = CareerState::new();
        c.earn_funds(1000.0);
        assert_eq!(c.funds, 26_000.0);
        assert!(c.spend_funds(6000.0));
        assert_eq!(c.funds, 20_000.0);
        // Cannot overspend.
        assert!(!c.spend_funds(25_000.0));
        assert_eq!(c.funds, 20_000.0, "refused purchases spend nothing");
        // Loss multiplier scales the cost.
        c.funds_loss_mult = 2.0;
        assert!(!c.spend_funds(11_000.0)); // needs 22 000, has 20 000
        assert!(c.spend_funds(10_000.0)); // needs 20 000 exactly
        assert_eq!(c.funds, 0.0);
        // Gain multiplier + zero floor.
        c.funds_gain_mult = 0.5;
        c.earn_funds(-100.0); // negative "earn" still floors at 0
        assert_eq!(c.funds, 0.0);
    }

    #[test]
    fn reputation_clamps_and_scales() {
        let mut c = CareerState::new();
        c.change_reputation(500.0);
        assert_eq!(c.reputation, 500.0);
        c.change_reputation(-200.0);
        assert_eq!(c.reputation, 300.0);
        // Clamp at both ends.
        c.reputation = 990.0;
        c.change_reputation(50.0);
        assert_eq!(c.reputation, REP_MAX);
        c.reputation = -990.0;
        c.change_reputation(-50.0);
        assert_eq!(c.reputation, REP_MIN);
        // Gain/loss multipliers apply separately.
        c.reputation = 0.0;
        c.rep_gain_mult = 2.0;
        c.rep_loss_mult = 0.5;
        c.change_reputation(100.0);
        assert_eq!(c.reputation, 200.0);
        c.change_reputation(-100.0);
        assert_eq!(c.reputation, 150.0);
    }
}
