//! A transparent stress run joining official industry flows, listed-market
//! observations, and the latest available listed-company filing panel.

use economic_data::{
    IndiaSupplyUseTable, ListedCompanyAnnualFinancialPanel, ListedCompanyContractDisclosure,
    ListedCompanyContractNetworkPanel, ListedCompanyContractPanel, ListedCompanyFinancialPanel,
    ListedCompanyFinancialSnapshot, ListedCompanyIndustryPanel, ListedMarketData,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use thiserror::Error;

use crate::{io, listed_market};

#[derive(Debug, Clone, PartialEq)]
pub struct ListedEconomyScenario {
    pub industry: String,
    pub industry_final_demand_change_percent: f64,
    pub company_revenue_change_percent: f64,
    pub company_cost_change_percent: f64,
    pub public_order_conversion_percent: f64,
    pub contract_network_buyer_symbol: Option<String>,
    pub contract_network_buyer_demand_change_percent: f64,
    pub listed_equity_price_change_percent: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListedCompanyImpact {
    pub symbol: String,
    pub company_name: String,
    pub isin: String,
    pub nse_industry_label: Option<String>,
    pub industry_classification_date: Option<String>,
    pub report_period_end: String,
    pub filing_scope: String,
    pub audited_status: String,
    pub public_order_disclosure_count: usize,
    pub public_order_value_crore: Option<f64>,
    pub public_order_execution_proxy_monthly_crore: Option<f64>,
    pub scenario_contract_network_revenue_change_crore: Option<f64>,
    pub annual_history_period_count: usize,
    pub historical_revenue_yoy_growth_percent: Option<f64>,
    pub historical_pbt_margin_percent: Option<f64>,
    pub trend_adjusted_monthly_revenue_crore: Option<f64>,
    pub observed_monthly_revenue_crore: Option<f64>,
    pub observed_monthly_expenses_crore: Option<f64>,
    pub observed_monthly_profit_before_tax_crore: Option<f64>,
    pub scenario_monthly_revenue_crore: Option<f64>,
    pub scenario_monthly_expenses_crore: Option<f64>,
    pub scenario_monthly_profit_before_tax_crore: Option<f64>,
    pub net_borrowings_crore: Option<f64>,
    pub cash_to_current_borrowings_ratio: Option<f64>,
    pub current_assets_to_current_borrowings_ratio: Option<f64>,
    pub receivables_months_of_revenue: Option<f64>,
    pub payables_months_of_expenses: Option<f64>,
    pub inventories_months_of_expenses: Option<f64>,
    pub net_profit_margin_percent: Option<f64>,
    pub tax_to_pbt_percent: Option<f64>,
    pub employee_cost_share_of_expenses_percent: Option<f64>,
    pub materials_share_of_expenses_percent: Option<f64>,
    pub stock_purchases_share_of_expenses_percent: Option<f64>,
    pub finance_cost_share_of_expenses_percent: Option<f64>,
    pub depreciation_share_of_expenses_percent: Option<f64>,
    pub equity_to_assets_percent: Option<f64>,
    pub actual_filing: ListedCompanyFinancialSnapshot,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListedCompanyIndustryStress {
    pub nse_industry_label: String,
    pub company_count: usize,
    pub revenue_record_count: usize,
    pub expense_record_count: usize,
    pub pbt_record_count: usize,
    pub observed_monthly_revenue_total_crore: Option<f64>,
    pub scenario_monthly_revenue_total_crore: Option<f64>,
    pub observed_monthly_expenses_total_crore: Option<f64>,
    pub scenario_monthly_expenses_total_crore: Option<f64>,
    pub observed_monthly_pbt_total_crore: Option<f64>,
    pub scenario_monthly_pbt_total_crore: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListedCompanyFinancialReport {
    pub company_record_count: usize,
    pub revenue_record_count: usize,
    pub expense_record_count: usize,
    pub pbt_record_count: usize,
    pub companies_with_full_pnl_scenario: usize,
    pub historical_company_count: usize,
    pub historical_company_period_count: usize,
    pub historical_revenue_growth_observation_count: usize,
    pub historical_median_revenue_yoy_growth_percent: Option<f64>,
    pub public_order_disclosure_count: usize,
    pub companies_with_public_orders: usize,
    pub disclosed_public_order_value_crore: Option<f64>,
    pub public_order_execution_proxy_monthly_crore: Option<f64>,
    pub industry_classified_company_count: usize,
    pub industry_group_snapshots: Vec<ListedCompanyIndustryStress>,
    pub observed_monthly_revenue_total_crore: Option<f64>,
    pub scenario_monthly_revenue_total_crore: Option<f64>,
    pub observed_monthly_expenses_total_crore: Option<f64>,
    pub scenario_monthly_expenses_total_crore: Option<f64>,
    pub observed_monthly_pbt_total_crore: Option<f64>,
    pub scenario_monthly_pbt_total_crore: Option<f64>,
    pub scenario_monthly_pbt_change_crore: Option<f64>,
    pub financial_snapshots: Vec<ListedCompanyImpact>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListedCompanyContractNetworkSupplierImpact {
    pub supplier_symbol: String,
    pub supplier_name: String,
    pub linked_contract_count: usize,
    pub selected_buyer_monthly_order_flow_crore: f64,
    pub scenario_supplier_revenue_change_crore: f64,
    pub source_xbrl_urls: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListedCompanyContractNetworkReport {
    pub observed_exact_match_relationship_count: usize,
    pub relationships_with_cross_checked_inr_value: usize,
    pub relationships_with_value_duration_and_non_related_party_status: usize,
    pub distinct_supplier_count: usize,
    pub distinct_buyer_count: usize,
    pub cross_checked_contract_value_crore: Option<f64>,
    pub execution_proxy_monthly_crore: Option<f64>,
    pub shocked_buyer_symbol: Option<String>,
    pub buyer_demand_change_percent: f64,
    pub public_order_conversion_percent: f64,
    pub direct_supplier_revenue_change_crore: Option<f64>,
    pub scope_note: String,
    pub supplier_impacts: Vec<ListedCompanyContractNetworkSupplierImpact>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListedEconomyReport {
    pub market_snapshot_date: String,
    pub company_filing_universe: String,
    pub reference_year: String,
    pub industry_shock: String,
    pub industry_final_demand_change_percent: f64,
    pub company_revenue_change_percent: f64,
    pub company_cost_change_percent: f64,
    pub public_order_conversion_percent: f64,
    pub listed_equity_price_change_percent: f64,
    pub listed_market: listed_market::ListedMarketScenarioReport,
    pub company_financials: ListedCompanyFinancialReport,
    pub listed_company_contract_network: Option<ListedCompanyContractNetworkReport>,
    pub industry_network: io::InputOutputReport,
    pub transmission_limitations: Vec<String>,
}

#[derive(Debug, Error)]
pub enum ListedEconomyError {
    #[error(transparent)]
    ListedMarket(#[from] listed_market::ListedMarketError),
    #[error(transparent)]
    IndustryFlow(#[from] io::InputOutputError),
    #[error("company revenue and cost changes must be finite and between -100 and 500 percent")]
    InvalidCompanyShock,
    #[error("public order conversion must be finite and between 0 and 100 percent")]
    InvalidPublicOrderConversion,
    #[error(
        "contract-network buyer demand change must be finite and between -100 and 500 percent"
    )]
    InvalidContractNetworkShock,
    #[error("a contract-network buyer shock requires the contract-network input file")]
    MissingContractNetwork,
}

pub fn simulate_listed_economy(
    market: &ListedMarketData,
    companies: &ListedCompanyFinancialPanel,
    history: Option<&ListedCompanyAnnualFinancialPanel>,
    contracts: Option<&ListedCompanyContractPanel>,
    contract_network: Option<&ListedCompanyContractNetworkPanel>,
    industries: Option<&ListedCompanyIndustryPanel>,
    table: &IndiaSupplyUseTable,
    scenario: ListedEconomyScenario,
) -> Result<ListedEconomyReport, ListedEconomyError> {
    if !scenario.company_revenue_change_percent.is_finite()
        || !(-100.0..=500.0).contains(&scenario.company_revenue_change_percent)
        || !scenario.company_cost_change_percent.is_finite()
        || !(-100.0..=500.0).contains(&scenario.company_cost_change_percent)
    {
        return Err(ListedEconomyError::InvalidCompanyShock);
    }
    if !scenario.public_order_conversion_percent.is_finite()
        || !(0.0..=100.0).contains(&scenario.public_order_conversion_percent)
    {
        return Err(ListedEconomyError::InvalidPublicOrderConversion);
    }
    if !scenario
        .contract_network_buyer_demand_change_percent
        .is_finite()
        || !(-100.0..=500.0).contains(&scenario.contract_network_buyer_demand_change_percent)
    {
        return Err(ListedEconomyError::InvalidContractNetworkShock);
    }
    if scenario.contract_network_buyer_symbol.is_some() && contract_network.is_none() {
        return Err(ListedEconomyError::MissingContractNetwork);
    }

    let listed_market = listed_market::simulate_listed_market(
        market,
        listed_market::ListedMarketScenario {
            uniform_price_shock_percent: scenario.listed_equity_price_change_percent,
        },
    )?;
    let industry_network = io::simulate_input_output_shock(
        table,
        io::InputOutputShock {
            industry: scenario.industry.clone(),
            final_demand_change_percent: scenario.industry_final_demand_change_percent,
        },
    )?;
    let contract_network_report = contract_network.map(|panel| {
        contract_network_impact(
            panel,
            scenario.contract_network_buyer_symbol.as_deref(),
            scenario.contract_network_buyer_demand_change_percent,
            scenario.company_revenue_change_percent,
            scenario.public_order_conversion_percent,
        )
    });
    let network_effects = contract_network_report
        .as_ref()
        .map(|report| {
            report
                .supplier_impacts
                .iter()
                .map(|impact| {
                    (
                        impact.supplier_symbol.clone(),
                        impact.scenario_supplier_revenue_change_crore,
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let company_financials = simulate_company_panel(
        companies,
        history,
        contracts,
        &network_effects,
        industries,
        scenario.company_revenue_change_percent,
        scenario.company_cost_change_percent,
        scenario.public_order_conversion_percent,
    );

    Ok(ListedEconomyReport {
        market_snapshot_date: listed_market.snapshot_date.clone(),
        company_filing_universe: "NSE listed legal entities with a selected XBRL financial result".into(),
        reference_year: table.reference_year.clone(),
        industry_shock: scenario.industry,
        industry_final_demand_change_percent: scenario.industry_final_demand_change_percent,
        company_revenue_change_percent: scenario.company_revenue_change_percent,
        company_cost_change_percent: scenario.company_cost_change_percent,
        public_order_conversion_percent: scenario.public_order_conversion_percent,
        listed_equity_price_change_percent: scenario.listed_equity_price_change_percent,
        listed_market,
        company_financials,
        listed_company_contract_network: contract_network_report,
        industry_network,
        transmission_limitations: vec![
            "No complete official issuer-to-MoSPI-industry crosswalk was available in the imported exchange security master; company revenue/cost changes are separate user scenario controls, not derived company-level effects of the sector shock.".into(),
            "MoSPI SUT coefficients describe national industry-level accounting flows, not a complete observed firm-to-firm input graph or causal elasticities.".into(),
            "The financial panel selects each NSE symbol's latest filing in the query window and can contain different reporting periods and standalone/consolidated scopes; totals are coverage sums, not a single-period national-account aggregate.".into(),
            "Historical annual company growth and margins are descriptive nominal accounting results; they inform company-level baselines but do not identify causal sector responses or remove inflation, acquisitions, or accounting changes.".into(),
            "Structured public order values are disclosed awards, not recognized revenue. Only a caller-selected conversion share of the estimated execution-period flow is added to company revenue baselines; older unstructured filings remain linked in the disclosure archive.".into(),
            "The listed-company contract graph contains only new structured order events with exact normalized legal-name matches. Its direct buyer shock is a disclosed-order exposure proxy; it does not estimate repeat purchasing or cascade beyond one contract edge.".into(),
            "NSE industry labels are observed announcement classifications and are used to group company outcomes. They are not a verified mapping to MoSPI SUT industries and may predate the selected financial filing.".into(),
            "The listed-market price change is an explicit scenario control. It is not an exchange forecast or a causal valuation model.".into(),
        ],
    })
}

fn simulate_company_panel(
    panel: &ListedCompanyFinancialPanel,
    history: Option<&ListedCompanyAnnualFinancialPanel>,
    contracts: Option<&ListedCompanyContractPanel>,
    network_effects: &BTreeMap<String, f64>,
    industries: Option<&ListedCompanyIndustryPanel>,
    revenue_change_percent: f64,
    cost_change_percent: f64,
    order_conversion_percent: f64,
) -> ListedCompanyFinancialReport {
    const RUPEES_PER_CRORE: f64 = 10_000_000.0;
    const DAYS_PER_MONTH: f64 = 30.4375;

    let mut financial_snapshots = Vec::with_capacity(panel.companies.len());
    let mut revenue_total = 0.0;
    let mut revenue_count = 0;
    let mut scenario_revenue_total = 0.0;
    let mut expenses_total = 0.0;
    let mut expense_count = 0;
    let mut scenario_expenses_total = 0.0;
    let mut pbt_total = 0.0;
    let mut pbt_count = 0;
    let mut scenario_pbt_total = 0.0;
    let mut full_pnl_count = 0;
    let latest_filing_period_by_symbol = panel
        .companies
        .iter()
        .map(|filing| (filing.symbol.clone(), filing.report_period_end.clone()))
        .collect::<BTreeMap<_, _>>();
    let history_by_symbol = history
        .map(|panel| history_statistics(panel, &latest_filing_period_by_symbol))
        .unwrap_or_default();
    let industry_by_symbol = industries
        .map(|panel| {
            panel
                .classifications
                .iter()
                .map(|row| (row.symbol.clone(), row))
                .collect::<BTreeMap<_, _>>()
        })
        .unwrap_or_default();
    let contract_by_symbol = contracts.map(contract_statistics).unwrap_or_default();
    let public_order_disclosure_count = contract_by_symbol
        .values()
        .map(|stats| stats.disclosure_count)
        .sum();
    let companies_with_public_orders = contract_by_symbol
        .values()
        .filter(|stats| stats.disclosure_count > 0)
        .count();
    let disclosed_public_order_value_crore =
        total_option(contract_by_symbol.values().map(|stats| stats.value_crore));
    let public_order_execution_proxy_monthly_crore = total_option(
        contract_by_symbol
            .values()
            .map(|stats| stats.execution_proxy_monthly_crore),
    );
    let historical_company_count = history_by_symbol
        .values()
        .filter(|trend| trend.period_count > 0)
        .count();
    let historical_company_period_count = history.map_or(0, |panel| panel.observations.len());
    let historical_revenue_growth_observation_count = history_by_symbol
        .values()
        .map(|trend| trend.growth_count)
        .sum();
    let historical_median_revenue_yoy_growth_percent = median(
        history_by_symbol
            .values()
            .filter_map(|trend| trend.median_revenue_growth_percent)
            .collect(),
    );

    for filing in &panel.companies {
        let historical = history_by_symbol.get(&filing.symbol);
        let industry = industry_by_symbol.get(&filing.symbol).copied();
        let public_orders = contract_by_symbol.get(&filing.symbol);
        let period_to_month = DAYS_PER_MONTH / filing.report_period_days as f64;
        let observed_revenue = filing
            .revenue_rupees
            .map(|value| value as f64 * period_to_month / RUPEES_PER_CRORE);
        let observed_expenses = filing
            .total_expenses_rupees
            .map(|value| value as f64 * period_to_month / RUPEES_PER_CRORE);
        let observed_pbt = filing
            .profit_before_tax_rupees
            .map(|value| value as f64 * period_to_month / RUPEES_PER_CRORE);
        let trend_adjusted_revenue = observed_revenue.map(|value| {
            let annual_growth = historical
                .and_then(|trend| trend.median_revenue_growth_percent)
                .unwrap_or(0.0);
            value * (1.0 + annual_growth / 100.0).powf(1.0 / 12.0)
        });
        let order_flow = public_orders
            .and_then(|stats| stats.execution_proxy_monthly_crore)
            .unwrap_or(0.0)
            * order_conversion_percent
            / 100.0;
        let baseline_revenue = trend_adjusted_revenue
            .or(observed_revenue)
            .map(|value| value + order_flow);
        let scenario_revenue = baseline_revenue.map(|value| {
            value * (1.0 + revenue_change_percent / 100.0)
                + network_effects.get(&filing.symbol).copied().unwrap_or(0.0)
        });
        let scenario_expenses =
            observed_expenses.map(|value| value * (1.0 + cost_change_percent / 100.0));
        let scenario_pbt = match (baseline_revenue, observed_expenses, observed_pbt) {
            (Some(revenue), Some(expenses), Some(observed_profit)) => {
                full_pnl_count += 1;
                let baseline_margin = historical
                    .and_then(|trend| trend.median_pbt_margin_percent)
                    .or_else(|| {
                        observed_profit
                            .is_finite()
                            .then_some(observed_profit)
                            .filter(|_| revenue > 0.0)
                            .map(|value| value / revenue * 100.0)
                    })
                    .filter(|margin| margin.is_finite());
                let baseline_profit = baseline_margin
                    .map(|margin| revenue * margin / 100.0)
                    .unwrap_or(observed_profit);
                let network_profit_change = baseline_margin.map_or(0.0, |margin| {
                    network_effects.get(&filing.symbol).copied().unwrap_or(0.0) * margin / 100.0
                });
                Some(
                    baseline_profit + revenue_change_percent / 100.0 * revenue
                        - cost_change_percent / 100.0 * expenses
                        + network_profit_change,
                )
            }
            _ => None,
        };
        let net_borrowings_crore = match (
            filing.current_borrowings_rupees,
            filing.noncurrent_borrowings_rupees,
            filing.cash_and_equivalents_rupees,
        ) {
            (Some(current), Some(noncurrent), Some(cash)) => {
                Some((current as f64 + noncurrent as f64 - cash as f64) / RUPEES_PER_CRORE)
            }
            _ => None,
        };
        let amount_ratio =
            |numerator: Option<i64>, denominator: Option<i64>| match (numerator, denominator) {
                (Some(numerator), Some(denominator)) if denominator > 0 => {
                    Some(numerator as f64 / denominator as f64)
                }
                _ => None,
            };
        let monthly_stock_to_flow =
            |stock: Option<i64>, monthly_flow: Option<f64>| match (stock, monthly_flow) {
                (Some(stock), Some(flow)) if flow > 0.0 => {
                    Some(stock as f64 / RUPEES_PER_CRORE / flow)
                }
                _ => None,
            };

        if let Some(value) = observed_revenue {
            revenue_total += value;
            scenario_revenue_total += scenario_revenue.unwrap_or(value);
            revenue_count += 1;
        }
        if let Some(value) = observed_expenses {
            expenses_total += value;
            scenario_expenses_total += scenario_expenses.unwrap_or(value);
            expense_count += 1;
        }
        if let Some(value) = observed_pbt {
            pbt_total += value;
            pbt_count += 1;
        }
        if let Some(value) = scenario_pbt {
            scenario_pbt_total += value;
        }

        financial_snapshots.push(ListedCompanyImpact {
            symbol: filing.symbol.clone(),
            company_name: filing.company_name.clone(),
            isin: filing.isin.clone(),
            nse_industry_label: industry.map(|row| row.industry_label.clone()),
            industry_classification_date: industry.map(|row| row.classification_date.clone()),
            report_period_end: filing.report_period_end.clone(),
            filing_scope: filing.filing_scope.clone(),
            audited_status: filing.audited_status.clone(),
            public_order_disclosure_count: public_orders.map_or(0, |stats| stats.disclosure_count),
            public_order_value_crore: public_orders.and_then(|stats| stats.value_crore),
            public_order_execution_proxy_monthly_crore: public_orders
                .and_then(|stats| stats.execution_proxy_monthly_crore),
            scenario_contract_network_revenue_change_crore: network_effects
                .get(&filing.symbol)
                .copied(),
            annual_history_period_count: historical.map_or(0, |trend| trend.period_count),
            historical_revenue_yoy_growth_percent: historical
                .and_then(|trend| trend.median_revenue_growth_percent),
            historical_pbt_margin_percent: historical
                .and_then(|trend| trend.median_pbt_margin_percent),
            trend_adjusted_monthly_revenue_crore: trend_adjusted_revenue,
            observed_monthly_revenue_crore: observed_revenue,
            observed_monthly_expenses_crore: observed_expenses,
            observed_monthly_profit_before_tax_crore: observed_pbt,
            scenario_monthly_revenue_crore: scenario_revenue,
            scenario_monthly_expenses_crore: scenario_expenses,
            scenario_monthly_profit_before_tax_crore: scenario_pbt,
            net_borrowings_crore,
            cash_to_current_borrowings_ratio: amount_ratio(
                filing.cash_and_equivalents_rupees,
                filing.current_borrowings_rupees,
            ),
            current_assets_to_current_borrowings_ratio: amount_ratio(
                filing.current_assets_rupees,
                filing.current_borrowings_rupees,
            ),
            receivables_months_of_revenue: monthly_stock_to_flow(
                filing.trade_receivables_rupees,
                observed_revenue,
            ),
            payables_months_of_expenses: monthly_stock_to_flow(
                filing.trade_payables_rupees,
                observed_expenses,
            ),
            inventories_months_of_expenses: monthly_stock_to_flow(
                filing.inventories_rupees,
                observed_expenses,
            ),
            net_profit_margin_percent: match (filing.net_profit_rupees, filing.revenue_rupees) {
                (Some(profit), Some(revenue)) if revenue > 0 => {
                    Some(profit as f64 / revenue as f64 * 100.0)
                }
                _ => None,
            },
            tax_to_pbt_percent: match (filing.tax_expense_rupees, filing.profit_before_tax_rupees) {
                (Some(tax), Some(pbt)) if pbt != 0 => Some(tax as f64 / pbt as f64 * 100.0),
                _ => None,
            },
            employee_cost_share_of_expenses_percent: amount_ratio(
                filing.employee_benefit_expense_rupees,
                filing.total_expenses_rupees,
            )
            .map(|value| value * 100.0),
            materials_share_of_expenses_percent: amount_ratio(
                filing.materials_consumed_rupees,
                filing.total_expenses_rupees,
            )
            .map(|value| value * 100.0),
            stock_purchases_share_of_expenses_percent: amount_ratio(
                filing.stock_purchases_rupees,
                filing.total_expenses_rupees,
            )
            .map(|value| value * 100.0),
            finance_cost_share_of_expenses_percent: amount_ratio(
                filing.finance_costs_rupees,
                filing.total_expenses_rupees,
            )
            .map(|value| value * 100.0),
            depreciation_share_of_expenses_percent: amount_ratio(
                filing.depreciation_rupees,
                filing.total_expenses_rupees,
            )
            .map(|value| value * 100.0),
            equity_to_assets_percent: amount_ratio(
                filing.equity_rupees,
                filing.total_assets_rupees,
            )
            .map(|value| value * 100.0),
            actual_filing: filing.clone(),
        });
    }

    let industry_group_snapshots = aggregate_industry_groups(&financial_snapshots);
    let industry_classified_company_count = financial_snapshots
        .iter()
        .filter(|row| row.nse_industry_label.is_some())
        .count();
    ListedCompanyFinancialReport {
        company_record_count: financial_snapshots.len(),
        revenue_record_count: revenue_count,
        expense_record_count: expense_count,
        pbt_record_count: pbt_count,
        companies_with_full_pnl_scenario: full_pnl_count,
        historical_company_count,
        historical_company_period_count,
        historical_revenue_growth_observation_count,
        historical_median_revenue_yoy_growth_percent,
        public_order_disclosure_count,
        companies_with_public_orders,
        disclosed_public_order_value_crore,
        public_order_execution_proxy_monthly_crore,
        industry_classified_company_count,
        industry_group_snapshots,
        observed_monthly_revenue_total_crore: (revenue_count > 0).then_some(revenue_total),
        scenario_monthly_revenue_total_crore: (revenue_count > 0).then_some(scenario_revenue_total),
        observed_monthly_expenses_total_crore: (expense_count > 0).then_some(expenses_total),
        scenario_monthly_expenses_total_crore: (expense_count > 0)
            .then_some(scenario_expenses_total),
        observed_monthly_pbt_total_crore: (pbt_count > 0).then_some(pbt_total),
        scenario_monthly_pbt_total_crore: (full_pnl_count > 0).then_some(scenario_pbt_total),
        scenario_monthly_pbt_change_crore: (full_pnl_count > 0)
            .then_some(scenario_pbt_total - pbt_total_for_full_panel(panel)),
        financial_snapshots,
    }
}

fn aggregate_industry_groups(rows: &[ListedCompanyImpact]) -> Vec<ListedCompanyIndustryStress> {
    let mut grouped = BTreeMap::<String, Vec<&ListedCompanyImpact>>::new();
    for row in rows {
        if let Some(label) = &row.nse_industry_label {
            grouped.entry(label.clone()).or_default().push(row);
        }
    }
    grouped
        .into_iter()
        .map(|(label, companies)| {
            let sum = |values: Vec<Option<f64>>| {
                let observed = values.into_iter().flatten().collect::<Vec<_>>();
                (!observed.is_empty()).then(|| observed.into_iter().sum())
            };
            ListedCompanyIndustryStress {
                nse_industry_label: label,
                company_count: companies.len(),
                revenue_record_count: companies
                    .iter()
                    .filter(|row| row.observed_monthly_revenue_crore.is_some())
                    .count(),
                expense_record_count: companies
                    .iter()
                    .filter(|row| row.observed_monthly_expenses_crore.is_some())
                    .count(),
                pbt_record_count: companies
                    .iter()
                    .filter(|row| row.observed_monthly_profit_before_tax_crore.is_some())
                    .count(),
                observed_monthly_revenue_total_crore: sum(companies
                    .iter()
                    .map(|row| row.observed_monthly_revenue_crore)
                    .collect()),
                scenario_monthly_revenue_total_crore: sum(companies
                    .iter()
                    .map(|row| row.scenario_monthly_revenue_crore)
                    .collect()),
                observed_monthly_expenses_total_crore: sum(companies
                    .iter()
                    .map(|row| row.observed_monthly_expenses_crore)
                    .collect()),
                scenario_monthly_expenses_total_crore: sum(companies
                    .iter()
                    .map(|row| row.scenario_monthly_expenses_crore)
                    .collect()),
                observed_monthly_pbt_total_crore: sum(companies
                    .iter()
                    .map(|row| row.observed_monthly_profit_before_tax_crore)
                    .collect()),
                scenario_monthly_pbt_total_crore: sum(companies
                    .iter()
                    .map(|row| row.scenario_monthly_profit_before_tax_crore)
                    .collect()),
            }
        })
        .collect()
}

#[derive(Debug, Clone, Copy, Default)]
struct CompanyContractStatistics {
    disclosure_count: usize,
    value_count: usize,
    value_crore: Option<f64>,
    execution_proxy_monthly_crore: Option<f64>,
}

fn contract_statistics(
    panel: &ListedCompanyContractPanel,
) -> BTreeMap<String, CompanyContractStatistics> {
    const RUPEES_PER_CRORE: f64 = 10_000_000.0;
    const DAYS_PER_MONTH: f64 = 30.4375;
    let mut output = BTreeMap::<String, CompanyContractStatistics>::new();
    for disclosure in &panel.disclosures {
        if !is_new_order(disclosure) {
            continue;
        }
        let stats = output.entry(disclosure.symbol.clone()).or_default();
        stats.disclosure_count += 1;
        let value = match disclosure.contract_value_rupees {
            Some(value) if value.is_finite() && value > 0.0 => value,
            _ => continue,
        };
        if !disclosure.contract_value_unit.eq_ignore_ascii_case("INR") {
            continue;
        }
        stats.value_count += 1;
        stats.value_crore = Some(stats.value_crore.unwrap_or(0.0) + value / RUPEES_PER_CRORE);
        if disclosure.related_party.eq_ignore_ascii_case("true") {
            continue;
        }
        if let Some(days) = execution_days(&disclosure.execution_period) {
            let monthly_flow = value / RUPEES_PER_CRORE * DAYS_PER_MONTH / days;
            stats.execution_proxy_monthly_crore =
                Some(stats.execution_proxy_monthly_crore.unwrap_or(0.0) + monthly_flow);
        }
    }
    output
}

fn is_new_order(disclosure: &ListedCompanyContractDisclosure) -> bool {
    let event_type = disclosure.event_type.to_ascii_lowercase();
    disclosure.announcement_type.eq_ignore_ascii_case("new")
        && (event_type.contains("order") || event_type.contains("contract"))
}

fn execution_days(value: &str) -> Option<f64> {
    const DAYS_PER_MONTH: f64 = 30.4375;
    let lower = value.to_ascii_lowercase();
    if lower.contains(" to ") || lower.contains("-") || lower.contains("–") || lower.contains("—")
    {
        return None;
    }
    let digits: String = value
        .chars()
        .skip_while(|ch| !ch.is_ascii_digit())
        .take_while(|ch| ch.is_ascii_digit())
        .collect();
    let count = digits.parse::<f64>().ok()?;
    let unit_start = value[value.find(|ch: char| ch.is_ascii_digit())?..]
        .chars()
        .skip_while(|ch| ch.is_ascii_digit() || ch.is_whitespace() || *ch == '.')
        .take_while(|ch| ch.is_ascii_alphabetic())
        .collect::<String>()
        .to_ascii_lowercase();
    let days = if unit_start.starts_with("day") {
        count
    } else if unit_start.starts_with("week") {
        count * 7.0
    } else if unit_start.starts_with("month") {
        count * DAYS_PER_MONTH
    } else if unit_start.starts_with("year") {
        count * 365.25
    } else {
        return None;
    };
    (days > 0.0 && days <= 3650.0).then_some(days)
}

fn contract_network_impact(
    panel: &ListedCompanyContractNetworkPanel,
    buyer_symbol: Option<&str>,
    buyer_demand_change_percent: f64,
    company_revenue_change_percent: f64,
    public_order_conversion_percent: f64,
) -> ListedCompanyContractNetworkReport {
    const RUPEES_PER_CRORE: f64 = 10_000_000.0;
    let mut suppliers = BTreeMap::<String, ListedCompanyContractNetworkSupplierImpact>::new();
    let mut value_crore = 0.0;
    let mut value_count = 0;
    let mut monthly_flow_crore = 0.0;
    let mut execution_count = 0;
    let distinct_suppliers = panel
        .links
        .iter()
        .map(|link| link.supplier_isin.as_str())
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    let distinct_buyers = panel
        .links
        .iter()
        .map(|link| link.buyer_isin.as_str())
        .collect::<std::collections::BTreeSet<_>>()
        .len();

    for link in &panel.links {
        let amount = match (
            link.contract_value_rupees,
            link.contract_value_unit.eq_ignore_ascii_case("INR"),
        ) {
            (Some(value), true) if value > 0.0 => value / RUPEES_PER_CRORE,
            _ => continue,
        };
        value_crore += amount;
        value_count += 1;
        let flow = match (
            link.monthly_execution_flow_rupees,
            link.related_party.as_str(),
        ) {
            (Some(value), "false") if value > 0.0 => value / RUPEES_PER_CRORE,
            _ => continue,
        };
        monthly_flow_crore += flow;
        execution_count += 1;
        let Some(buyer_symbol) = buyer_symbol else {
            continue;
        };
        if !link.buyer_symbol.eq_ignore_ascii_case(buyer_symbol) {
            continue;
        }
        let scenario_delta = flow * public_order_conversion_percent / 100.0
            * (1.0 + company_revenue_change_percent / 100.0)
            * buyer_demand_change_percent
            / 100.0;
        let exposure = suppliers
            .entry(link.supplier_symbol.clone())
            .or_insert_with(|| ListedCompanyContractNetworkSupplierImpact {
                supplier_symbol: link.supplier_symbol.clone(),
                supplier_name: link.supplier_name.clone(),
                linked_contract_count: 0,
                selected_buyer_monthly_order_flow_crore: 0.0,
                scenario_supplier_revenue_change_crore: 0.0,
                source_xbrl_urls: Vec::new(),
            });
        exposure.linked_contract_count += 1;
        exposure.selected_buyer_monthly_order_flow_crore += flow;
        exposure.scenario_supplier_revenue_change_crore += scenario_delta;
        exposure.source_xbrl_urls.push(link.source_xbrl_url.clone());
    }

    let scenario_change = buyer_symbol.map(|_| {
        suppliers
            .values()
            .map(|impact| impact.scenario_supplier_revenue_change_crore)
            .sum()
    });
    ListedCompanyContractNetworkReport {
        observed_exact_match_relationship_count: panel.links.len(),
        relationships_with_cross_checked_inr_value: value_count,
        relationships_with_value_duration_and_non_related_party_status: execution_count,
        distinct_supplier_count: distinct_suppliers,
        distinct_buyer_count: distinct_buyers,
        cross_checked_contract_value_crore: (value_count > 0).then_some(value_crore),
        execution_proxy_monthly_crore: (execution_count > 0).then_some(monthly_flow_crore),
        shocked_buyer_symbol: buyer_symbol.map(str::to_ascii_uppercase),
        buyer_demand_change_percent,
        public_order_conversion_percent,
        direct_supplier_revenue_change_crore: scenario_change,
        scope_note: "One-hop sensitivity on cross-checked, disclosed order execution flows. Exact-name links only; no repeat-order or further-cascade behavior is inferred.".into(),
        supplier_impacts: suppliers.into_values().collect(),
    }
}

fn total_option(values: impl Iterator<Item = Option<f64>>) -> Option<f64> {
    let collected = values.flatten().collect::<Vec<_>>();
    (!collected.is_empty()).then(|| collected.into_iter().sum())
}

#[derive(Debug, Clone, Copy, Default)]
struct CompanyHistoryStatistics {
    period_count: usize,
    growth_count: usize,
    median_revenue_growth_percent: Option<f64>,
    median_pbt_margin_percent: Option<f64>,
}

fn history_statistics(
    panel: &ListedCompanyAnnualFinancialPanel,
    latest_filing_period_by_symbol: &BTreeMap<String, String>,
) -> BTreeMap<String, CompanyHistoryStatistics> {
    let mut by_symbol: BTreeMap<String, Vec<&economic_data::ListedCompanyAnnualFinancialSnapshot>> =
        BTreeMap::new();
    for row in &panel.observations {
        by_symbol.entry(row.symbol.clone()).or_default().push(row);
    }

    by_symbol
        .into_iter()
        .map(|(symbol, mut rows)| {
            if let Some(latest) = latest_filing_period_by_symbol.get(&symbol) {
                let latest_year = latest.get(..4).and_then(|year| year.parse::<i32>().ok());
                if let Some(latest_year) = latest_year {
                    rows.retain(|row| {
                        row.period_end
                            .get(..4)
                            .and_then(|year| year.parse::<i32>().ok())
                            .is_some_and(|year| (latest_year - 5..=latest_year).contains(&year))
                    });
                }
            }
            rows.sort_by(|left, right| left.period_end.cmp(&right.period_end));
            let recent = rows.iter().rev().take(5).copied().collect::<Vec<_>>();
            let growth = recent
                .iter()
                .filter_map(|row| row.revenue_yoy_change_percent)
                .filter(|value| value.is_finite() && (-95.0..=500.0).contains(value))
                .collect::<Vec<_>>();
            let margins = recent
                .iter()
                .filter_map(
                    |row| match (row.profit_before_tax_rupees, row.revenue_rupees) {
                        (Some(profit), Some(revenue)) if revenue > 0.0 => {
                            let value = profit / revenue * 100.0;
                            value.is_finite().then_some(value)
                        }
                        _ => None,
                    },
                )
                .collect::<Vec<_>>();
            let stats = CompanyHistoryStatistics {
                period_count: rows.len(),
                growth_count: growth.len(),
                median_revenue_growth_percent: median(growth),
                median_pbt_margin_percent: median(margins),
            };
            (symbol, stats)
        })
        .collect()
}

fn median(mut values: Vec<f64>) -> Option<f64> {
    values.retain(|value| value.is_finite());
    if values.is_empty() {
        return None;
    }
    values.sort_by(f64::total_cmp);
    let middle = values.len() / 2;
    if values.len() % 2 == 0 {
        Some((values[middle - 1] + values[middle]) / 2.0)
    } else {
        Some(values[middle])
    }
}

fn pbt_total_for_full_panel(panel: &ListedCompanyFinancialPanel) -> f64 {
    const RUPEES_PER_CRORE: f64 = 10_000_000.0;
    const DAYS_PER_MONTH: f64 = 30.4375;
    panel
        .companies
        .iter()
        .filter_map(|filing| {
            Some(
                filing.profit_before_tax_rupees? as f64 * DAYS_PER_MONTH
                    / filing.report_period_days as f64
                    / RUPEES_PER_CRORE,
            )
            .filter(|_| filing.revenue_rupees.is_some() && filing.total_expenses_rupees.is_some())
        })
        .sum()
}
