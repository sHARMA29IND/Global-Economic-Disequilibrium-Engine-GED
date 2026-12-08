use accounting::{
    Ledger, ACCOUNTS_PAYABLE, ACCOUNTS_RECEIVABLE, BANK_DEBT, BANK_LOANS_RECEIVABLE, CASH, EQUITY,
    WAGES_PAYABLE,
};
use agent_core::CompanyAgent;
use kernel::{SimClock, SimRng, TimeResolution};
use thiserror::Error;
use transactions::{
    accrue_bank_interest_between, accrue_unpaid_payroll_between, draw_bank_credit_between,
    issue_supplier_invoice_between, repay_bank_credit_between, settle_customer_sale_between,
    settle_payroll_between, settle_supplier_payment_between, SupplierInvoice, Transaction, TxError,
};

const COMPANY_ID: u64 = 1;
const SUPPLIER_ID: u64 = 2;
const BANK_ID: u64 = 3;
const CUSTOMER_COHORT_ID: u64 = 4;
const EMPLOYEE_COHORT_ID: u64 = 5;

#[derive(Debug, Clone, Copy)]
pub struct OperatingCompanyConfig {
    pub months: u32,
    pub seed: u64,
    pub opening_cash_rupees: i64,
    pub bank_credit_limit_rupees: i64,
    pub monthly_market_demand_units: u32,
    pub monthly_production_capacity_units: u32,
    pub unit_price_rupees: i64,
    pub competitor_price_rupees: i64,
    pub price_change_percent: f64,
    pub demand_elasticity: f64,
    pub material_cost_per_unit_rupees: i64,
    pub employees: u32,
    pub monthly_wage_per_employee_rupees: i64,
    pub supplier_payment_delay_months: u32,
    pub annual_interest_rate_percent: f64,
    pub minimum_cash_reserve_rupees: i64,
    pub demand_shock_start_month: Option<u32>,
    pub demand_shock_percent: f64,
    pub supplier_cost_shock_start_month: Option<u32>,
    pub supplier_cost_shock_percent: f64,
}

impl Default for OperatingCompanyConfig {
    fn default() -> Self {
        Self {
            months: 36,
            seed: 42,
            opening_cash_rupees: 100_000,
            bank_credit_limit_rupees: 75_000,
            monthly_market_demand_units: 1_000,
            monthly_production_capacity_units: 1_200,
            unit_price_rupees: 100,
            competitor_price_rupees: 100,
            price_change_percent: 0.0,
            demand_elasticity: 1.0,
            material_cost_per_unit_rupees: 30,
            employees: 5,
            monthly_wage_per_employee_rupees: 2_500,
            supplier_payment_delay_months: 1,
            annual_interest_rate_percent: 12.0,
            minimum_cash_reserve_rupees: 10_000,
            demand_shock_start_month: None,
            demand_shock_percent: -30.0,
            supplier_cost_shock_start_month: None,
            supplier_cost_shock_percent: 30.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompanyMonth {
    pub month: u32,
    pub unit_price_rupees: i64,
    pub market_demand_units: u32,
    pub production_units: u32,
    pub sales_revenue_rupees: i64,
    pub material_cost_per_unit_rupees: i64,
    pub material_invoice_rupees: i64,
    pub wages_due_rupees: i64,
    pub wages_paid_rupees: i64,
    pub unpaid_wages_rupees: i64,
    pub supplier_payments_rupees: i64,
    pub bank_credit_drawn_rupees: i64,
    pub bank_principal_repaid_rupees: i64,
    pub interest_accrued_rupees: i64,
    pub cash_end_rupees: i64,
    pub bank_debt_end_rupees: i64,
    pub supplier_payables_end_rupees: i64,
    pub insolvent: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperatingCompanyReport {
    pub seed: u64,
    pub planned_months: u32,
    pub months_completed: u32,
    pub production_capacity_units_per_month: u32,
    pub failure_month: Option<u32>,
    pub total_units_sold: u64,
    pub total_sales_revenue_rupees: i64,
    pub total_material_cost_rupees: i64,
    pub total_wages_rupees: i64,
    pub total_interest_rupees: i64,
    pub net_profit_rupees: i64,
    pub ending_cash_rupees: i64,
    pub ending_bank_debt_rupees: i64,
    pub ending_supplier_payables_rupees: i64,
    pub ending_unpaid_wages_rupees: i64,
    pub cash_conserved: bool,
    pub ledger_invariants_passed: bool,
    pub months: Vec<CompanyMonth>,
}

#[derive(Debug, Error)]
pub enum OperatingError {
    #[error("invalid operating-company configuration: {reason}")]
    InvalidConfig { reason: String },
    #[error("operating-company arithmetic overflow while calculating {0}")]
    ArithmeticOverflow(&'static str),
    #[error("operating-company accounting failure: {0}")]
    Accounting(String),
    #[error("operating-company invariant failed: {0}")]
    Invariant(String),
    #[error(transparent)]
    Transaction(#[from] TxError),
}

struct SupplierInvoiceBalance {
    due_month: u32,
    remaining_rupees: i64,
}

struct CompanyLedgers {
    company: Ledger,
    customers: Ledger,
    employees: Ledger,
    supplier: Ledger,
    bank: Ledger,
}

/// Simulate a capacity-constrained company, its customers, supplier, employees, competitor, and bank.
pub fn simulate_operating_company(
    config: OperatingCompanyConfig,
) -> Result<OperatingCompanyReport, OperatingError> {
    validate_config(config)?;
    let price = to_amount(
        config.unit_price_rupees as f64 * (1.0 + config.price_change_percent / 100.0),
        "company price",
    )?
    .max(1);
    let customer_budget = i64::from(config.monthly_production_capacity_units)
        .checked_mul(i64::from(config.months))
        .and_then(|units| units.checked_mul(price))
        .ok_or(OperatingError::ArithmeticOverflow("customer opening cash"))?;

    let mut ledgers = initialize_ledgers(config, customer_budget)?;
    let mut company_agent = CompanyAgent::new(
        COMPANY_ID,
        1,
        1,
        i64::from(config.monthly_market_demand_units)
            .checked_mul(config.unit_price_rupees)
            .ok_or(OperatingError::ArithmeticOverflow(
                "company baseline revenue",
            ))?,
        i64::from(config.employees)
            .checked_mul(config.monthly_wage_per_employee_rupees)
            .ok_or(OperatingError::ArithmeticOverflow("monthly payroll"))?,
    );
    company_agent.cash = config.opening_cash_rupees;
    company_agent.credit_limit = config.bank_credit_limit_rupees;
    company_agent.employees = config.employees;

    let mut clock = SimClock::new(TimeResolution::Monthly);
    let mut rng = SimRng::new(config.seed);
    let mut invoices = Vec::<SupplierInvoiceBalance>::new();
    let mut monthly_results = Vec::with_capacity(config.months as usize);
    let mut total_units_sold = 0_u64;
    let mut total_sales_revenue = 0_i64;
    let mut total_material_cost = 0_i64;
    let mut total_wages = 0_i64;
    let mut total_interest = 0_i64;
    let mut failure_month = None;

    for month in 1..=config.months {
        clock.advance(1);
        let mut result = CompanyMonth {
            month,
            unit_price_rupees: price,
            market_demand_units: 0,
            production_units: 0,
            sales_revenue_rupees: 0,
            material_cost_per_unit_rupees: 0,
            material_invoice_rupees: 0,
            wages_due_rupees: 0,
            wages_paid_rupees: 0,
            unpaid_wages_rupees: 0,
            supplier_payments_rupees: 0,
            bank_credit_drawn_rupees: 0,
            bank_principal_repaid_rupees: 0,
            interest_accrued_rupees: 0,
            cash_end_rupees: 0,
            bank_debt_end_rupees: 0,
            supplier_payables_end_rupees: 0,
            insolvent: false,
        };

        let wages_due = i64::from(config.employees)
            .checked_mul(config.monthly_wage_per_employee_rupees)
            .ok_or(OperatingError::ArithmeticOverflow("monthly payroll"))?;
        result.wages_due_rupees = wages_due;
        result.bank_credit_drawn_rupees += draw_for_shortfall(
            &mut ledgers,
            wages_due,
            config.bank_credit_limit_rupees,
            &clock,
        )?;
        let available_cash = ledgers.company.balance(CASH).unwrap_or(0);
        let wages_paid = wages_due.min(available_cash);
        if wages_paid > 0 {
            let payroll = Transaction::Payroll {
                employer: COMPANY_ID,
                employee: EMPLOYEE_COHORT_ID,
                amount: wages_paid,
            };
            settle_payroll_between(
                &payroll,
                &mut ledgers.company,
                &mut ledgers.employees,
                &clock,
            )?;
        }
        let unpaid_wages = wages_due - wages_paid;
        if unpaid_wages > 0 {
            accrue_unpaid_payroll_between(
                COMPANY_ID,
                EMPLOYEE_COHORT_ID,
                unpaid_wages,
                &mut ledgers.company,
                &mut ledgers.employees,
                &clock,
            )?;
        }
        result.wages_paid_rupees = wages_paid;
        result.unpaid_wages_rupees = unpaid_wages;
        total_wages = add_money(total_wages, wages_due, "total wages")?;
        if unpaid_wages > 0 {
            result.insolvent = true;
            failure_month = Some(month);
            finish_month(
                &mut result,
                &mut company_agent,
                &ledgers,
                &invoices,
                &mut monthly_results,
            )?;
            break;
        }

        let demand_signal = 0.7 + f64::from(rng.next_f32()) * 0.6;
        let demand_shock = if config
            .demand_shock_start_month
            .is_some_and(|start| month >= start)
        {
            1.0 + config.demand_shock_percent / 100.0
        } else {
            1.0
        };
        let relative_price = config.competitor_price_rupees as f64 / price as f64;
        let raw_demand = f64::from(config.monthly_market_demand_units)
            * demand_signal
            * demand_shock
            * relative_price.powf(config.demand_elasticity);
        if !raw_demand.is_finite() || raw_demand < 0.0 {
            return Err(OperatingError::ArithmeticOverflow("market demand"));
        }
        let demand = raw_demand.round().min(f64::from(u32::MAX)) as u32;
        let produced = demand.min(config.monthly_production_capacity_units);
        result.market_demand_units = demand;
        result.production_units = produced;

        if produced > 0 {
            let sales_value = i64::from(produced)
                .checked_mul(price)
                .ok_or(OperatingError::ArithmeticOverflow("sales revenue"))?;
            let sale = Transaction::Purchase {
                buyer: CUSTOMER_COHORT_ID,
                seller: COMPANY_ID,
                good_id: 1,
                quantity: produced,
                unit_price: price,
            };
            settle_customer_sale_between(
                &sale,
                &mut ledgers.customers,
                &mut ledgers.company,
                &clock,
            )?;
            result.sales_revenue_rupees = sales_value;
            total_sales_revenue =
                add_money(total_sales_revenue, sales_value, "total sales revenue")?;
            total_units_sold = total_units_sold
                .checked_add(u64::from(produced))
                .ok_or(OperatingError::ArithmeticOverflow("total production"))?;

            let material_cost_factor = if config
                .supplier_cost_shock_start_month
                .is_some_and(|start| month >= start)
            {
                1.0 + config.supplier_cost_shock_percent / 100.0
            } else {
                1.0
            };
            let unit_material_cost = to_amount(
                config.material_cost_per_unit_rupees as f64 * material_cost_factor,
                "unit material cost",
            )?
            .max(1);
            result.material_cost_per_unit_rupees = unit_material_cost;
            let invoice_amount = i64::from(produced)
                .checked_mul(unit_material_cost)
                .ok_or(OperatingError::ArithmeticOverflow("supplier invoice"))?;
            let due_month = month
                .checked_add(config.supplier_payment_delay_months)
                .ok_or(OperatingError::ArithmeticOverflow("supplier due month"))?;
            issue_supplier_invoice_between(
                SupplierInvoice {
                    buyer: COMPANY_ID,
                    supplier: SUPPLIER_ID,
                    amount: invoice_amount,
                    due_tick: u64::from(due_month),
                },
                &mut ledgers.company,
                &mut ledgers.supplier,
                &clock,
            )?;
            invoices.push(SupplierInvoiceBalance {
                due_month,
                remaining_rupees: invoice_amount,
            });
            result.material_invoice_rupees = invoice_amount;
            total_material_cost =
                add_money(total_material_cost, invoice_amount, "total material cost")?;
        }

        for invoice in &mut invoices {
            if invoice.due_month > month || invoice.remaining_rupees == 0 {
                continue;
            }
            result.bank_credit_drawn_rupees += draw_for_shortfall(
                &mut ledgers,
                invoice.remaining_rupees,
                config.bank_credit_limit_rupees,
                &clock,
            )?;
            let cash = ledgers.company.balance(CASH).unwrap_or(0);
            let paid = invoice.remaining_rupees.min(cash);
            if paid > 0 {
                let payment = Transaction::SupplierPayment {
                    buyer: COMPANY_ID,
                    supplier: SUPPLIER_ID,
                    amount: paid,
                    delay_ticks: 0,
                };
                settle_supplier_payment_between(
                    &payment,
                    &mut ledgers.company,
                    &mut ledgers.supplier,
                    &clock,
                )?;
                invoice.remaining_rupees -= paid;
                result.supplier_payments_rupees = add_money(
                    result.supplier_payments_rupees,
                    paid,
                    "monthly supplier payments",
                )?;
            }
        }

        if invoices
            .iter()
            .any(|invoice| invoice.due_month <= month && invoice.remaining_rupees > 0)
        {
            result.insolvent = true;
        }

        let company_cash = ledgers.company.balance(CASH).unwrap_or(0);
        let bank_debt = outstanding_debt(&ledgers.company)?;
        let available_for_repayment =
            company_cash.saturating_sub(config.minimum_cash_reserve_rupees);
        let principal_repayment = bank_debt.min(available_for_repayment);
        if principal_repayment > 0 {
            repay_bank_credit_between(
                BANK_ID,
                COMPANY_ID,
                principal_repayment,
                &mut ledgers.bank,
                &mut ledgers.company,
                &clock,
            )?;
            result.bank_principal_repaid_rupees = principal_repayment;
        }

        let debt_after_repayment = outstanding_debt(&ledgers.company)?;
        let interest =
            ((debt_after_repayment as f64) * config.annual_interest_rate_percent / 100.0 / 12.0)
                .round() as i64;
        if interest > 0 {
            accrue_bank_interest_between(
                BANK_ID,
                COMPANY_ID,
                interest,
                &mut ledgers.bank,
                &mut ledgers.company,
                &clock,
            )?;
            result.interest_accrued_rupees = interest;
            total_interest = add_money(total_interest, interest, "total interest")?;
        }
        if outstanding_debt(&ledgers.company)? > config.bank_credit_limit_rupees {
            result.insolvent = true;
        }
        if result.insolvent {
            failure_month = Some(month);
        }
        finish_month(
            &mut result,
            &mut company_agent,
            &ledgers,
            &invoices,
            &mut monthly_results,
        )?;
        if failure_month.is_some() {
            break;
        }
    }

    let final_cash = sum_cash(&ledgers)?;
    let initial_cash = config
        .opening_cash_rupees
        .checked_add(customer_budget)
        .and_then(|cash| cash.checked_add(config.bank_credit_limit_rupees))
        .ok_or(OperatingError::ArithmeticOverflow("initial cash total"))?;
    let cash_conserved = final_cash == initial_cash;
    let ledger_invariants_passed = ledgers
        .company
        .check_invariant()
        .and_then(|_| ledgers.customers.check_invariant())
        .and_then(|_| ledgers.employees.check_invariant())
        .and_then(|_| ledgers.supplier.check_invariant())
        .and_then(|_| ledgers.bank.check_invariant())
        .is_ok();
    if !cash_conserved || !ledger_invariants_passed {
        return Err(OperatingError::Invariant(format!(
            "cash conserved={cash_conserved}; ledger invariants passed={ledger_invariants_passed}"
        )));
    }

    let ending_supplier_payables_rupees =
        positive_liability_balance(&ledgers.company, ACCOUNTS_PAYABLE)?;
    let ending_unpaid_wages_rupees = positive_liability_balance(&ledgers.company, WAGES_PAYABLE)?;
    let total_costs = total_material_cost
        .checked_add(total_wages)
        .and_then(|costs| costs.checked_add(total_interest))
        .ok_or(OperatingError::ArithmeticOverflow("total operating costs"))?;
    let net_profit = total_sales_revenue
        .checked_sub(total_costs)
        .ok_or(OperatingError::ArithmeticOverflow("net profit"))?;
    Ok(OperatingCompanyReport {
        seed: config.seed,
        planned_months: config.months,
        months_completed: monthly_results.len() as u32,
        production_capacity_units_per_month: config.monthly_production_capacity_units,
        failure_month,
        total_units_sold,
        total_sales_revenue_rupees: total_sales_revenue,
        total_material_cost_rupees: total_material_cost,
        total_wages_rupees: total_wages,
        total_interest_rupees: total_interest,
        net_profit_rupees: net_profit,
        ending_cash_rupees: ledgers.company.balance(CASH).unwrap_or(0),
        ending_bank_debt_rupees: outstanding_debt(&ledgers.company)?,
        ending_supplier_payables_rupees,
        ending_unpaid_wages_rupees,
        cash_conserved,
        ledger_invariants_passed,
        months: monthly_results,
    })
}

fn initialize_ledgers(
    config: OperatingCompanyConfig,
    customer_budget: i64,
) -> Result<CompanyLedgers, OperatingError> {
    let mut company = Ledger::new();
    if config.opening_cash_rupees > 0 {
        company
            .post(
                0,
                CASH,
                EQUITY,
                config.opening_cash_rupees,
                "company opening equity",
            )
            .map_err(|error| OperatingError::Accounting(error.to_string()))?;
    }
    let mut customers = Ledger::new();
    customers
        .post(
            0,
            CASH,
            EQUITY,
            customer_budget,
            "household cohort opening budget",
        )
        .map_err(|error| OperatingError::Accounting(error.to_string()))?;
    let employees = Ledger::new();
    let supplier = Ledger::new();
    let mut bank = Ledger::new();
    if config.bank_credit_limit_rupees > 0 {
        bank.post(
            0,
            CASH,
            EQUITY,
            config.bank_credit_limit_rupees,
            "bank working-capital reserve",
        )
        .map_err(|error| OperatingError::Accounting(error.to_string()))?;
    }
    Ok(CompanyLedgers {
        company,
        customers,
        employees,
        supplier,
        bank,
    })
}

fn draw_for_shortfall(
    ledgers: &mut CompanyLedgers,
    required_cash: i64,
    credit_limit: i64,
    clock: &SimClock,
) -> Result<i64, OperatingError> {
    let cash = ledgers.company.balance(CASH).unwrap_or(0);
    let shortfall = required_cash.saturating_sub(cash).max(0);
    if shortfall == 0 {
        return Ok(0);
    }
    let debt = outstanding_debt(&ledgers.company)?;
    let credit_room = credit_limit.saturating_sub(debt).max(0);
    let bank_cash = ledgers.bank.balance(CASH).unwrap_or(0).max(0);
    let draw = shortfall.min(credit_room).min(bank_cash);
    if draw > 0 {
        draw_bank_credit_between(
            BANK_ID,
            COMPANY_ID,
            draw,
            &mut ledgers.bank,
            &mut ledgers.company,
            clock,
        )?;
    }
    Ok(draw)
}

fn finish_month(
    result: &mut CompanyMonth,
    company_agent: &mut CompanyAgent,
    ledgers: &CompanyLedgers,
    invoices: &[SupplierInvoiceBalance],
    monthly_results: &mut Vec<CompanyMonth>,
) -> Result<(), OperatingError> {
    let supplier_invoice_balance = invoices.iter().try_fold(0_i64, |total, invoice| {
        total.checked_add(invoice.remaining_rupees)
    });
    let supplier_invoice_balance = supplier_invoice_balance.ok_or(
        OperatingError::ArithmeticOverflow("supplier invoice reconciliation"),
    )?;
    let supplier_payable = positive_liability_balance(&ledgers.company, ACCOUNTS_PAYABLE)?;
    if supplier_invoice_balance != supplier_payable {
        return Err(OperatingError::Invariant(format!(
            "scheduled supplier invoices total {supplier_invoice_balance}, ledger payable is {supplier_payable}"
        )));
    }
    let supplier_receivable = ledgers.supplier.balance(ACCOUNTS_RECEIVABLE).unwrap_or(0);
    if supplier_invoice_balance != supplier_receivable {
        return Err(OperatingError::Invariant(format!(
            "scheduled supplier invoices total {supplier_invoice_balance}, supplier receivable is {supplier_receivable}"
        )));
    }
    let bank_debt = outstanding_debt(&ledgers.company)?;
    let bank_receivable = ledgers.bank.balance(BANK_LOANS_RECEIVABLE).unwrap_or(0);
    if bank_debt != bank_receivable {
        return Err(OperatingError::Invariant(format!(
            "company bank debt is {bank_debt}, bank receivable is {bank_receivable}"
        )));
    }
    let unpaid_wages = positive_liability_balance(&ledgers.company, WAGES_PAYABLE)?;
    let employee_receivable = ledgers.employees.balance(ACCOUNTS_RECEIVABLE).unwrap_or(0);
    if unpaid_wages != employee_receivable {
        return Err(OperatingError::Invariant(format!(
            "company unpaid wages are {unpaid_wages}, employee receivable is {employee_receivable}"
        )));
    }
    result.cash_end_rupees = ledgers.company.balance(CASH).unwrap_or(0);
    result.bank_debt_end_rupees = outstanding_debt(&ledgers.company)?;
    result.supplier_payables_end_rupees = supplier_payable;
    company_agent.cash = result.cash_end_rupees;
    company_agent.credit_used = result.bank_debt_end_rupees;
    for ledger in [
        &ledgers.company,
        &ledgers.customers,
        &ledgers.employees,
        &ledgers.supplier,
        &ledgers.bank,
    ] {
        ledger
            .check_invariant()
            .map_err(|error| OperatingError::Accounting(error.to_string()))?;
    }
    monthly_results.push(result.clone());
    Ok(())
}

fn positive_liability_balance(ledger: &Ledger, account: &str) -> Result<i64, OperatingError> {
    ledger
        .balance(account)
        .unwrap_or(0)
        .checked_neg()
        .filter(|balance| *balance >= 0)
        .ok_or(OperatingError::Invariant(format!(
            "liability account {account} has an invalid balance"
        )))
}

fn outstanding_debt(company: &Ledger) -> Result<i64, OperatingError> {
    positive_liability_balance(company, BANK_DEBT)
}

fn sum_cash(ledgers: &CompanyLedgers) -> Result<i64, OperatingError> {
    [
        &ledgers.company,
        &ledgers.customers,
        &ledgers.employees,
        &ledgers.supplier,
        &ledgers.bank,
    ]
    .into_iter()
    .try_fold(0_i64, |total, ledger| {
        total.checked_add(ledger.balance(CASH).unwrap_or(0))
    })
    .ok_or(OperatingError::ArithmeticOverflow("cash conservation"))
}

fn add_money(total: i64, amount: i64, context: &'static str) -> Result<i64, OperatingError> {
    total
        .checked_add(amount)
        .ok_or(OperatingError::ArithmeticOverflow(context))
}

fn to_amount(value: f64, context: &'static str) -> Result<i64, OperatingError> {
    if !value.is_finite() || value < 0.0 || value > i64::MAX as f64 {
        return Err(OperatingError::ArithmeticOverflow(context));
    }
    Ok(value.round() as i64)
}

fn validate_config(config: OperatingCompanyConfig) -> Result<(), OperatingError> {
    let fail = |reason: &str| OperatingError::InvalidConfig {
        reason: reason.to_string(),
    };
    if !(1..=120).contains(&config.months) {
        return Err(fail("months must be between 1 and 120"));
    }
    if !(1..=1_000_000).contains(&config.monthly_market_demand_units)
        || !(1..=1_000_000).contains(&config.monthly_production_capacity_units)
    {
        return Err(fail(
            "monthly demand and capacity must be between 1 and 1000000",
        ));
    }
    if !(1..=1_000_000).contains(&config.unit_price_rupees)
        || !(1..=1_000_000).contains(&config.competitor_price_rupees)
        || !(1..=1_000_000).contains(&config.material_cost_per_unit_rupees)
    {
        return Err(fail(
            "company, competitor, and material prices must be between 1 and 1000000",
        ));
    }
    if config.opening_cash_rupees < 0
        || config.opening_cash_rupees > 1_000_000_000_000
        || config.bank_credit_limit_rupees < 0
        || config.bank_credit_limit_rupees > 1_000_000_000_000
        || config.minimum_cash_reserve_rupees < 0
        || config.minimum_cash_reserve_rupees > 1_000_000_000_000
    {
        return Err(fail(
            "cash, credit, and reserve values must be non-negative and bounded",
        ));
    }
    if !(1..=10_000).contains(&config.employees)
        || !(1..=1_000_000).contains(&config.monthly_wage_per_employee_rupees)
    {
        return Err(fail(
            "employee count and monthly wage are outside supported ranges",
        ));
    }
    if !config.price_change_percent.is_finite()
        || !(-50.0..=100.0).contains(&config.price_change_percent)
        || !config.demand_elasticity.is_finite()
        || !(0.0..=5.0).contains(&config.demand_elasticity)
    {
        return Err(fail(
            "price decision or demand elasticity is outside supported ranges",
        ));
    }
    if config.supplier_payment_delay_months > 12 {
        return Err(fail(
            "supplier payment delay must be between 0 and 12 months",
        ));
    }
    if !config.annual_interest_rate_percent.is_finite()
        || !(0.0..=100.0).contains(&config.annual_interest_rate_percent)
    {
        return Err(fail(
            "annual interest rate must be between 0 and 100 percent",
        ));
    }
    if !config.demand_shock_percent.is_finite()
        || !(-100.0..=300.0).contains(&config.demand_shock_percent)
        || !config.supplier_cost_shock_percent.is_finite()
        || !(-99.0..=500.0).contains(&config.supplier_cost_shock_percent)
    {
        return Err(fail(
            "demand or supplier-cost shock is outside supported ranges",
        ));
    }
    for start_month in [
        config.demand_shock_start_month,
        config.supplier_cost_shock_start_month,
    ]
    .into_iter()
    .flatten()
    {
        if !(1..=config.months).contains(&start_month) {
            return Err(fail(
                "shock start month must be inside the simulation horizon",
            ));
        }
    }
    let sale_price = config.unit_price_rupees as f64 * (1.0 + config.price_change_percent / 100.0);
    if !sale_price.is_finite() || sale_price < 1.0 {
        return Err(fail(
            "price decision must produce a positive whole-rupee price",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn baseline_company_operates_for_three_years_with_balanced_accounts() {
        let report = simulate_operating_company(OperatingCompanyConfig::default()).unwrap();

        assert_eq!(report.months_completed, 36);
        assert_eq!(report.months.len(), 36);
        assert_eq!(report.failure_month, None);
        assert!(report.total_units_sold > 0);
        assert!(report.cash_conserved);
        assert!(report.ledger_invariants_passed);
        assert!(report.months.iter().all(|month| !month.insolvent));
    }

    #[test]
    fn company_price_decision_changes_competitive_demand() {
        let config = OperatingCompanyConfig {
            monthly_production_capacity_units: 2_000,
            ..OperatingCompanyConfig::default()
        };
        let baseline = simulate_operating_company(config).unwrap();
        let higher_price = simulate_operating_company(OperatingCompanyConfig {
            price_change_percent: 20.0,
            monthly_production_capacity_units: 2_000,
            ..OperatingCompanyConfig::default()
        })
        .unwrap();
        assert!(higher_price.months[0].production_units < baseline.months[0].production_units);
        assert!(higher_price.months[0].unit_price_rupees > baseline.months[0].unit_price_rupees);
    }

    #[test]
    fn demand_and_supplier_shocks_change_outputs_from_their_start_month() {
        let report = simulate_operating_company(OperatingCompanyConfig {
            months: 12,
            demand_shock_start_month: Some(7),
            demand_shock_percent: -50.0,
            supplier_cost_shock_start_month: Some(7),
            supplier_cost_shock_percent: 50.0,
            ..OperatingCompanyConfig::default()
        })
        .unwrap();

        assert!(report.months[6].production_units < report.months[5].production_units);
        assert!(
            report.months[6].material_cost_per_unit_rupees
                > report.months[5].material_cost_per_unit_rupees
        );
    }

    #[test]
    fn supplier_payment_terms_defer_due_cash_and_leave_scheduled_payable() {
        let report = simulate_operating_company(OperatingCompanyConfig {
            months: 2,
            supplier_payment_delay_months: 2,
            ..OperatingCompanyConfig::default()
        })
        .unwrap();

        assert_eq!(report.months[0].supplier_payments_rupees, 0);
        assert!(report.ending_supplier_payables_rupees > 0);
        assert_eq!(report.failure_month, None);
    }

    #[test]
    fn bank_credit_funds_payroll_and_reports_interest() {
        let report = simulate_operating_company(OperatingCompanyConfig {
            opening_cash_rupees: 0,
            monthly_wage_per_employee_rupees: 10_000,
            employees: 2,
            bank_credit_limit_rupees: 30_000,
            months: 1,
            supplier_payment_delay_months: 1,
            demand_shock_start_month: Some(1),
            demand_shock_percent: -100.0,
            ..OperatingCompanyConfig::default()
        })
        .unwrap();

        assert!(report.months[0].bank_credit_drawn_rupees > 0);
        assert_eq!(report.months[0].wages_paid_rupees, 20_000);
        assert!(report.months[0].interest_accrued_rupees > 0);
        assert!(report.cash_conserved);
        assert!(report.ledger_invariants_passed);
    }

    #[test]
    fn wage_default_is_recorded_as_a_liability_and_failure() {
        let report = simulate_operating_company(OperatingCompanyConfig {
            months: 3,
            opening_cash_rupees: 100,
            bank_credit_limit_rupees: 0,
            monthly_wage_per_employee_rupees: 500,
            employees: 1,
            ..OperatingCompanyConfig::default()
        })
        .unwrap();

        assert_eq!(report.failure_month, Some(1));
        assert_eq!(report.ending_unpaid_wages_rupees, 400);
        assert!(report.cash_conserved);
        assert!(report.ledger_invariants_passed);
    }

    #[test]
    fn repeated_operating_runs_are_reproducible() {
        let first = simulate_operating_company(OperatingCompanyConfig::default()).unwrap();
        let second = simulate_operating_company(OperatingCompanyConfig::default()).unwrap();
        assert_eq!(first, second);
    }
}
