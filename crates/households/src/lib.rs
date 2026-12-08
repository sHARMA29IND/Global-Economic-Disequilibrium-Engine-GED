use agent_core::HouseholdAgent;
use kernel::SimRng;

pub struct HouseholdState {
    pub agent: HouseholdAgent,
}

impl HouseholdState {
    pub fn new(agent: HouseholdAgent) -> Self {
        Self { agent }
    }

    /// Simulate one month for the household.
    /// cash = cash + monthly_income - monthly_expenses * price_level * (1 + employment_shock * price_sensitivity)
    pub fn step_month(&mut self, price_level: f32, employment_shock: f32, _rng: &mut SimRng) {
        let income = self.agent.monthly_income as i64;
        let base_expenses = self.agent.monthly_expenses as f64;
        let adjusted_expenses = base_expenses
            * price_level as f64
            * (1.0 + employment_shock as f64 * self.agent.price_sensitivity as f64);
        self.agent.cash += income - adjusted_expenses as i64;
    }

    pub fn is_in_distress(&self) -> bool {
        self.agent.cash < self.agent.monthly_expenses as i64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_core::HouseholdAgent;
    use kernel::SimRng;

    fn make_household() -> HouseholdState {
        // income=5000, expenses=3000, starting cash=15000 (income*3)
        let agent = HouseholdAgent::new(1, 1, 5_000, 3_000, 42);
        HouseholdState::new(agent)
    }

    #[test]
    fn household_under_price_shock() {
        let mut h = make_household();
        let mut rng = SimRng::new(1);
        let initial_cash = h.agent.cash;
        // High price level (1.5×) → expenses increase
        h.step_month(1.5, 0.0, &mut rng);
        // expenses = 3000 * 1.5 = 4500, net = 5000 - 4500 = +500
        let expected_cash = initial_cash + 500;
        assert_eq!(h.agent.cash, expected_cash, "price shock should reduce net savings");
    }

    #[test]
    fn household_under_employment_shock() {
        let mut h = make_household();
        let mut rng = SimRng::new(1);
        let initial_cash = h.agent.cash;
        // Employment shock 0.5 with price_sensitivity 0.5 at price_level 1.0
        // expenses = 3000 * 1.0 * (1 + 0.5 * 0.5) = 3000 * 1.25 = 3750
        h.step_month(1.0, 0.5, &mut rng);
        let expected_cash = initial_cash + 5000 - 3750;
        assert_eq!(h.agent.cash, expected_cash, "employment shock should increase expenses");
    }
}
