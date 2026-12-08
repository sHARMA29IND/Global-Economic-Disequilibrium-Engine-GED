use accounting::{
    Ledger, ACCOUNTS_PAYABLE, ACCOUNTS_RECEIVABLE, CASH, EQUITY, EXPENSES_MATERIALS, INVENTORY,
    REVENUE,
};
use agent_behaviour::decide_purchase;
use agent_core::{AgentPool, CompanyAgent, HouseholdAgent};
use clap::{Parser, Subcommand};
use companies::{compare_price_decision, DecisionComparison};
use households::HouseholdState;
use kernel::{SimClock, SimRng, TimeResolution};
use markets::{Bid, GoodsMarket, Offer};
use std::error::Error;
use std::time::Instant;
use transactions::{
    settle_payroll_between, settle_purchase_between, settle_supplier_payment_between, Transaction,
};

#[derive(Parser)]
#[command(name = "ers", about = "Economic Reality Simulator CLI")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Create a world with N agents
    World {
        #[command(subcommand)]
        sub: WorldCommands,
    },
    /// Run a simulation
    Simulate {
        #[arg(long, default_value_t = 12)]
        months: u32,
        #[arg(long, default_value_t = 42)]
        seed: u64,
        #[arg(long, default_value_t = 1000)]
        agents: u64,
    },
    /// Compare a company's baseline with a price change under paired demand scenarios
    Compare {
        #[arg(long, default_value_t = 12)]
        months: u32,
        #[arg(long, default_value_t = 1000)]
        runs: u32,
        #[arg(long, default_value_t = 42)]
        seed: u64,
        #[arg(long, default_value_t = 10.0)]
        price_change_percent: f64,
        #[arg(long, default_value_t = 1.0)]
        demand_elasticity: f64,
        #[arg(long, default_value_t = 0.02)]
        inflation: f64,
    },
    /// Benchmark agent throughput
    Benchmark {
        #[arg(long, default_value_t = 100_000)]
        agents: u64,
    },
}

#[derive(Subcommand)]
enum WorldCommands {
    Create {
        #[arg(long, default_value_t = 1000)]
        agents: u64,
        #[arg(long, default_value_t = 42)]
        seed: u64,
    },
}

fn main() -> Result<(), Box<dyn Error>> {
    let cli = Cli::parse();
    match cli.command {
        Commands::World { sub } => match sub {
            WorldCommands::Create { agents, seed } => cmd_world_create(agents, seed),
        },
        Commands::Simulate {
            months,
            seed,
            agents,
        } => {
            let report = run_simulation(months, seed, agents)?;
            print_report(&report);
        }
        Commands::Compare {
            months,
            runs,
            seed,
            price_change_percent,
            demand_elasticity,
            inflation,
        } => {
            let report = compare_price_decision(
                &CompanyAgent::new(1, 1, 1, 100_000, 20_000),
                months,
                runs,
                seed,
                price_change_percent,
                demand_elasticity,
                inflation,
            )?;
            print_comparison(&report);
        }
        Commands::Benchmark { agents } => cmd_benchmark(agents),
    }
    Ok(())
}

fn cmd_world_create(n: u64, seed: u64) {
    let mut rng = SimRng::new(seed);
    let mut pool: AgentPool<HouseholdAgent> = AgentPool::new();
    for i in 0..n {
        let income = 3000 + (rng.next_u64() % 7000) as i32;
        let expenses = 2000 + (rng.next_u64() % 3000) as i32;
        pool.spawn(HouseholdAgent::new(
            i,
            (i % 10) as u16,
            income,
            expenses,
            rng.next_u64(),
        ));
    }
    println!("World created: {} agents, seed={}", pool.count(), seed);
    if let Some(a) = pool.get(0) {
        println!(
            "  Agent 0: id={}, cash={}, income={}/mo",
            a.id, a.cash, a.monthly_income
        );
    }
}

const GOOD_ID: u64 = 1;
const UNIT_ASK_PRICE: i64 = 100;
const UNIT_BID_PRICE: i64 = 200;
const UNIT_COST: i64 = 50;

struct HouseholdParticipant {
    agent: HouseholdAgent,
    ledger: Ledger,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SimulationReport {
    agents: u64,
    households: u64,
    months: u32,
    seed: u64,
    payroll_transactions: u64,
    supplier_payment_transactions: u64,
    purchase_transactions: u64,
    goods_exchanged: u64,
    total_purchase_value: i64,
    min_cash: i64,
    p25_cash: i64,
    median_cash: i64,
    p75_cash: i64,
    max_cash: i64,
}

fn simulation_error(message: impl Into<String>) -> Box<dyn Error> {
    Box::new(std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        message.into(),
    ))
}

fn run_simulation(months: u32, seed: u64, agents: u64) -> Result<SimulationReport, Box<dyn Error>> {
    if agents < 4 {
        return Err(simulation_error(
            "simulation requires at least one household, an employer, a seller, and a supplier",
        ));
    }

    let household_count = agents - 3;
    let household_count_u32 = u32::try_from(household_count)
        .map_err(|_| simulation_error("household count exceeds market quantity capacity"))?;
    let household_capacity = usize::try_from(household_count)
        .map_err(|_| simulation_error("household count exceeds platform capacity"))?;
    let employer_id = household_count;
    let seller_id = household_count + 1;
    let supplier_id = household_count + 2;
    let mut rng = SimRng::new(seed);
    let mut households = Vec::with_capacity(household_capacity);
    let mut monthly_payroll = 0_i64;
    let mut initial_household_cash = 0_i64;

    for id in 0..household_count {
        let income = 3_000 + (rng.next_u64() % 7_000) as i32;
        let expenses = 2_000 + (rng.next_u64() % 3_000) as i32;
        let agent = HouseholdAgent::new(id, (id % 10) as u16, income, expenses, rng.next_u64());
        let mut ledger = Ledger::new();
        ledger.post(0, CASH, EQUITY, agent.cash, "initial household capital")?;
        monthly_payroll = monthly_payroll
            .checked_add(i64::from(income))
            .ok_or_else(|| simulation_error("monthly payroll overflow"))?;
        initial_household_cash = initial_household_cash
            .checked_add(agent.cash)
            .ok_or_else(|| simulation_error("initial household cash overflow"))?;
        households.push(HouseholdParticipant { agent, ledger });
    }

    let employer_budget = monthly_payroll
        .checked_mul(i64::from(months))
        .ok_or_else(|| simulation_error("employer payroll budget overflow"))?;
    let mut employer_agent = CompanyAgent::new(employer_id, 0, 0, 0, 0);
    employer_agent.cash = employer_budget;
    let mut employer_ledger = Ledger::new();
    if employer_budget > 0 {
        employer_ledger.post(0, CASH, EQUITY, employer_budget, "initial payroll funding")?;
    }

    let inventory_units = household_count
        .checked_mul(u64::from(months))
        .ok_or_else(|| simulation_error("initial inventory quantity overflow"))?;
    let inventory_value = i64::try_from(inventory_units)
        .ok()
        .and_then(|units| units.checked_mul(UNIT_COST))
        .ok_or_else(|| simulation_error("initial inventory value overflow"))?;
    let mut seller_agent = CompanyAgent::new(seller_id, 1, 0, 0, 0);
    seller_agent.inventory = i64::try_from(inventory_units)
        .map_err(|_| simulation_error("initial inventory exceeds company capacity"))?;
    let mut seller_ledger = Ledger::new();
    let mut supplier_agent = CompanyAgent::new(supplier_id, 2, 0, 0, 0);
    supplier_agent.inventory = seller_agent.inventory;
    let mut supplier_ledger = Ledger::new();
    let mut supplier_payment_transactions = 0;
    if inventory_value > 0 {
        seller_ledger.post(
            0,
            CASH,
            EQUITY,
            inventory_value,
            "initial supplier-payment funding",
        )?;
        seller_ledger.post(
            0,
            INVENTORY,
            ACCOUNTS_PAYABLE,
            inventory_value,
            "inventory received from supplier",
        )?;
        supplier_ledger.post(
            0,
            INVENTORY,
            EQUITY,
            inventory_value,
            "supplier opening inventory",
        )?;
        supplier_ledger.post(
            0,
            ACCOUNTS_RECEIVABLE,
            REVENUE,
            inventory_value,
            "supplier invoice",
        )?;
        supplier_ledger.post(
            0,
            EXPENSES_MATERIALS,
            INVENTORY,
            inventory_value,
            "supplier cost of goods sold",
        )?;
        supplier_agent.inventory = 0;
        let supplier_payment = Transaction::SupplierPayment {
            buyer: seller_id,
            supplier: supplier_id,
            amount: inventory_value,
            delay_ticks: 0,
        };
        settle_supplier_payment_between(
            &supplier_payment,
            &mut seller_ledger,
            &mut supplier_ledger,
            &SimClock::new(TimeResolution::Monthly),
        )?;
        supplier_payment_transactions = 1;
    }
    seller_agent.cash = seller_ledger.balance(CASH).unwrap_or(0);
    supplier_agent.cash = supplier_ledger.balance(CASH).unwrap_or(0);

    let mut clock = SimClock::new(TimeResolution::Monthly);
    let mut payroll_transactions = 0_u64;
    let mut purchase_transactions = 0_u64;
    let mut goods_exchanged = 0_u64;
    let mut total_purchase_value = 0_i64;

    for _ in 0..months {
        clock.advance(1);
        for household in &mut households {
            let transaction = Transaction::Payroll {
                employer: employer_id,
                employee: household.agent.id,
                amount: i64::from(household.agent.monthly_income),
            };
            settle_payroll_between(
                &transaction,
                &mut employer_ledger,
                &mut household.ledger,
                &clock,
            )?;
            household.agent.cash = household.ledger.balance(CASH).unwrap_or(0);
            payroll_transactions += 1;
        }
        employer_agent.cash = employer_ledger.balance(CASH).unwrap_or(0);

        let mut market = GoodsMarket::new();
        let offered_units = seller_agent.inventory.min(i64::from(household_count_u32));
        if offered_units > 0 {
            market.add_offer(Offer {
                seller_id,
                good_id: GOOD_ID,
                quantity: u32::try_from(offered_units)
                    .map_err(|_| simulation_error("offer quantity exceeds market capacity"))?,
                ask_price: UNIT_ASK_PRICE,
            });
        }
        for household in &households {
            if household.ledger.balance(CASH).unwrap_or(0) >= UNIT_BID_PRICE
                && decide_purchase(
                    &household.agent,
                    UNIT_ASK_PRICE as f32,
                    UNIT_ASK_PRICE as f32,
                    &mut rng,
                )
            {
                market.add_bid(Bid {
                    buyer_id: household.agent.id,
                    good_id: GOOD_ID,
                    quantity: 1,
                    max_price: UNIT_BID_PRICE,
                });
            }
        }

        for trade in market.clear(&mut rng).trades {
            if trade.seller_id != seller_id || trade.good_id != GOOD_ID {
                return Err(simulation_error(
                    "market produced an unexpected counterparty or good",
                ));
            }
            let buyer_index = usize::try_from(trade.buyer_id)
                .map_err(|_| simulation_error("market returned an invalid buyer id"))?;
            let household = households
                .get_mut(buyer_index)
                .ok_or_else(|| simulation_error("market returned an unknown buyer"))?;
            let transaction = Transaction::Purchase {
                buyer: trade.buyer_id,
                seller: trade.seller_id,
                good_id: trade.good_id,
                quantity: trade.quantity,
                unit_price: trade.cleared_price,
            };
            let receipt = settle_purchase_between(
                &transaction,
                &mut household.ledger,
                &mut seller_ledger,
                &clock,
                UNIT_COST,
            )?;
            seller_agent.inventory = seller_agent
                .inventory
                .checked_sub(i64::from(trade.quantity))
                .ok_or_else(|| simulation_error("seller inventory underflow"))?;
            household.agent.cash = household.ledger.balance(CASH).unwrap_or(0);
            seller_agent.cash = seller_ledger.balance(CASH).unwrap_or(0);
            purchase_transactions += 1;
            goods_exchanged = goods_exchanged
                .checked_add(u64::from(trade.quantity))
                .ok_or_else(|| simulation_error("goods-exchanged counter overflow"))?;
            total_purchase_value = total_purchase_value
                .checked_add(receipt.amount)
                .ok_or_else(|| simulation_error("purchase value overflow"))?;
        }
    }

    let mut final_cash = Vec::with_capacity(households.len());
    let mut total_cash = employer_ledger.balance(CASH).unwrap_or(0);
    for household in &households {
        household.ledger.check_invariant()?;
        let cash = household.ledger.balance(CASH).unwrap_or(0);
        if cash < 0 || cash != household.agent.cash {
            return Err(simulation_error("household cash invariant failed"));
        }
        total_cash = total_cash
            .checked_add(cash)
            .ok_or_else(|| simulation_error("final cash total overflow"))?;
        final_cash.push(cash);
    }
    employer_ledger.check_invariant()?;
    seller_ledger.check_invariant()?;
    supplier_ledger.check_invariant()?;
    if employer_agent.cash < 0
        || employer_agent.cash != employer_ledger.balance(CASH).unwrap_or(0)
        || seller_agent.cash < 0
        || seller_agent.cash != seller_ledger.balance(CASH).unwrap_or(0)
        || supplier_agent.cash < 0
        || supplier_agent.cash != supplier_ledger.balance(CASH).unwrap_or(0)
    {
        return Err(simulation_error("institution cash invariant failed"));
    }
    total_cash = total_cash
        .checked_add(seller_agent.cash)
        .ok_or_else(|| simulation_error("final cash total overflow"))?;
    total_cash = total_cash
        .checked_add(supplier_agent.cash)
        .ok_or_else(|| simulation_error("final cash total overflow"))?;
    let initial_cash = initial_household_cash
        .checked_add(employer_budget)
        .and_then(|cash| cash.checked_add(inventory_value))
        .ok_or_else(|| simulation_error("initial cash total overflow"))?;
    if total_cash != initial_cash {
        return Err(simulation_error("cash stock-flow conservation failed"));
    }
    let expected_inventory_value = seller_agent
        .inventory
        .checked_mul(UNIT_COST)
        .ok_or_else(|| simulation_error("remaining inventory value overflow"))?;
    if seller_ledger.balance(INVENTORY).unwrap_or(0) != expected_inventory_value {
        return Err(simulation_error(
            "seller inventory ledger reconciliation failed",
        ));
    }
    if supplier_agent.inventory != 0 || supplier_ledger.balance(INVENTORY).unwrap_or(0) != 0 {
        return Err(simulation_error(
            "supplier inventory transfer did not reconcile",
        ));
    }

    final_cash.sort_unstable();
    let len = final_cash.len();
    Ok(SimulationReport {
        agents,
        households: household_count,
        months,
        seed,
        payroll_transactions,
        supplier_payment_transactions,
        purchase_transactions,
        goods_exchanged,
        total_purchase_value,
        min_cash: final_cash[0],
        p25_cash: final_cash[len / 4],
        median_cash: final_cash[len / 2],
        p75_cash: final_cash[3 * len / 4],
        max_cash: final_cash[len - 1],
    })
}

fn print_report(report: &SimulationReport) {
    println!(
        "Simulation complete: {} agents ({} households + 3 companies), {} months, seed={}",
        report.agents, report.households, report.months, report.seed
    );
    println!(
        "Settlements: {} payrolls, {} supplier payments, {} purchases, {} goods exchanged, value={}",
        report.payroll_transactions,
        report.supplier_payment_transactions,
        report.purchase_transactions,
        report.goods_exchanged,
        report.total_purchase_value
    );
    println!("Ledger invariants: passed for every settlement and final ledger");
    println!("Cash conservation: passed; cash balances and inventory reconcile");
    println!("Final household cash distribution:");
    println!(
        "  min={} p25={} median={} p75={} max={}",
        report.min_cash, report.p25_cash, report.median_cash, report.p75_cash, report.max_cash
    );
}

fn print_comparison(report: &DecisionComparison) {
    println!(
        "Company decision comparison: runs={}, months={}, seed={}",
        report.runs, report.months, report.seed
    );
    println!(
        "Alternative: price {:+.1}%, demand elasticity {:.2}, inflation {:.2}%",
        report.price_change_percent,
        report.demand_elasticity,
        report.inflation * 100.0
    );
    println!(
        "Baseline:   revenue={:.2}, costs={:.2}, profit={:.2}, ending cash={:.2}, insolvency={:.2}%",
        report.baseline.average_revenue,
        report.baseline.average_costs,
        report.baseline.average_net_profit,
        report.baseline.average_ending_cash,
        report.baseline.insolvency_rate * 100.0
    );
    println!(
        "Alternative: revenue={:.2}, costs={:.2}, profit={:.2}, ending cash={:.2}, insolvency={:.2}%",
        report.alternative.average_revenue,
        report.alternative.average_costs,
        report.alternative.average_net_profit,
        report.alternative.average_ending_cash,
        report.alternative.insolvency_rate * 100.0
    );
    println!(
        "Paired deltas: revenue={:+.2}, costs={:+.2}, profit={:+.2}, ending cash={:+.2}, insolvency={:+.2} percentage points",
        report.average_revenue_delta,
        report.average_cost_delta,
        report.average_profit_delta,
        report.average_cash_delta,
        report.insolvency_rate_delta * 100.0
    );
}

fn cmd_benchmark(n: u64) {
    let mut rng = SimRng::new(99);
    let mut states: Vec<HouseholdState> = (0..n)
        .map(|i| {
            let income = 4000 + (rng.next_u64() % 5000) as i32;
            let expenses = 2500 + (rng.next_u64() % 2500) as i32;
            HouseholdState::new(HouseholdAgent::new(
                i,
                (i % 8) as u16,
                income,
                expenses,
                rng.next_u64(),
            ))
        })
        .collect();

    let start = Instant::now();
    for _ in 0..12 {
        for state in states.iter_mut() {
            state.step_month(1.0, 0.0, &mut rng);
        }
    }
    let elapsed = start.elapsed();
    let total_steps = n * 12;
    let per_sec = total_steps as f64 / elapsed.as_secs_f64();
    println!(
        "Benchmark: {} agents × 12 months = {} steps in {:.3}s",
        n,
        total_steps,
        elapsed.as_secs_f64()
    );
    println!("Throughput: {:.0} agent-steps/sec", per_sec);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ten_thousand_agent_economy_is_reproducible_and_balanced() {
        let first = run_simulation(1, 42, 10_000).unwrap();
        let second = run_simulation(1, 42, 10_000).unwrap();

        assert_eq!(first, second);
        assert_eq!(first.agents, 10_000);
        assert_eq!(first.seed, 42);
        assert_eq!(first.payroll_transactions, first.households);
        assert!(first.purchase_transactions > 0);
        assert_eq!(first.goods_exchanged, first.purchase_transactions);
    }
}
