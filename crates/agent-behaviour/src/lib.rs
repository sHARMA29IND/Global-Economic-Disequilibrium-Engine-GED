use agent_core::{CompanyAgent, HouseholdAgent};
use kernel::SimRng;

/// Behaviour parameters for a single agent.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct BehaviourParams {
    pub risk_tolerance: f32,
    pub price_sensitivity: f32,
    pub brand_loyalty: f32,
    pub consumption_propensity: f32,
    pub loss_aversion: f32,
    pub overconfidence: f32,
    pub information_delay_ticks: u32,
}

impl Default for BehaviourParams {
    fn default() -> Self {
        Self {
            risk_tolerance: 0.5,
            price_sensitivity: 0.5,
            brand_loyalty: 0.5,
            consumption_propensity: 0.8,
            loss_aversion: 2.0,
            overconfidence: 0.1,
            information_delay_ticks: 1,
        }
    }
}

/// Returns true if the agent decides to make a purchase.
/// Applies price sensitivity, brand loyalty, and stochastic noise.
pub fn decide_purchase(
    agent: &HouseholdAgent,
    price: f32,
    baseline_price: f32,
    rng: &mut SimRng,
) -> bool {
    let price_ratio = if baseline_price > 0.0 {
        price / baseline_price
    } else {
        1.0
    };
    // Higher price sensitivity → more deterred by price above baseline
    let price_effect = 1.0 - agent.price_sensitivity * (price_ratio - 1.0).max(0.0) * 2.0;
    // Brand loyalty adds a base propensity to buy regardless of price
    let brand_effect = agent.brand_loyalty * 0.3;
    // Consumption propensity is the base willingness
    let base = agent.consumption_propensity;
    // Stochastic noise ∈ [-0.1, 0.1]
    let noise = (rng.next_f32() - 0.5) * 0.2;
    let probability = (base * price_effect + brand_effect + noise).clamp(0.0, 1.0);
    rng.next_f32() < probability
}

/// Returns the production output fraction [0, 1] the company should target.
/// Scales output by capacity utilisation signal.
pub fn decide_production(company: &CompanyAgent, demand_signal: f32, rng: &mut SimRng) -> f32 {
    // Risk-averse companies produce less speculatively
    let risk_dampener = 1.0 - company.risk_profile * 0.3;
    // Noise ∈ [-0.05, 0.05]
    let noise = (rng.next_f32() - 0.5) * 0.1;
    (demand_signal * risk_dampener + noise).clamp(0.0, 1.0)
}
