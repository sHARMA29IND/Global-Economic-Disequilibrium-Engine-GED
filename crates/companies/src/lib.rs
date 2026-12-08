use agent_core::CompanyAgent;
use accounting::{Ledger, CASH, REVENUE, EXPENSES_WAGES, EXPENSES_MATERIALS, ACCOUNTS_PAYABLE};
use kernel::SimRng;

pub struct CompanyState {
    pub agent: CompanyAgent,
    pub ledger: Ledger,
}

impl CompanyState {
    pub fn new(agent: CompanyAgent) -> Self {
        let mut ledger = Ledger::new();
        // Seed with initial cash via double-entry
        let initial_cash = agent.cash;
        ledger.post(0, CASH, "EQUITY", initial_cash, "initial equity").unwrap();
        Self { agent, ledger }
    }

    /// Simulate one month of company operations.
    pub fn step_month(&mut self, demand_signal: f32, inflation: f32, rng: &mut SimRng) {
        let tick = rng.next_u64() % 1000;
        let revenue = (self.agent.monthly_revenue as f64 * demand_signal as f64) as i64;
        let variable_cost = (revenue as f64
            * self.agent.variable_cost_ratio as f64
            * (1.0 + inflation as f64)) as i64;
        let fixed_cost = self.agent.monthly_fixed_cost;

        // Record revenue
        self.ledger.post(tick, ACCOUNTS_PAYABLE, REVENUE, revenue, "monthly revenue").ok();
        // Record variable costs
        self.ledger.post(tick, EXPENSES_MATERIALS, ACCOUNTS_PAYABLE, variable_cost, "variable costs").ok();
        // Record fixed costs (wages etc.)
        self.ledger.post(tick, EXPENSES_WAGES, CASH, fixed_cost, "fixed costs").ok();

        // Update cash: revenue in, costs out
        self.agent.cash += revenue - variable_cost - fixed_cost;
    }

    pub fn is_insolvent(&self) -> bool {
        self.agent.cash < 0
    }

    pub fn cash_runway_months(&self) -> f32 {
        if self.agent.monthly_fixed_cost == 0 {
            return f32::INFINITY;
        }
        self.agent.cash as f32 / self.agent.monthly_fixed_cost as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_core::CompanyAgent;
    use kernel::SimRng;

    fn healthy_company() -> CompanyState {
        let agent = CompanyAgent::new(1, 1, 1, 100_000, 20_000);
        CompanyState::new(agent)
    }

    #[test]
    fn healthy_company_over_12_months() {
        let mut company = healthy_company();
        let mut rng = SimRng::new(42);
        for _ in 0..12 {
            company.step_month(1.0, 0.02, &mut rng);
        }
        assert!(!company.is_insolvent(), "healthy company should not be insolvent after 12 months");
        assert!(company.cash_runway_months() > 0.0);
    }

    #[test]
    fn company_becomes_insolvent_under_demand_shock() {
        let mut company = healthy_company();
        let mut rng = SimRng::new(42);
        // Severe demand shock: revenue = 0, costs continue
        for _ in 0..20 {
            company.step_month(0.0, 0.0, &mut rng);
        }
        assert!(company.is_insolvent(), "company under zero-demand shock should become insolvent");
    }
}
