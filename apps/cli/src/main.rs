use accounting::{
    Ledger, ACCOUNTS_PAYABLE, ACCOUNTS_RECEIVABLE, CASH, EQUITY, EXPENSES_MATERIALS, INVENTORY,
    REVENUE,
};
use agent_behaviour::decide_purchase;
use agent_core::{AgentPool, CompanyAgent, HouseholdAgent};
use clap::{Parser, Subcommand};
use companies::{
    compare_operating_company_decision, compare_price_decision, discover_company_traps,
    simulate_operating_company, DecisionComparison, OperatingCompanyConfig, OperatingCompanyReport,
    OperatingDecisionComparison, TrapDiscoveryReport,
};
use households::{validate_india_hces_2023_24, HouseholdState, IndiaHcesValidationReport};
use industry::{simulate as simulate_industry, SimulationConfig as IndustryConfig};
use kernel::{SimClock, SimRng, TimeResolution};
use markets::{Bid, GoodsMarket, Offer};
use reality::{Outcome, Prediction, PredictionArchive};
use std::error::Error;
use std::fs;
use std::path::PathBuf;
use std::time::Instant;
use transactions::{
    settle_payroll_between, settle_purchase_between, settle_supplier_payment_between, Transaction,
};

mod server;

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
    /// Simulate a capacity-constrained company and its financial counterparties
    Company {
        #[command(subcommand)]
        sub: CompanyCommands,
    },
    /// Search stress scenarios for company failure conditions
    Traps {
        #[command(subcommand)]
        sub: TrapCommands,
    },
    /// Validate a model against published Indian economic statistics
    Validate {
        #[command(subcommand)]
        sub: ValidationCommands,
    },
    /// Simulate an India staple-food market
    Industry {
        #[command(subcommand)]
        sub: IndustryCommands,
    },
    /// Archive predictions and compare model versions against independent outcomes
    Reality {
        #[command(subcommand)]
        sub: RealityCommands,
    },
    /// Benchmark agent throughput
    Benchmark {
        #[arg(long, default_value_t = 100_000)]
        agents: u64,
    },
    /// Start the local-only company simulation dashboard
    Serve {
        #[arg(long, default_value_t = 8787)]
        port: u16,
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

#[derive(Subcommand)]
enum TrapCommands {
    Discover {
        #[arg(long, default_value_t = 36)]
        months: u32,
        #[arg(long, default_value_t = 11)]
        grid_points: u32,
        #[arg(long, default_value_t = 100.0)]
        max_demand_drop_percent: f64,
        #[arg(long, default_value_t = 100.0)]
        max_cost_inflation_percent: f64,
        #[arg(long, default_value_t = 10.0)]
        price_change_percent: f64,
        #[arg(long, default_value_t = 1.0)]
        demand_elasticity: f64,
    },
}

#[derive(Subcommand)]
enum CompanyCommands {
    /// Compare a proposed price decision using paired operating-company Monte Carlo runs
    Compare {
        #[arg(long, default_value_t = 36)]
        months: u32,
        #[arg(long, default_value_t = 250)]
        runs: u32,
        #[arg(long, default_value_t = 42)]
        seed: u64,
        #[arg(long, default_value_t = 10.0, allow_negative_numbers = true)]
        price_change_percent: f64,
        #[arg(long, default_value_t = 1.0)]
        demand_elasticity: f64,
        #[arg(long)]
        demand_shock_start_month: Option<u32>,
        #[arg(long, default_value_t = -30.0, allow_negative_numbers = true)]
        demand_shock_percent: f64,
        #[arg(long)]
        supplier_cost_shock_start_month: Option<u32>,
        #[arg(long, default_value_t = 30.0, allow_negative_numbers = true)]
        supplier_cost_shock_percent: f64,
    },
    /// Run a multi-year operating-company scenario
    Simulate {
        #[arg(long, default_value_t = 36)]
        months: u32,
        #[arg(long, default_value_t = 42)]
        seed: u64,
        #[arg(long, default_value_t = 100_000)]
        opening_cash: i64,
        #[arg(long, default_value_t = 75_000)]
        credit_limit: i64,
        #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
        price_change_percent: f64,
        #[arg(long, default_value_t = 1)]
        supplier_payment_delay_months: u32,
        #[arg(long)]
        demand_shock_start_month: Option<u32>,
        #[arg(long, default_value_t = -30.0, allow_negative_numbers = true)]
        demand_shock_percent: f64,
        #[arg(long)]
        supplier_cost_shock_start_month: Option<u32>,
        #[arg(long, default_value_t = 30.0, allow_negative_numbers = true)]
        supplier_cost_shock_percent: f64,
    },
}

#[derive(Subcommand)]
enum ValidationCommands {
    /// Validate the India MPCE distribution against MoSPI HCES
    IndiaHces,
}

#[derive(Subcommand)]
enum IndustryCommands {
    /// Run a public-data-calibrated rural/urban rice and wheat model
    IndiaStaples {
        #[arg(long, default_value_t = 12)]
        months: u32,
        #[arg(long, default_value_t = 10_000)]
        people_per_segment: u32,
        #[arg(long, default_value_t = 5)]
        firms_per_market: u32,
        #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
        supply_shock_percent: f64,
        #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
        demand_shock_percent: f64,
        #[arg(long, default_value_t = 1.0)]
        price_elasticity: f64,
    },
    /// Run an illustrative multi-company supply-chain shock scenario
    NetworkDemo {
        #[arg(long, default_value_t = 12)]
        months: u32,
        #[arg(long)]
        shock_start_month: Option<u32>,
        #[arg(long, default_value = "agriculture")]
        shock_sector: String,
        #[arg(long, default_value_t = -40.0, allow_negative_numbers = true)]
        shock_percent: f64,
    },
    /// Run a scenario across the NSE/BSE listed-equity universe using actual EOD quotes
    ListedMarket {
        #[arg(long)]
        universe: PathBuf,
        #[arg(long)]
        quotes: PathBuf,
        #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
        shock_percent: f64,
        #[arg(
            long,
            default_value = "outputs/simulation-runs/listed-market-scenario.json"
        )]
        output: PathBuf,
    },
    /// Apply a final-demand shock through MoSPI's actual India Supply and Use Table network
    IndiaSutShock {
        #[arg(long)]
        coefficients: PathBuf,
        #[arg(long)]
        industry_output: PathBuf,
        /// Exact industry label from the MoSPI table.
        #[arg(long)]
        industry: String,
        #[arg(long, default_value_t = -10.0, allow_negative_numbers = true)]
        shock_percent: f64,
        #[arg(long, default_value = "outputs/simulation-runs/india-sut-shock.json")]
        output: PathBuf,
    },
    /// Stress listed-company statements, exchange prices, and the official SUT network together
    IndiaListedEconomy {
        #[arg(long)]
        universe: PathBuf,
        #[arg(long)]
        quotes: PathBuf,
        #[arg(long)]
        financials: PathBuf,
        /// Optional 2007-present annual revenue and PBT history panel.
        #[arg(long)]
        historical_financials: Option<PathBuf>,
        /// Optional structured public NSE order/contract disclosure panel.
        #[arg(long)]
        contract_disclosures: Option<PathBuf>,
        /// Optional exact-match listed-to-listed public contract graph.
        #[arg(long)]
        contract_network: Option<PathBuf>,
        /// Optional observed NSE company-industry labels from public filings.
        #[arg(long)]
        industry_classifications: Option<PathBuf>,
        /// Targeted demand shock to a listed contract buyer, such as ADANIGREEN.
        #[arg(long)]
        contract_network_buyer_symbol: Option<String>,
        /// Buyer demand shock applied to disclosed order flows only.
        #[arg(long, default_value_t = -20.0, allow_negative_numbers = true)]
        contract_network_buyer_demand_change_percent: f64,
        #[arg(long)]
        coefficients: PathBuf,
        #[arg(long)]
        industry_output: PathBuf,
        #[arg(long)]
        industry: String,
        #[arg(long, default_value_t = -10.0, allow_negative_numbers = true)]
        industry_final_demand_change_percent: f64,
        #[arg(long, default_value_t = -10.0, allow_negative_numbers = true)]
        company_revenue_change_percent: f64,
        #[arg(long, default_value_t = 10.0, allow_negative_numbers = true)]
        company_cost_change_percent: f64,
        /// Caller-selected share of disclosed order execution flow used as revenue.
        #[arg(long, default_value_t = 0.0)]
        public_order_conversion_percent: f64,
        #[arg(long, default_value_t = -10.0, allow_negative_numbers = true)]
        listed_equity_price_change_percent: f64,
        #[arg(
            long,
            default_value = "outputs/simulation-runs/india-listed-economy.json"
        )]
        output: PathBuf,
    },
}

#[derive(Subcommand)]
enum RealityCommands {
    RecordPrediction {
        #[arg(long)]
        archive: PathBuf,
        #[arg(long)]
        target: String,
        #[arg(long)]
        period: String,
        #[arg(long)]
        model_version: String,
        #[arg(long)]
        predicted: f64,
        #[arg(long)]
        interval_lower: Option<f64>,
        #[arg(long)]
        interval_upper: Option<f64>,
    },
    RecordOutcome {
        #[arg(long)]
        archive: PathBuf,
        #[arg(long)]
        target: String,
        #[arg(long)]
        period: String,
        #[arg(long)]
        actual: f64,
        #[arg(long)]
        source: String,
        /// Mark only independently measured holdout outcomes eligible for scoring.
        #[arg(long, default_value_t = false)]
        independent: bool,
    },
    Evaluate {
        #[arg(long)]
        archive: PathBuf,
        #[arg(long)]
        model_version: String,
    },
    Calibrate {
        #[arg(long)]
        archive: PathBuf,
        #[arg(long)]
        model_version: String,
    },
    Promote {
        #[arg(long)]
        archive: PathBuf,
        #[arg(long)]
        candidate: String,
        #[arg(long)]
        incumbent: String,
        #[arg(long, default_value_t = 10)]
        minimum_paired_observations: usize,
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
        Commands::Company { sub } => match sub {
            CompanyCommands::Compare {
                months,
                runs,
                seed,
                price_change_percent,
                demand_elasticity,
                demand_shock_start_month,
                demand_shock_percent,
                supplier_cost_shock_start_month,
                supplier_cost_shock_percent,
            } => {
                let report = compare_operating_company_decision(
                    OperatingCompanyConfig {
                        months,
                        seed,
                        demand_elasticity,
                        demand_shock_start_month,
                        demand_shock_percent,
                        supplier_cost_shock_start_month,
                        supplier_cost_shock_percent,
                        ..OperatingCompanyConfig::default()
                    },
                    runs,
                    price_change_percent,
                )?;
                print_operating_comparison(&report);
            }
            CompanyCommands::Simulate {
                months,
                seed,
                opening_cash,
                credit_limit,
                price_change_percent,
                supplier_payment_delay_months,
                demand_shock_start_month,
                demand_shock_percent,
                supplier_cost_shock_start_month,
                supplier_cost_shock_percent,
            } => {
                let report = simulate_operating_company(OperatingCompanyConfig {
                    months,
                    seed,
                    opening_cash_rupees: opening_cash,
                    bank_credit_limit_rupees: credit_limit,
                    price_change_percent,
                    supplier_payment_delay_months,
                    demand_shock_start_month,
                    demand_shock_percent,
                    supplier_cost_shock_start_month,
                    supplier_cost_shock_percent,
                    ..OperatingCompanyConfig::default()
                })?;
                print_operating_company_report(&report);
            }
        },
        Commands::Traps { sub } => match sub {
            TrapCommands::Discover {
                months,
                grid_points,
                max_demand_drop_percent,
                max_cost_inflation_percent,
                price_change_percent,
                demand_elasticity,
            } => {
                let report = discover_company_traps(
                    &CompanyAgent::new(1, 1, 1, 100_000, 20_000),
                    months,
                    grid_points,
                    max_demand_drop_percent,
                    max_cost_inflation_percent,
                    price_change_percent,
                    demand_elasticity,
                )?;
                print_trap_report(&report);
            }
        },
        Commands::Validate { sub } => match sub {
            ValidationCommands::IndiaHces => {
                let report = validate_india_hces_2023_24();
                print_india_hces_report(&report);
                if !report.passes() {
                    return Err(simulation_error(
                        "India HCES holdout validation exceeded the error tolerance",
                    ));
                }
            }
        },
        Commands::Industry { sub } => match sub {
            IndustryCommands::IndiaStaples {
                months,
                people_per_segment,
                firms_per_market,
                supply_shock_percent,
                demand_shock_percent,
                price_elasticity,
            } => {
                let report = simulate_industry(IndustryConfig {
                    months,
                    people_per_segment,
                    firms_per_market,
                    supply_shock_percent,
                    demand_shock_percent,
                    price_elasticity,
                })?;
                print_industry_report(&report);
            }
            IndustryCommands::NetworkDemo {
                months,
                shock_start_month,
                shock_sector,
                shock_percent,
            } => {
                let sector = match shock_sector.as_str() {
                    "agriculture" => "agriculture",
                    "processing" => "processing",
                    "retail" => "retail",
                    _ => {
                        return Err(simulation_error(
                            "shock sector must be agriculture, processing, or retail",
                        ))
                    }
                };
                let shock = shock_start_month.map(|start_month| industry::network::SectorShock {
                    start_month,
                    sector,
                    capacity_change_percent: shock_percent,
                });
                let config = industry::network::india_staple_chain_demo(months, shock);
                let report = industry::network::simulate_network(&config)?;
                print_industry_network_report(&config, &report);
            }
            IndustryCommands::ListedMarket {
                universe,
                quotes,
                shock_percent,
                output,
            } => {
                let market = economic_data::load_listed_market_data(&universe, &quotes)?;
                let report = industry::listed_market::simulate_listed_market(
                    &market,
                    industry::listed_market::ListedMarketScenario {
                        uniform_price_shock_percent: shock_percent,
                    },
                )?;
                if let Some(parent) = output.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::write(&output, serde_json::to_vec_pretty(&report)?)?;
                println!(
                    "Listed-market scenario for {}: securities={}, quote observations={}, no-quote listings={}, turnover=₹{:.2} crore, weighted actual return={}, weighted scenario return={}, shock={:.2}%",
                    report.snapshot_date,
                    report.listed_security_count,
                    report.quote_observation_count,
                    report.securities_without_quote_on_snapshot_date,
                    report.total_observed_turnover_paise as f64 / 100.0 / 10_000_000.0,
                    report.turnover_weighted_actual_return_percent.map_or_else(|| "unavailable".into(), |v| format!("{v:.3}%")),
                    report.turnover_weighted_scenario_return_percent.map_or_else(|| "unavailable".into(), |v| format!("{v:.3}%")),
                    report.shock_percent,
                );
                println!("Per-security scenario output: {}", output.display());
            }
            IndustryCommands::IndiaSutShock {
                coefficients,
                industry_output,
                industry,
                shock_percent,
                output,
            } => {
                let table =
                    economic_data::load_india_supply_use_table(coefficients, industry_output)?;
                let report = industry::io::simulate_input_output_shock(
                    &table,
                    industry::io::InputOutputShock {
                        industry,
                        final_demand_change_percent: shock_percent,
                    },
                )?;
                if let Some(parent) = output.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::write(&output, serde_json::to_vec_pretty(&report)?)?;
                println!(
                    "MoSPI {} input-output scenario: {} industries, {} coefficients used; final demand in {:?} changed {:+.1}%; total gross output change ₹{:.2} crore ({:+.3}%).",
                    report.reference_year,
                    report.industry_count,
                    report.coefficients_used,
                    report.shock_industry,
                    report.final_demand_change_percent,
                    report.total_output_change_crore,
                    report.total_output_change_percent,
                );
                println!("Sector impacts: {}", output.display());
            }
            IndustryCommands::IndiaListedEconomy {
                universe,
                quotes,
                financials,
                historical_financials,
                contract_disclosures,
                contract_network,
                industry_classifications,
                contract_network_buyer_symbol,
                contract_network_buyer_demand_change_percent,
                coefficients,
                industry_output,
                industry,
                industry_final_demand_change_percent,
                company_revenue_change_percent,
                company_cost_change_percent,
                public_order_conversion_percent,
                listed_equity_price_change_percent,
                output,
            } => {
                let market = economic_data::load_listed_market_data(universe, quotes)?;
                let company_panel = economic_data::load_listed_company_financials(financials)?;
                let history_panel = historical_financials
                    .map(economic_data::load_listed_company_annual_history)
                    .transpose()?;
                let contract_panel = contract_disclosures
                    .map(economic_data::load_listed_company_contracts)
                    .transpose()?;
                let contract_network_panel = contract_network
                    .map(economic_data::load_listed_company_contract_network)
                    .transpose()?;
                let industry_panel = industry_classifications
                    .map(economic_data::load_listed_company_industries)
                    .transpose()?;
                let table =
                    economic_data::load_india_supply_use_table(coefficients, industry_output)?;
                let report = industry::listed_economy::simulate_listed_economy(
                    &market,
                    &company_panel,
                    history_panel.as_ref(),
                    contract_panel.as_ref(),
                    contract_network_panel.as_ref(),
                    industry_panel.as_ref(),
                    &table,
                    industry::listed_economy::ListedEconomyScenario {
                        industry,
                        industry_final_demand_change_percent,
                        company_revenue_change_percent,
                        company_cost_change_percent,
                        public_order_conversion_percent,
                        contract_network_buyer_symbol,
                        contract_network_buyer_demand_change_percent,
                        listed_equity_price_change_percent,
                    },
                )?;
                if let Some(parent) = output.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::write(&output, serde_json::to_vec_pretty(&report)?)?;
                println!(
                    "India economy stress run: SUT {} industries, listed securities {}, quotes {}, company filings {} (P&L-complete {}); sector output changed ₹{:.2} crore ({:+.3}%), listed-equity shock {:+.2}%, order conversion {:+.1}%, company panel output {}.",
                    report.reference_year,
                    report.listed_market.listed_security_count,
                    report.listed_market.quote_observation_count,
                    report.company_financials.company_record_count,
                    report.company_financials.companies_with_full_pnl_scenario,
                    report.industry_network.total_output_change_crore,
                    report.industry_network.total_output_change_percent,
                    report.listed_equity_price_change_percent,
                    report.public_order_conversion_percent,
                    output.display(),
                );
                println!(
                    "Coverage: market securities without quote {}, company revenue {}, expenses {}, PBT {}; annual history {} company-periods, {} revenue-growth observations; public order disclosures {} with disclosed-value-crore={:?}. All reported values and source filing URLs are in the JSON output.",
                    report.listed_market.securities_without_quote_on_snapshot_date,
                    report.company_financials.revenue_record_count,
                    report.company_financials.expense_record_count,
                    report.company_financials.pbt_record_count,
                    report.company_financials.historical_company_period_count,
                    report.company_financials.historical_revenue_growth_observation_count,
                    report.company_financials.public_order_disclosure_count,
                    report.company_financials.disclosed_public_order_value_crore,
                );
                if let Some(network) = &report.listed_company_contract_network {
                    println!(
                        "Public contract graph: {} exact-match relationships, {} with cross-checked rupee values and stated durations; buyer shock {:?} gives direct supplier-revenue delta {:?} crore.",
                        network.observed_exact_match_relationship_count,
                        network.relationships_with_value_duration_and_non_related_party_status,
                        network.shocked_buyer_symbol,
                        network.direct_supplier_revenue_change_crore,
                    );
                }
                println!(
                    "Observed NSE industry labels: {} of {} company filings; {} industry groups reported in the JSON.",
                    report.company_financials.industry_classified_company_count,
                    report.company_financials.company_record_count,
                    report.company_financials.industry_group_snapshots.len(),
                );
            }
        },
        Commands::Reality { sub } => match sub {
            RealityCommands::RecordPrediction {
                archive,
                target,
                period,
                model_version,
                predicted,
                interval_lower,
                interval_upper,
            } => {
                let mut archive_data = load_archive_or_new(&archive)?;
                archive_data.record_prediction(Prediction {
                    target,
                    period,
                    model_version,
                    predicted,
                    interval_lower,
                    interval_upper,
                })?;
                archive_data.save(&archive)?;
                println!("Prediction recorded in {}", archive.display());
            }
            RealityCommands::RecordOutcome {
                archive,
                target,
                period,
                actual,
                source,
                independent,
            } => {
                let mut archive_data = PredictionArchive::load(&archive)?;
                archive_data.record_outcome(
                    target,
                    period,
                    Outcome {
                        actual,
                        source,
                        independent,
                    },
                )?;
                archive_data.save(&archive)?;
                println!("Outcome recorded in {}", archive.display());
            }
            RealityCommands::Evaluate {
                archive,
                model_version,
            } => {
                let archive_data = PredictionArchive::load(&archive)?;
                let score = archive_data.score(&model_version)?;
                println!(
                    "Model {}: n={}, MAE={:.4}, RMSE={:.4}, interval coverage={}",
                    model_version,
                    score.observations,
                    score.mae,
                    score.rmse,
                    score.interval_coverage.map_or_else(
                        || "unavailable".to_owned(),
                        |value| format!("{:.1}%", value * 100.0)
                    )
                );
            }
            RealityCommands::Calibrate {
                archive,
                model_version,
            } => {
                let archive_data = PredictionArchive::load(&archive)?;
                let fit = archive_data.calibration(&model_version)?;
                println!(
                    "Model {} calibration from n={} independent outcomes: actual = {:.6} + {:.6} × predicted",
                    model_version, fit.observations, fit.intercept, fit.slope
                );
            }
            RealityCommands::Promote {
                archive,
                candidate,
                incumbent,
                minimum_paired_observations,
            } => {
                let mut archive_data = PredictionArchive::load(&archive)?;
                let score = archive_data.promote_if_better(
                    &candidate,
                    &incumbent,
                    minimum_paired_observations,
                )?;
                archive_data.save(&archive)?;
                println!(
                    "Promoted model {} with paired n={} and RMSE={:.4}",
                    candidate, score.observations, score.rmse
                );
            }
        },
        Commands::Benchmark { agents } => cmd_benchmark(agents),
        Commands::Serve { port } => server::run(port)?,
    }
    Ok(())
}

fn load_archive_or_new(path: &std::path::Path) -> Result<PredictionArchive, Box<dyn Error>> {
    if path.exists() {
        Ok(PredictionArchive::load(path)?)
    } else {
        Ok(PredictionArchive::default())
    }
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

fn print_operating_company_report(report: &OperatingCompanyReport) {
    println!(
        "Operating company: {} of {} months, seed={}, production capacity={} units/month",
        report.months_completed,
        report.planned_months,
        report.seed,
        report.production_capacity_units_per_month
    );
    for month in &report.months {
        println!(
            "  month {:>3}: demand={} produced={} price=₹{} sales=₹{} materials=₹{} wages=₹{} supplier-payments=₹{} bank-drawn=₹{} repaid=₹{} interest=₹{} cash=₹{} debt=₹{} payables=₹{}{}",
            month.month,
            month.market_demand_units,
            month.production_units,
            month.unit_price_rupees,
            month.sales_revenue_rupees,
            month.material_invoice_rupees,
            month.wages_due_rupees,
            month.supplier_payments_rupees,
            month.bank_credit_drawn_rupees,
            month.bank_principal_repaid_rupees,
            month.interest_accrued_rupees,
            month.cash_end_rupees,
            month.bank_debt_end_rupees,
            month.supplier_payables_end_rupees,
            if month.insolvent { " DEFAULT" } else { "" }
        );
    }
    let status = report
        .failure_month
        .map(|month| format!("defaulted in month {month}"))
        .unwrap_or_else(|| "operated through planned horizon".to_string());
    println!(
        "Summary: {status}; sold={} units; sales=₹{} material-cost=₹{} wages=₹{} interest=₹{} net-profit=₹{}",
        report.total_units_sold,
        report.total_sales_revenue_rupees,
        report.total_material_cost_rupees,
        report.total_wages_rupees,
        report.total_interest_rupees,
        report.net_profit_rupees
    );
    println!(
        "Closing balances: cash=₹{} bank-debt=₹{} supplier-payables=₹{} unpaid-wages=₹{}",
        report.ending_cash_rupees,
        report.ending_bank_debt_rupees,
        report.ending_supplier_payables_rupees,
        report.ending_unpaid_wages_rupees
    );
    println!(
        "Accounting: ledger invariants {}, cash conservation {}",
        if report.ledger_invariants_passed {
            "passed"
        } else {
            "FAILED"
        },
        if report.cash_conserved {
            "passed"
        } else {
            "FAILED"
        }
    );
}

fn print_operating_comparison(report: &OperatingDecisionComparison) {
    println!(
        "Operating-company paired Monte Carlo: runs={}, months={}, seed={}",
        report.runs, report.months, report.seed
    );
    println!(
        "Alternative: price {:+.1}%; elasticity={:.2}. Strategies share opening customer cash and demand paths by seed.",
        report.price_change_percent,
        report.baseline_config.demand_elasticity
    );
    if report.baseline_config.demand_shock_start_month.is_some()
        || report
            .baseline_config
            .supplier_cost_shock_start_month
            .is_some()
    {
        println!(
            "Shocks: demand start={:?} at {:+.1}%; supplier-cost start={:?} at {:+.1}%",
            report.baseline_config.demand_shock_start_month,
            report.baseline_config.demand_shock_percent,
            report.baseline_config.supplier_cost_shock_start_month,
            report.baseline_config.supplier_cost_shock_percent
        );
    }
    print_operating_outcome("Baseline", &report.baseline);
    print_operating_outcome("Alternative", &report.alternative);
    println!(
        "Paired profit delta: mean={:+.0}, p10={:+.0}, median={:+.0}, p90={:+.0} rupees; alternative higher in {:.1}% of runs",
        report.average_profit_delta_rupees,
        report.p10_profit_delta_rupees,
        report.median_profit_delta_rupees,
        report.p90_profit_delta_rupees,
        report.probability_alternative_profit_is_higher * 100.0
    );
    println!(
        "Failure-rate delta={:+.2} percentage points; average ending-cash delta={:+.0} rupees",
        report.failure_rate_delta * 100.0,
        report.average_ending_cash_delta_rupees
    );
}

fn print_operating_outcome(label: &str, outcome: &companies::OperatingOutcomeSummary) {
    println!(
        "{label}: opening customer cash=₹{:.0}, mean profit=₹{:.0}, p10/median/p90 profit=₹{:.0}/₹{:.0}/₹{:.0}, average units sold={:.0}, ending cash=₹{:.0}, bank debt=₹{:.0}, failure rate={:.2}%",
        outcome.average_customer_opening_cash_rupees,
        outcome.average_net_profit_rupees,
        outcome.p10_net_profit_rupees,
        outcome.median_net_profit_rupees,
        outcome.p90_net_profit_rupees,
        outcome.average_units_sold,
        outcome.average_ending_cash_rupees,
        outcome.average_ending_bank_debt_rupees,
        outcome.failure_rate * 100.0
    );
}

fn print_trap_report(report: &TrapDiscoveryReport) {
    println!(
        "Automated trap search: {} scenarios ({}x{} grid), {} months",
        report.scenarios_tested,
        report.grid_points_per_axis,
        report.grid_points_per_axis,
        report.months
    );
    println!(
        "Failure scenarios: {}. Search counts are not probability estimates.",
        report.failure_scenarios
    );
    if report.findings.is_empty() {
        println!("No failure found in the searched grid; this does not establish safety.");
        return;
    }

    for finding in &report.findings {
        println!(
            "\n{} | {:?} severity | {:?} trap",
            finding.id, finding.severity, finding.category
        );
        println!(
            "Triggers: demand drop={:.1}%, cost inflation=+{:.1}%, price decision={:+.1}%",
            finding.demand_drop_percent,
            finding.cost_inflation_percent,
            finding.price_change_percent
        );
        println!(
            "Failure month={}, minimum cash={}, peak payables={}",
            finding.failure_month, finding.minimum_cash, finding.peak_payables
        );
        match finding.baseline_failure_month {
            Some(month) => println!("Baseline price also fails in month {month}."),
            None => println!("Baseline price survives the full horizon."),
        }
        for mitigation in &finding.mitigations {
            println!(
                "Mitigation tested: {} — {}",
                mitigation.action,
                if mitigation.prevents_failure {
                    "prevents failure"
                } else {
                    "failure remains"
                }
            );
        }
        println!("Causal path (month: cash, payables):");
        let visible_path_start = finding.causal_path.len().saturating_sub(6);
        for point in &finding.causal_path[visible_path_start..] {
            println!(
                "  {}: {}, {}",
                point.month, point.available_cash, point.outstanding_payables
            );
        }
    }
    if report.more_findings_available {
        println!("\nShowing the 5 least-stress failures; additional findings were found.");
    }
}

fn print_india_hces_report(report: &IndiaHcesValidationReport) {
    println!(
        "India MPCE distribution validation against MoSPI HCES {}-{}",
        report.validation_year,
        report.validation_year + 1
    );
    println!(
        "Lognormal shape fitted to 2022-23 mean/median; holdout: published share below mean. Tolerance: {:.1} percentage points.",
        report.tolerance_percentage_points
    );
    for sector in [report.rural, report.urban] {
        println!(
            "{}: calibration mean/median=₹{:.0}/₹{:.0}; validation mean=₹{:.0}; below-mean share predicted={:.2}%, observed={:.1}%, absolute error={:.2} pp — {}",
            sector.sector,
            sector.calibration_mean_mpce,
            sector.calibration_median_mpce,
            sector.validation_mean_mpce,
            sector.predicted_below_mean_percent,
            sector.observed_below_mean_percent,
            sector.absolute_error_percentage_points,
            if sector.passes { "PASS" } else { "FAIL" }
        );
    }
    println!(
        "Overall: {}. This validates only the MPCE distribution shape, not ERS household dynamics or causal behavior.",
        if report.passes() { "PASS" } else { "FAIL" }
    );
    println!("Sources: MoSPI HCES 2022-23 and 2023-24 final reports.");
}

fn print_industry_report(report: &industry::SimulationReport) {
    println!("India rice/wheat industry simulation");
    println!(
        "Scale: {} equivalent people in each rural/urban segment, {} months, {} suppliers per commodity-sector market",
        report.people_per_segment, report.months, report.firms_per_market
    );
    println!("Monthly market outcomes aggregated over the simulation:");
    for market in &report.markets {
        let clearing_price = market
            .average_clearing_price_rupees_per_kg
            .map(|price| format!("₹{price}/kg"))
            .unwrap_or_else(|| "no trades".to_string());
        println!(
            "  {} {}: baseline={} kg, demand={} kg, offered={} kg, sold={} kg, unmet={} kg, reference=₹{}/kg, average clearing={}",
            market.sector,
            market.staple,
            market.baseline_demand_kg,
            market.demand_kg,
            market.offered_supply_kg,
            market.sold_kg,
            market.unmet_demand_kg,
            market.reference_price_rupees_per_kg,
            clearing_price
        );
    }
    println!(
        "Accounting: ledger invariants {}, cash conservation {}, inventory reconciliation {} (opening/final cash ₹{}/{})",
        if report.ledger_invariants_passed {
            "passed"
        } else {
            "FAILED"
        },
        if report.cash_conserved { "passed" } else { "FAILED" },
        if report.inventory_reconciled {
            "passed"
        } else {
            "FAILED"
        },
        report.initial_cash_rupees,
        report.final_cash_rupees
    );
}

fn print_industry_network_report(
    config: &industry::network::NetworkConfig,
    report: &industry::network::NetworkReport,
) {
    println!("ERS industry supply-network scenario");
    println!(
        "{} months, {} companies, {} supply relationships",
        report.months,
        config.firms.len(),
        config.relationships.len()
    );
    println!("All relationship coefficients are labeled with evidence metadata; demo coefficients are assumptions.");
    for firm in &config.firms {
        let rows: Vec<_> = report
            .firm_months
            .iter()
            .filter(|row| row.firm_id == firm.id)
            .collect();
        let total_output: f64 = rows.iter().map(|row| row.output_units).sum();
        let unmet: f64 = rows.iter().map(|row| row.unmet_demand_units).sum();
        let ending = rows.last();
        println!("  {} [{}]: output={:.1} units, unmet_demand={:.1}, ending_cash=₹{:.0}, bank_debt=₹{:.0}, defaulted={}",
            firm.name, firm.sector, total_output, unmet,
            ending.map_or(0.0, |row| row.cash_end_rupees),
            ending.map_or(0.0, |row| row.bank_debt_end_rupees),
            report.defaults.contains(&firm.id));
    }
    println!(
        "System: total output={:.1}, unmet final demand={:.1}, peak bank debt=₹{:.0}, defaults={}",
        report.total_output_units,
        report.total_unmet_final_demand_units,
        report.peak_bank_debt_rupees,
        report.defaults.len()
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
