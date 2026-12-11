use accounting::{
    AccountingError, Ledger, LedgerEntry, ACCOUNTS_PAYABLE, CASH, EQUITY, EXPENSES_MATERIALS,
    EXPENSES_WAGES, REVENUE,
};
use agent_core::CompanyAgent;
use kernel::SimRng;
use thiserror::Error;

mod operating;
pub use operating::{
    compare_operating_company_decision, simulate_operating_company, CompanyMonth,
    OperatingCompanyConfig, OperatingCompanyReport, OperatingDecisionComparison, OperatingError,
    OperatingOutcomeSummary,
};

#[derive(Debug, Error)]
pub enum CompanyError {
    #[error("Invalid company scenario: {reason}")]
    InvalidScenario { reason: String },
    #[error("Company cash-flow arithmetic overflow")]
    ArithmeticOverflow,
    #[error(transparent)]
    Accounting(#[from] AccountingError),
}

pub struct CompanyState {
    pub agent: CompanyAgent,
    pub ledger: Ledger,
    cumulative_revenue: i64,
    cumulative_costs: i64,
}

impl CompanyState {
    pub fn new(agent: CompanyAgent) -> Result<Self, CompanyError> {
        validate_company(&agent)?;
        let mut ledger = Ledger::new();
        if agent.cash > 0 {
            ledger.post(0, CASH, EQUITY, agent.cash, "initial equity")?;
        }
        Ok(Self {
            agent,
            ledger,
            cumulative_revenue: 0,
            cumulative_costs: 0,
        })
    }

    pub fn step_month(
        &mut self,
        demand_signal: f32,
        inflation: f32,
        rng: &mut SimRng,
    ) -> Result<(), CompanyError> {
        self.step_month_with_price_decision(
            f64::from(demand_signal),
            f64::from(inflation),
            0.0,
            1.0,
            rng.next_u64(),
        )
    }

    pub fn step_month_with_price_decision(
        &mut self,
        demand_signal: f64,
        inflation: f64,
        price_change_percent: f64,
        demand_elasticity: f64,
        tick: u64,
    ) -> Result<(), CompanyError> {
        validate_company(&self.agent)?;
        validate_decision(
            demand_signal,
            inflation,
            price_change_percent,
            demand_elasticity,
        )?;

        let price_factor = 1.0 + price_change_percent / 100.0;
        let volume_factor = (1.0 - demand_elasticity * price_change_percent / 100.0).max(0.0);
        let inflation_factor = 1.0 + inflation;
        let base_volume = self.agent.monthly_revenue as f64 * demand_signal * volume_factor;
        let revenue = to_amount(base_volume * price_factor)?;
        let variable_cost =
            to_amount(base_volume * f64::from(self.agent.variable_cost_ratio) * inflation_factor)?;
        let fixed_cost = to_amount(self.agent.monthly_fixed_cost as f64 * inflation_factor)?;
        let current_cash = self.ledger.balance(CASH).unwrap_or(0);
        let payable_balance = self.ledger.balance(ACCOUNTS_PAYABLE).unwrap_or(0);
        let outstanding_payables = payable_balance
            .checked_neg()
            .ok_or(CompanyError::ArithmeticOverflow)?;
        if current_cash < 0 || outstanding_payables < 0 {
            return Err(CompanyError::InvalidScenario {
                reason: "company ledger contains a negative asset or payable".to_string(),
            });
        }

        let mut postings = Vec::with_capacity(6);
        if revenue > 0 {
            postings.push(LedgerEntry {
                tick,
                debit_account: CASH.to_string(),
                credit_account: REVENUE.to_string(),
                amount: revenue,
                description: "monthly sales".to_string(),
            });
        }
        let mut available_cash = current_cash
            .checked_add(revenue)
            .ok_or(CompanyError::ArithmeticOverflow)?;
        let payable_repayment = outstanding_payables.min(available_cash);
        if payable_repayment > 0 {
            postings.push(LedgerEntry {
                tick,
                debit_account: ACCOUNTS_PAYABLE.to_string(),
                credit_account: CASH.to_string(),
                amount: payable_repayment,
                description: "repay outstanding payables".to_string(),
            });
            available_cash -= payable_repayment;
        }
        let unpaid_variable_cost = add_expense_postings(
            &mut postings,
            tick,
            EXPENSES_MATERIALS,
            variable_cost,
            "variable costs",
            &mut available_cash,
        )?;
        let unpaid_fixed_cost = add_expense_postings(
            &mut postings,
            tick,
            EXPENSES_WAGES,
            fixed_cost,
            "fixed costs",
            &mut available_cash,
        )?;
        let next_payables = outstanding_payables
            .checked_sub(payable_repayment)
            .and_then(|payables| payables.checked_add(unpaid_variable_cost))
            .and_then(|payables| payables.checked_add(unpaid_fixed_cost))
            .ok_or(CompanyError::ArithmeticOverflow)?;
        let next_cumulative_revenue = self
            .cumulative_revenue
            .checked_add(revenue)
            .ok_or(CompanyError::ArithmeticOverflow)?;
        let next_cumulative_costs = self
            .cumulative_costs
            .checked_add(variable_cost)
            .and_then(|costs| costs.checked_add(fixed_cost))
            .ok_or(CompanyError::ArithmeticOverflow)?;
        self.ledger.post_batch(&postings)?;
        self.cumulative_revenue = next_cumulative_revenue;
        self.cumulative_costs = next_cumulative_costs;
        self.agent.cash = available_cash;
        self.agent.credit_used = next_payables;
        self.ledger.check_invariant()?;
        Ok(())
    }

    pub fn is_insolvent(&self) -> bool {
        (self.agent.cash == 0 && self.agent.credit_used > 0)
            || self.agent.credit_used > self.agent.credit_limit
    }

    pub fn cash_runway_months(&self) -> f32 {
        if self.agent.monthly_fixed_cost == 0 {
            return f32::INFINITY;
        }
        self.agent.cash as f32 / self.agent.monthly_fixed_cost as f32
    }

    fn net_profit(&self) -> Result<i64, CompanyError> {
        self.cumulative_revenue
            .checked_sub(self.cumulative_costs)
            .ok_or(CompanyError::ArithmeticOverflow)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct OutcomeSummary {
    pub average_revenue: f64,
    pub average_costs: f64,
    pub average_net_profit: f64,
    pub average_ending_cash: f64,
    pub insolvency_rate: f64,
    pub minimum_ending_cash: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DecisionComparison {
    pub seed: u64,
    pub runs: u32,
    pub months: u32,
    pub price_change_percent: f64,
    pub demand_elasticity: f64,
    pub inflation: f64,
    pub baseline: OutcomeSummary,
    pub alternative: OutcomeSummary,
    pub average_revenue_delta: f64,
    pub average_cost_delta: f64,
    pub average_profit_delta: f64,
    pub average_cash_delta: f64,
    pub insolvency_rate_delta: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrapCategory {
    Pricing,
    Liquidity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrapSeverity {
    High,
    Critical,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TrapPathPoint {
    pub month: u32,
    pub available_cash: i64,
    pub outstanding_payables: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MitigationTest {
    pub action: String,
    pub prevents_failure: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TrapFinding {
    pub id: String,
    pub category: TrapCategory,
    pub severity: TrapSeverity,
    pub demand_drop_percent: f64,
    pub cost_inflation_percent: f64,
    pub price_change_percent: f64,
    pub failure_month: u32,
    pub minimum_cash: i64,
    pub peak_payables: i64,
    pub baseline_failure_month: Option<u32>,
    pub mitigations: Vec<MitigationTest>,
    pub causal_path: Vec<TrapPathPoint>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TrapDiscoveryReport {
    pub months: u32,
    pub grid_points_per_axis: u32,
    pub scenarios_tested: u64,
    pub failure_scenarios: u64,
    pub findings: Vec<TrapFinding>,
    pub more_findings_available: bool,
}

struct StressScenario {
    demand_drop_percent: f64,
    cost_inflation_percent: f64,
}

struct StressOutcome {
    failure_month: Option<u32>,
    minimum_cash: i64,
    peak_payables: i64,
    causal_path: Vec<TrapPathPoint>,
}

#[derive(Default)]
struct OutcomeAccumulator {
    revenue: i128,
    costs: i128,
    profit: i128,
    ending_cash: i128,
    insolvent_runs: u64,
    minimum_ending_cash: i64,
}

impl OutcomeAccumulator {
    fn add(&mut self, state: &CompanyState, insolvent: bool) -> Result<(), CompanyError> {
        self.revenue += i128::from(state.cumulative_revenue);
        self.costs += i128::from(state.cumulative_costs);
        self.profit += i128::from(state.net_profit()?);
        self.ending_cash += i128::from(state.agent.cash);
        if insolvent {
            self.insolvent_runs += 1;
        }
        self.minimum_ending_cash = self.minimum_ending_cash.min(state.agent.cash);
        Ok(())
    }

    fn summarize(self, runs: u32) -> OutcomeSummary {
        let denominator = f64::from(runs);
        OutcomeSummary {
            average_revenue: self.revenue as f64 / denominator,
            average_costs: self.costs as f64 / denominator,
            average_net_profit: self.profit as f64 / denominator,
            average_ending_cash: self.ending_cash as f64 / denominator,
            insolvency_rate: self.insolvent_runs as f64 / denominator,
            minimum_ending_cash: self.minimum_ending_cash,
        }
    }
}

pub fn compare_price_decision(
    agent: &CompanyAgent,
    months: u32,
    runs: u32,
    seed: u64,
    price_change_percent: f64,
    demand_elasticity: f64,
    inflation: f64,
) -> Result<DecisionComparison, CompanyError> {
    validate_company(agent)?;
    if months == 0 || runs == 0 {
        return Err(CompanyError::InvalidScenario {
            reason: "months and runs must be greater than zero".to_string(),
        });
    }
    validate_decision(1.0, inflation, price_change_percent, demand_elasticity)?;

    let mut baseline = OutcomeAccumulator {
        minimum_ending_cash: i64::MAX,
        ..OutcomeAccumulator::default()
    };
    let mut alternative = OutcomeAccumulator {
        minimum_ending_cash: i64::MAX,
        ..OutcomeAccumulator::default()
    };
    for run in 0..runs {
        let run_seed = seed.wrapping_add(u64::from(run).wrapping_mul(0x9e3779b97f4a7c15));
        let baseline_state =
            simulate_run(agent, months, run_seed, inflation, 0.0, demand_elasticity)?;
        let alternative_state = simulate_run(
            agent,
            months,
            run_seed,
            inflation,
            price_change_percent,
            demand_elasticity,
        )?;
        baseline.add(&baseline_state.0, baseline_state.1)?;
        alternative.add(&alternative_state.0, alternative_state.1)?;
    }

    let baseline = baseline.summarize(runs);
    let alternative = alternative.summarize(runs);
    Ok(DecisionComparison {
        seed,
        runs,
        months,
        price_change_percent,
        demand_elasticity,
        inflation,
        average_revenue_delta: alternative.average_revenue - baseline.average_revenue,
        average_cost_delta: alternative.average_costs - baseline.average_costs,
        average_profit_delta: alternative.average_net_profit - baseline.average_net_profit,
        average_cash_delta: alternative.average_ending_cash - baseline.average_ending_cash,
        insolvency_rate_delta: alternative.insolvency_rate - baseline.insolvency_rate,
        baseline,
        alternative,
    })
}

pub fn discover_company_traps(
    agent: &CompanyAgent,
    months: u32,
    grid_points: u32,
    max_demand_drop_percent: f64,
    max_cost_inflation_percent: f64,
    price_change_percent: f64,
    demand_elasticity: f64,
) -> Result<TrapDiscoveryReport, CompanyError> {
    validate_company(agent)?;
    validate_decision(1.0, 0.0, price_change_percent, demand_elasticity)?;
    if months == 0
        || months > 1_200
        || !(2..=101).contains(&grid_points)
        || !max_demand_drop_percent.is_finite()
        || !(0.0..=100.0).contains(&max_demand_drop_percent)
        || !max_cost_inflation_percent.is_finite()
        || !(0.0..=500.0).contains(&max_cost_inflation_percent)
    {
        return Err(CompanyError::InvalidScenario {
            reason: "trap-search horizon or grid parameters are outside supported ranges"
                .to_string(),
        });
    }
    let work = u64::from(grid_points)
        .checked_mul(u64::from(grid_points))
        .and_then(|points| points.checked_mul(u64::from(months)))
        .ok_or(CompanyError::ArithmeticOverflow)?;
    if work > 2_000_000 {
        return Err(CompanyError::InvalidScenario {
            reason: "trap-search grid is too large; reduce months or grid points".to_string(),
        });
    }

    let divisor = f64::from(grid_points - 1);
    let mut scenarios = Vec::with_capacity((grid_points * grid_points) as usize);
    for demand_step in 0..grid_points {
        let demand_drop_percent = max_demand_drop_percent * f64::from(demand_step) / divisor;
        for inflation_step in 0..grid_points {
            let cost_inflation_percent =
                max_cost_inflation_percent * f64::from(inflation_step) / divisor;
            scenarios.push(StressScenario {
                demand_drop_percent,
                cost_inflation_percent,
            });
        }
    }
    scenarios.sort_by(|left, right| {
        let left_score = left.demand_drop_percent + left.cost_inflation_percent;
        let right_score = right.demand_drop_percent + right.cost_inflation_percent;
        left_score
            .total_cmp(&right_score)
            .then_with(|| {
                left.demand_drop_percent
                    .total_cmp(&right.demand_drop_percent)
            })
            .then_with(|| {
                left.cost_inflation_percent
                    .total_cmp(&right.cost_inflation_percent)
            })
    });

    const MAX_REPORTED_FINDINGS: usize = 5;
    let mut findings = Vec::new();
    let mut failure_scenarios = 0_u64;
    for scenario in &scenarios {
        let demand_signal = 1.0 - scenario.demand_drop_percent / 100.0;
        let inflation = scenario.cost_inflation_percent / 100.0;
        let outcome = run_stress_scenario(
            agent,
            months,
            demand_signal,
            inflation,
            price_change_percent,
            demand_elasticity,
        )?;
        let Some(failure_month) = outcome.failure_month else {
            continue;
        };
        failure_scenarios += 1;
        if findings.len() >= MAX_REPORTED_FINDINGS {
            continue;
        }

        let baseline = run_stress_scenario(
            agent,
            months,
            demand_signal,
            inflation,
            0.0,
            demand_elasticity,
        )?;
        let mut lower_fixed_costs = agent.clone();
        lower_fixed_costs.monthly_fixed_cost =
            (agent.monthly_fixed_cost as f64 * 0.8).round() as i64;
        let lower_cost_outcome = run_stress_scenario(
            &lower_fixed_costs,
            months,
            demand_signal,
            inflation,
            price_change_percent,
            demand_elasticity,
        )?;

        let category = if price_change_percent != 0.0 && baseline.failure_month.is_none() {
            TrapCategory::Pricing
        } else {
            TrapCategory::Liquidity
        };
        let severity = if outcome.peak_payables > agent.credit_limit {
            TrapSeverity::Critical
        } else {
            TrapSeverity::High
        };
        let finding_number = failure_scenarios;
        findings.push(TrapFinding {
            id: format!("ERS-T-{finding_number:05}"),
            category,
            severity,
            demand_drop_percent: scenario.demand_drop_percent,
            cost_inflation_percent: scenario.cost_inflation_percent,
            price_change_percent,
            failure_month,
            minimum_cash: outcome.minimum_cash,
            peak_payables: outcome.peak_payables,
            baseline_failure_month: baseline.failure_month,
            mitigations: vec![
                MitigationTest {
                    action: "Revert to baseline price".to_string(),
                    prevents_failure: baseline.failure_month.is_none(),
                },
                MitigationTest {
                    action: "Reduce fixed costs by 20%".to_string(),
                    prevents_failure: lower_cost_outcome.failure_month.is_none(),
                },
            ],
            causal_path: outcome.causal_path,
        });
    }

    Ok(TrapDiscoveryReport {
        months,
        grid_points_per_axis: grid_points,
        scenarios_tested: scenarios.len() as u64,
        failure_scenarios,
        more_findings_available: failure_scenarios > findings.len() as u64,
        findings,
    })
}

fn simulate_run(
    agent: &CompanyAgent,
    months: u32,
    seed: u64,
    inflation: f64,
    price_change_percent: f64,
    demand_elasticity: f64,
) -> Result<(CompanyState, bool), CompanyError> {
    let mut state = CompanyState::new(agent.clone())?;
    let mut rng = SimRng::new(seed);
    let mut insolvent = false;
    for month in 0..months {
        let demand_signal = 0.7 + f64::from(rng.next_f32()) * 0.6;
        state.step_month_with_price_decision(
            demand_signal,
            inflation,
            price_change_percent,
            demand_elasticity,
            u64::from(month) + 1,
        )?;
        insolvent |= state.is_insolvent();
    }
    Ok((state, insolvent))
}

fn run_stress_scenario(
    agent: &CompanyAgent,
    months: u32,
    demand_signal: f64,
    inflation: f64,
    price_change_percent: f64,
    demand_elasticity: f64,
) -> Result<StressOutcome, CompanyError> {
    let mut state = CompanyState::new(agent.clone())?;
    let mut minimum_cash = agent.cash;
    let mut peak_payables = agent.credit_used;
    let mut causal_path = Vec::new();

    for month in 1..=months {
        state.step_month_with_price_decision(
            demand_signal,
            inflation,
            price_change_percent,
            demand_elasticity,
            u64::from(month),
        )?;
        minimum_cash = minimum_cash.min(state.agent.cash);
        peak_payables = peak_payables.max(state.agent.credit_used);
        causal_path.push(TrapPathPoint {
            month,
            available_cash: state.agent.cash,
            outstanding_payables: state.agent.credit_used,
        });
        if state.is_insolvent() {
            return Ok(StressOutcome {
                failure_month: Some(month),
                minimum_cash,
                peak_payables,
                causal_path,
            });
        }
    }
    Ok(StressOutcome {
        failure_month: None,
        minimum_cash,
        peak_payables,
        causal_path,
    })
}

fn add_expense_postings(
    postings: &mut Vec<LedgerEntry>,
    tick: u64,
    expense_account: &str,
    amount: i64,
    description: &str,
    available_cash: &mut i64,
) -> Result<i64, CompanyError> {
    let paid = amount.min(*available_cash);
    let unpaid = amount - paid;
    if paid > 0 {
        postings.push(LedgerEntry {
            tick,
            debit_account: expense_account.to_string(),
            credit_account: CASH.to_string(),
            amount: paid,
            description: description.to_string(),
        });
    }
    if unpaid > 0 {
        postings.push(LedgerEntry {
            tick,
            debit_account: expense_account.to_string(),
            credit_account: ACCOUNTS_PAYABLE.to_string(),
            amount: unpaid,
            description: description.to_string(),
        });
    }
    *available_cash = available_cash
        .checked_sub(paid)
        .ok_or(CompanyError::ArithmeticOverflow)?;
    Ok(unpaid)
}

fn validate_company(agent: &CompanyAgent) -> Result<(), CompanyError> {
    if agent.cash < 0
        || agent.monthly_revenue < 0
        || agent.monthly_fixed_cost < 0
        || agent.credit_limit < 0
        || !agent.variable_cost_ratio.is_finite()
        || !(0.0..=1.0).contains(&agent.variable_cost_ratio)
    {
        return Err(CompanyError::InvalidScenario {
            reason: "company financial inputs are outside supported ranges".to_string(),
        });
    }
    Ok(())
}

fn validate_decision(
    demand_signal: f64,
    inflation: f64,
    price_change_percent: f64,
    demand_elasticity: f64,
) -> Result<(), CompanyError> {
    if !demand_signal.is_finite()
        || demand_signal < 0.0
        || !inflation.is_finite()
        || inflation <= -1.0
        || !price_change_percent.is_finite()
        || !(-50.0..=100.0).contains(&price_change_percent)
        || !demand_elasticity.is_finite()
        || !(0.0..=5.0).contains(&demand_elasticity)
    {
        return Err(CompanyError::InvalidScenario {
            reason: "demand, inflation, price change, or elasticity is outside supported ranges"
                .to_string(),
        });
    }
    Ok(())
}

fn to_amount(value: f64) -> Result<i64, CompanyError> {
    if !value.is_finite() || value < 0.0 || value >= i64::MAX as f64 {
        return Err(CompanyError::ArithmeticOverflow);
    }
    Ok(value.round() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn healthy_company() -> CompanyState {
        CompanyState::new(CompanyAgent::new(1, 1, 1, 100_000, 20_000)).unwrap()
    }

    #[test]
    fn healthy_company_over_12_months() {
        let mut company = healthy_company();
        let mut rng = SimRng::new(42);
        for _ in 0..12 {
            company.step_month(1.0, 0.02, &mut rng).unwrap();
        }
        assert!(!company.is_insolvent());
        assert!(company.cash_runway_months() > 0.0);
        assert!(company.ledger.check_invariant().is_ok());
        assert_eq!(
            company.agent.cash,
            company.ledger.balance(CASH).unwrap_or(0)
        );
    }

    #[test]
    fn company_becomes_insolvent_under_demand_shock() {
        let mut company = healthy_company();
        let mut rng = SimRng::new(42);
        for _ in 0..20 {
            company.step_month(0.0, 0.0, &mut rng).unwrap();
        }
        assert!(company.is_insolvent());
        assert!(company.ledger.check_invariant().is_ok());
    }

    #[test]
    fn price_decision_comparison_is_paired_and_reproducible() {
        let agent = CompanyAgent::new(1, 1, 1, 100_000, 20_000);
        let first = compare_price_decision(&agent, 12, 100, 42, 10.0, 1.0, 0.02).unwrap();
        let second = compare_price_decision(&agent, 12, 100, 42, 10.0, 1.0, 0.02).unwrap();
        let unchanged = compare_price_decision(&agent, 12, 100, 42, 0.0, 1.0, 0.02).unwrap();

        assert_eq!(first, second);
        assert_eq!(first.runs, 100);
        assert!(first.average_profit_delta > 0.0);
        assert_eq!(unchanged.baseline, unchanged.alternative);
        assert_eq!(unchanged.average_profit_delta, 0.0);
    }

    #[test]
    fn invalid_price_decision_is_rejected() {
        let agent = CompanyAgent::new(1, 1, 1, 100_000, 20_000);
        assert!(compare_price_decision(&agent, 12, 10, 42, 101.0, 1.0, 0.02).is_err());
    }

    #[test]
    fn trap_search_finds_pricing_failure_and_tests_mitigations() {
        let agent = CompanyAgent::new(1, 1, 1, 100_000, 20_000);
        let report = discover_company_traps(&agent, 18, 2, 100.0, 0.0, 50.0, 5.0).unwrap();
        let trap = report.findings.first().unwrap();

        assert_eq!(report.scenarios_tested, 4);
        assert!(report.failure_scenarios > 0);
        assert_eq!(trap.category, TrapCategory::Pricing);
        assert_eq!(trap.demand_drop_percent, 0.0);
        assert_eq!(trap.cost_inflation_percent, 0.0);
        assert!(trap.baseline_failure_month.is_none());
        assert!(trap
            .mitigations
            .iter()
            .any(|mitigation| mitigation.prevents_failure));
        assert_eq!(trap.causal_path.last().unwrap().month, trap.failure_month);
    }
}
