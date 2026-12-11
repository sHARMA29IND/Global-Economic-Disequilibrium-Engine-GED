use accounting::{Ledger, CASH, EQUITY, INVENTORY};
use kernel::{SimClock, SimRng, TimeResolution};
use markets::{Bid, GoodsMarket, Offer};
use std::fmt;
use thiserror::Error;
use transactions::{settle_consumption_between, Transaction, TxError};

pub mod io;
pub mod listed_economy;
pub mod listed_market;
pub mod network;

const RICE_GOOD_ID: u64 = 10;
const WHEAT_GOOD_ID: u64 = 11;
const FIRST_FIRM_ID: u64 = 1_000;
const FIRMS_PER_MARKET_ID_RANGE: u64 = 100;
const COST_TO_REFERENCE_PRICE: f64 = 0.75;
const MIN_PRICE_FACTOR: f64 = 0.5;
const MAX_PRICE_FACTOR: f64 = 3.0;
const REFERENCE_RICE_MANDI_PRICE_RUPEES_PER_QUINTAL: f64 = 4_100.0;
const REFERENCE_WHEAT_MANDI_PRICE_RUPEES_PER_QUINTAL: f64 = 2_875.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sector {
    Rural,
    Urban,
}

impl Sector {
    const ALL: [Self; 2] = [Self::Rural, Self::Urban];

    fn index(self) -> u64 {
        match self {
            Self::Rural => 0,
            Self::Urban => 1,
        }
    }

    fn hces(self) -> HcesData {
        match self {
            Self::Rural => HcesData {
                mpce_rupees: 4_122,
                food_share: 0.4704,
                cereal_share_of_food: 0.1061,
                total_cereal_kg_per_person_month: 9.352,
                rice_kg_per_person_month: 5.065,
                wheat_kg_per_person_month: 3.920,
            },
            Self::Urban => HcesData {
                mpce_rupees: 6_996,
                food_share: 0.3968,
                cereal_share_of_food: 0.0948,
                total_cereal_kg_per_person_month: 8.022,
                rice_kg_per_person_month: 4.193,
                wheat_kg_per_person_month: 3.622,
            },
        }
    }
}

impl fmt::Display for Sector {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rural => formatter.write_str("rural"),
            Self::Urban => formatter.write_str("urban"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Staple {
    Rice,
    Wheat,
}

impl Staple {
    fn index(self) -> u64 {
        match self {
            Self::Rice => 0,
            Self::Wheat => 1,
        }
    }

    fn good_id(self) -> u64 {
        match self {
            Self::Rice => RICE_GOOD_ID,
            Self::Wheat => WHEAT_GOOD_ID,
        }
    }

    fn quantity(self, data: HcesData) -> f64 {
        match self {
            Self::Rice => data.rice_kg_per_person_month,
            Self::Wheat => data.wheat_kg_per_person_month,
        }
    }
}

impl fmt::Display for Staple {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rice => formatter.write_str("rice"),
            Self::Wheat => formatter.write_str("wheat"),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct StapleBenchmark {
    pub sector: Sector,
    pub staple: Staple,
    pub quantity_kg_per_person_month: f64,
    pub reference_price_rupees_per_kg: i64,
}

#[derive(Debug, Clone, Copy)]
pub struct SimulationConfig {
    pub months: u32,
    pub people_per_segment: u32,
    pub firms_per_market: u32,
    pub supply_shock_percent: f64,
    pub demand_shock_percent: f64,
    pub price_elasticity: f64,
}

impl Default for SimulationConfig {
    fn default() -> Self {
        Self {
            months: 12,
            people_per_segment: 10_000,
            firms_per_market: 5,
            supply_shock_percent: 0.0,
            demand_shock_percent: 0.0,
            price_elasticity: 1.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarketSummary {
    pub sector: Sector,
    pub staple: Staple,
    pub reference_price_rupees_per_kg: i64,
    pub average_clearing_price_rupees_per_kg: Option<i64>,
    pub baseline_demand_kg: u64,
    pub demand_kg: u64,
    pub offered_supply_kg: u64,
    pub sold_kg: u64,
    pub unmet_demand_kg: u64,
    pub total_trade_value_rupees: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimulationReport {
    pub months: u32,
    pub people_per_segment: u32,
    pub firms_per_market: u32,
    pub markets: Vec<MarketSummary>,
    pub initial_cash_rupees: i64,
    pub final_cash_rupees: i64,
    pub cash_conserved: bool,
    pub ledger_invariants_passed: bool,
    pub inventory_reconciled: bool,
}

#[derive(Debug, Error)]
pub enum IndustryError {
    #[error("invalid industry simulation configuration: {reason}")]
    InvalidConfig { reason: String },
    #[error("industry simulation quantity overflow while calculating {0}")]
    QuantityOverflow(&'static str),
    #[error("industry simulation money overflow while calculating {0}")]
    MoneyOverflow(&'static str),
    #[error("accounting ledger failure: {0}")]
    Accounting(String),
    #[error(transparent)]
    Transaction(#[from] TxError),
    #[error("industry simulation invariant failed: {0}")]
    Invariant(String),
}

#[derive(Clone, Copy)]
struct HcesData {
    mpce_rupees: i64,
    food_share: f64,
    cereal_share_of_food: f64,
    total_cereal_kg_per_person_month: f64,
    rice_kg_per_person_month: f64,
    wheat_kg_per_person_month: f64,
}

struct SupplierFirm {
    id: u64,
    monthly_capacity_kg: u32,
    inventory_kg: u64,
    unit_cost_rupees: i64,
    ledger: Ledger,
}

struct ConsumerCohort {
    ledger: Ledger,
}

/// Return an HCES-based quantity and an indicative per-item price benchmark.
pub fn benchmark(sector: Sector, staple: Staple) -> StapleBenchmark {
    let data = sector.hces();
    let rice_wheat_price_ratio = REFERENCE_RICE_MANDI_PRICE_RUPEES_PER_QUINTAL
        / REFERENCE_WHEAT_MANDI_PRICE_RUPEES_PER_QUINTAL;
    let cereal_spend_per_person =
        data.mpce_rupees as f64 * data.food_share * data.cereal_share_of_food;
    let average_cereal_price = cereal_spend_per_person / data.total_cereal_kg_per_person_month;
    let modeled_cereal_quantity = data.rice_kg_per_person_month + data.wheat_kg_per_person_month;
    let price_weighted_quantity =
        rice_wheat_price_ratio * data.rice_kg_per_person_month + data.wheat_kg_per_person_month;
    let wheat_price = average_cereal_price * modeled_cereal_quantity / price_weighted_quantity;
    let price = match staple {
        Staple::Rice => (wheat_price * rice_wheat_price_ratio).round(),
        Staple::Wheat => wheat_price.round(),
    };

    StapleBenchmark {
        sector,
        staple,
        quantity_kg_per_person_month: staple.quantity(data),
        reference_price_rupees_per_kg: price as i64,
    }
}

pub fn simulate(config: SimulationConfig) -> Result<SimulationReport, IndustryError> {
    validate_config(config)?;

    let people = u64::from(config.people_per_segment);
    let supply_factor = 1.0 + config.supply_shock_percent / 100.0;
    let demand_factor = 1.0 + config.demand_shock_percent / 100.0;
    let mut cohorts = Vec::with_capacity(Sector::ALL.len());
    let mut firms_by_market = Vec::with_capacity(4);
    let mut summaries = Vec::with_capacity(4);
    let mut initial_cash = 0_i64;
    let mut rng = SimRng::new(0);
    let clock = SimClock::new(TimeResolution::Monthly);

    for sector in Sector::ALL {
        let data = sector.hces();
        let budget = i64::from(data.mpce_rupees)
            .checked_mul(i64::from(config.people_per_segment))
            .and_then(|amount| amount.checked_mul(i64::from(config.months)))
            .ok_or(IndustryError::MoneyOverflow("consumer opening cash"))?;
        initial_cash = initial_cash
            .checked_add(budget)
            .ok_or(IndustryError::MoneyOverflow("total opening cash"))?;
        let mut ledger = Ledger::new();
        ledger
            .post(
                0,
                CASH,
                EQUITY,
                budget,
                "pre-funded HCES consumption budget",
            )
            .map_err(|error| IndustryError::Accounting(error.to_string()))?;
        cohorts.push(ConsumerCohort { ledger });

        for staple in [Staple::Rice, Staple::Wheat] {
            let item_benchmark = benchmark(sector, staple);
            let baseline_demand = rounded_quantity(
                item_benchmark.quantity_kg_per_person_month * people as f64,
                "baseline HCES demand",
            )?;
            let monthly_supply = scaled_quantity(baseline_demand, supply_factor, "monthly supply")?;
            let demand_at_reference =
                scaled_quantity(baseline_demand, demand_factor, "shocked demand")?;
            let price = equilibrium_price(
                item_benchmark.reference_price_rupees_per_kg,
                monthly_supply,
                demand_at_reference,
                config.price_elasticity,
            )?;
            let price_adjusted_demand = scaled_quantity(
                u64::from(demand_at_reference),
                (price as f64 / item_benchmark.reference_price_rupees_per_kg as f64)
                    .powf(-config.price_elasticity),
                "price-adjusted demand",
            )?;
            let unit_cost = ((item_benchmark.reference_price_rupees_per_kg as f64
                * COST_TO_REFERENCE_PRICE)
                .round() as i64)
                .max(1);
            let mut firms = initialize_firms(
                sector,
                staple,
                config.firms_per_market,
                monthly_supply,
                config.months,
                unit_cost,
            )?;

            let mut summary = MarketSummary {
                sector,
                staple,
                reference_price_rupees_per_kg: item_benchmark.reference_price_rupees_per_kg,
                average_clearing_price_rupees_per_kg: None,
                baseline_demand_kg: 0,
                demand_kg: 0,
                offered_supply_kg: 0,
                sold_kg: 0,
                unmet_demand_kg: 0,
                total_trade_value_rupees: 0,
            };

            for _month in 0..config.months {
                let mut market = GoodsMarket::new();
                for firm in &firms {
                    if firm.monthly_capacity_kg > 0 {
                        market.add_offer(Offer {
                            seller_id: firm.id,
                            good_id: staple.good_id(),
                            quantity: firm.monthly_capacity_kg,
                            ask_price: price,
                        });
                    }
                }
                if price_adjusted_demand > 0 {
                    market.add_bid(Bid {
                        buyer_id: sector.index() + 1,
                        good_id: staple.good_id(),
                        quantity: price_adjusted_demand,
                        max_price: price,
                    });
                }
                let clear = market.clear(&mut rng);
                let sold_this_month = clear.trades.iter().try_fold(0_u64, |total, trade| {
                    total.checked_add(u64::from(trade.quantity))
                });
                let sold_this_month = sold_this_month
                    .ok_or(IndustryError::QuantityOverflow("monthly market sales"))?;
                let demanded_this_month = u64::from(price_adjusted_demand);
                if sold_this_month > demanded_this_month
                    || sold_this_month > u64::from(monthly_supply)
                {
                    return Err(IndustryError::Invariant(format!(
                        "{sector} {staple} market sold more than demand or supply"
                    )));
                }

                for trade in clear.trades {
                    let firm = firms
                        .iter_mut()
                        .find(|firm| firm.id == trade.seller_id)
                        .ok_or_else(|| {
                            IndustryError::Invariant(format!(
                                "market returned unknown supplier {}",
                                trade.seller_id
                            ))
                        })?;
                    let tx = Transaction::Purchase {
                        buyer: sector.index() + 1,
                        seller: firm.id,
                        good_id: staple.good_id(),
                        quantity: trade.quantity,
                        unit_price: trade.cleared_price,
                    };
                    settle_consumption_between(
                        &tx,
                        &mut cohorts[sector.index() as usize].ledger,
                        &mut firm.ledger,
                        &clock,
                        firm.unit_cost_rupees,
                    )?;
                    firm.inventory_kg = firm
                        .inventory_kg
                        .checked_sub(u64::from(trade.quantity))
                        .ok_or_else(|| {
                            IndustryError::Invariant(format!(
                                "supplier {} sold more than its physical inventory",
                                firm.id
                            ))
                        })?;
                    let value = i64::from(trade.quantity)
                        .checked_mul(trade.cleared_price)
                        .ok_or(IndustryError::MoneyOverflow("market trade value"))?;
                    summary.total_trade_value_rupees = summary
                        .total_trade_value_rupees
                        .checked_add(value)
                        .ok_or(IndustryError::MoneyOverflow("aggregate trade value"))?;
                }

                summary.baseline_demand_kg = summary
                    .baseline_demand_kg
                    .checked_add(baseline_demand)
                    .ok_or(IndustryError::QuantityOverflow("aggregate baseline demand"))?;
                summary.demand_kg = summary
                    .demand_kg
                    .checked_add(demanded_this_month)
                    .ok_or(IndustryError::QuantityOverflow("aggregate demand"))?;
                summary.offered_supply_kg = summary
                    .offered_supply_kg
                    .checked_add(u64::from(monthly_supply))
                    .ok_or(IndustryError::QuantityOverflow("aggregate offered supply"))?;
                summary.sold_kg = summary
                    .sold_kg
                    .checked_add(sold_this_month)
                    .ok_or(IndustryError::QuantityOverflow("aggregate sales"))?;
                summary.unmet_demand_kg = summary
                    .unmet_demand_kg
                    .checked_add(demanded_this_month - sold_this_month)
                    .ok_or(IndustryError::QuantityOverflow("aggregate unmet demand"))?;
            }

            if summary.sold_kg > 0 {
                summary.average_clearing_price_rupees_per_kg =
                    Some(summary.total_trade_value_rupees / summary.sold_kg as i64);
            }
            summaries.push(summary);
            firms_by_market.push(firms);
        }
    }

    let mut final_cash = 0_i64;
    let mut ledgers_valid = true;
    for cohort in &cohorts {
        final_cash = final_cash
            .checked_add(cohort.ledger.balance(CASH).unwrap_or(0))
            .ok_or(IndustryError::MoneyOverflow("final consumer cash"))?;
        ledgers_valid &= cohort.ledger.check_invariant().is_ok();
    }
    let mut inventory_reconciled = true;
    for firms in &firms_by_market {
        for firm in firms {
            final_cash = final_cash
                .checked_add(firm.ledger.balance(CASH).unwrap_or(0))
                .ok_or(IndustryError::MoneyOverflow("final supplier cash"))?;
            ledgers_valid &= firm.ledger.check_invariant().is_ok();
            let ledger_inventory = firm.ledger.balance(INVENTORY).unwrap_or(0);
            let physical_inventory_value = i64::try_from(firm.inventory_kg)
                .ok()
                .and_then(|units| units.checked_mul(firm.unit_cost_rupees))
                .ok_or(IndustryError::MoneyOverflow("remaining supplier inventory"))?;
            inventory_reconciled &= ledger_inventory == physical_inventory_value;
        }
    }
    let cash_conserved = initial_cash == final_cash;
    if !cash_conserved || !ledgers_valid || !inventory_reconciled {
        return Err(IndustryError::Invariant(format!(
            "cash conserved={cash_conserved}, ledgers valid={ledgers_valid}, inventory reconciled={inventory_reconciled}"
        )));
    }

    Ok(SimulationReport {
        months: config.months,
        people_per_segment: config.people_per_segment,
        firms_per_market: config.firms_per_market,
        markets: summaries,
        initial_cash_rupees: initial_cash,
        final_cash_rupees: final_cash,
        cash_conserved,
        ledger_invariants_passed: ledgers_valid,
        inventory_reconciled,
    })
}

fn validate_config(config: SimulationConfig) -> Result<(), IndustryError> {
    if !(1..=1_200).contains(&config.months) {
        return Err(invalid_config("months must be between 1 and 1200"));
    }
    if !(1..=1_000_000).contains(&config.people_per_segment) {
        return Err(invalid_config(
            "people per segment must be between 1 and 1000000",
        ));
    }
    if !(1..=100).contains(&config.firms_per_market) {
        return Err(invalid_config("firms per market must be between 1 and 100"));
    }
    if !config.supply_shock_percent.is_finite()
        || !(-99.0..=300.0).contains(&config.supply_shock_percent)
    {
        return Err(invalid_config(
            "supply shock must be finite and between -99 and 300 percent",
        ));
    }
    if !config.demand_shock_percent.is_finite()
        || !(-99.0..=300.0).contains(&config.demand_shock_percent)
    {
        return Err(invalid_config(
            "demand shock must be finite and between -99 and 300 percent",
        ));
    }
    if !config.price_elasticity.is_finite() || !(0.1..=5.0).contains(&config.price_elasticity) {
        return Err(invalid_config(
            "price elasticity must be finite and between 0.1 and 5",
        ));
    }
    Ok(())
}

fn invalid_config(reason: &str) -> IndustryError {
    IndustryError::InvalidConfig {
        reason: reason.to_string(),
    }
}

fn rounded_quantity(quantity: f64, context: &'static str) -> Result<u64, IndustryError> {
    if !quantity.is_finite() || quantity < 0.0 || quantity > u64::MAX as f64 {
        return Err(IndustryError::QuantityOverflow(context));
    }
    Ok(quantity.round() as u64)
}

fn scaled_quantity(
    quantity: u64,
    factor: f64,
    context: &'static str,
) -> Result<u32, IndustryError> {
    let scaled = quantity as f64 * factor;
    if !scaled.is_finite() || scaled < 0.0 || scaled.round() > u32::MAX as f64 {
        return Err(IndustryError::QuantityOverflow(context));
    }
    Ok(scaled.round() as u32)
}

fn equilibrium_price(
    reference_price: i64,
    supply: u32,
    demand: u32,
    elasticity: f64,
) -> Result<i64, IndustryError> {
    let factor = if supply == 0 {
        MAX_PRICE_FACTOR
    } else if demand == 0 {
        MIN_PRICE_FACTOR
    } else {
        (f64::from(supply) / f64::from(demand))
            .powf(-1.0 / elasticity)
            .clamp(MIN_PRICE_FACTOR, MAX_PRICE_FACTOR)
    };
    let price = (reference_price as f64 * factor).round();
    if !price.is_finite() || price < 1.0 || price > i64::MAX as f64 {
        return Err(IndustryError::MoneyOverflow("market clearing price"));
    }
    Ok(price as i64)
}

fn initialize_firms(
    sector: Sector,
    staple: Staple,
    firm_count: u32,
    total_monthly_capacity: u32,
    months: u32,
    unit_cost_rupees: i64,
) -> Result<Vec<SupplierFirm>, IndustryError> {
    let firm_count_u64 = u64::from(firm_count);
    let base_capacity = u64::from(total_monthly_capacity) / firm_count_u64;
    let remainder = u64::from(total_monthly_capacity) % firm_count_u64;
    let mut firms = Vec::with_capacity(firm_count as usize);

    for index in 0..firm_count {
        let monthly_capacity = base_capacity + if u64::from(index) < remainder { 1 } else { 0 };
        let monthly_capacity = u32::try_from(monthly_capacity)
            .map_err(|_| IndustryError::QuantityOverflow("supplier capacity"))?;
        let inventory_kg = u64::from(monthly_capacity)
            .checked_mul(u64::from(months))
            .ok_or(IndustryError::QuantityOverflow(
                "supplier opening inventory",
            ))?;
        let inventory_value = i64::try_from(inventory_kg)
            .ok()
            .and_then(|units| units.checked_mul(unit_cost_rupees))
            .ok_or(IndustryError::MoneyOverflow(
                "supplier opening inventory value",
            ))?;
        let id = FIRST_FIRM_ID
            + (sector.index() * 2 + staple.index()) * FIRMS_PER_MARKET_ID_RANGE
            + u64::from(index);
        let mut ledger = Ledger::new();
        if inventory_value > 0 {
            ledger
                .post(
                    0,
                    INVENTORY,
                    EQUITY,
                    inventory_value,
                    "synthetic opening supplier inventory",
                )
                .map_err(|error| IndustryError::Accounting(error.to_string()))?;
        }
        firms.push(SupplierFirm {
            id,
            monthly_capacity_kg: monthly_capacity,
            inventory_kg,
            unit_cost_rupees,
            ledger,
        });
    }
    Ok(firms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn baseline_uses_hces_sector_quantities_and_balances_ledgers() {
        let report = simulate(SimulationConfig::default()).unwrap();

        assert_eq!(report.markets.len(), 4);
        assert!(report.cash_conserved);
        assert!(report.ledger_invariants_passed);
        assert!(report.inventory_reconciled);
        assert_eq!(report.initial_cash_rupees, report.final_cash_rupees);

        let rural_rice = report
            .markets
            .iter()
            .find(|market| market.sector == Sector::Rural && market.staple == Staple::Rice)
            .unwrap();
        assert_eq!(
            rural_rice.baseline_demand_kg,
            (5.065_f64 * 10_000.0).round() as u64 * 12
        );
        assert_eq!(rural_rice.sold_kg, rural_rice.baseline_demand_kg);
        assert_eq!(
            rural_rice.average_clearing_price_rupees_per_kg,
            Some(rural_rice.reference_price_rupees_per_kg)
        );
        assert_eq!(rural_rice.unmet_demand_kg, 0);
    }

    #[test]
    fn supply_shocks_move_price_and_cleared_quantity() {
        let baseline = simulate(SimulationConfig::default()).unwrap();
        let scarce = simulate(SimulationConfig {
            supply_shock_percent: -25.0,
            ..SimulationConfig::default()
        })
        .unwrap();
        let abundant = simulate(SimulationConfig {
            supply_shock_percent: 25.0,
            ..SimulationConfig::default()
        })
        .unwrap();

        let baseline_rice = &baseline.markets[0];
        let scarce_rice = &scarce.markets[0];
        let abundant_rice = &abundant.markets[0];
        assert!(
            scarce_rice.average_clearing_price_rupees_per_kg
                > baseline_rice.average_clearing_price_rupees_per_kg
        );
        assert!(
            abundant_rice.average_clearing_price_rupees_per_kg
                < baseline_rice.average_clearing_price_rupees_per_kg
        );
        assert!(scarce_rice.sold_kg < baseline_rice.sold_kg);
        assert!(abundant_rice.sold_kg > baseline_rice.sold_kg);
    }

    #[test]
    fn repeated_runs_are_deterministic() {
        let first = simulate(SimulationConfig::default()).unwrap();
        let second = simulate(SimulationConfig::default()).unwrap();
        assert_eq!(first, second);
    }

    #[test]
    fn rejects_non_finite_shocks() {
        let result = simulate(SimulationConfig {
            demand_shock_percent: f64::NAN,
            ..SimulationConfig::default()
        });
        assert!(matches!(result, Err(IndustryError::InvalidConfig { .. })));
    }
}
