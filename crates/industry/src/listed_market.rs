//! Apply explicit market-wide scenario shocks to actual listed-equity EOD data.

use economic_data::ListedMarketData;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ListedMarketScenario {
    pub uniform_price_shock_percent: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListedSecurityScenarioResult {
    pub trade_date: String,
    pub isin: String,
    pub company_name: String,
    pub exchange: String,
    pub symbol: String,
    pub series: String,
    pub actual_close_paise: u64,
    pub previous_close_paise: u64,
    pub actual_return_percent: Option<f64>,
    pub scenario_close_paise: u64,
    pub scenario_return_percent: Option<f64>,
    pub volume_shares: u64,
    pub observed_turnover_paise: u64,
    pub trade_count: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListedMarketScenarioReport {
    pub snapshot_date: String,
    pub listed_security_count: usize,
    pub quote_observation_count: usize,
    pub securities_without_quote_on_snapshot_date: usize,
    pub total_observed_turnover_paise: u128,
    pub turnover_weighted_actual_return_percent: Option<f64>,
    pub turnover_weighted_scenario_return_percent: Option<f64>,
    pub shock_percent: f64,
    pub observations: Vec<ListedSecurityScenarioResult>,
}

#[derive(Debug, Error, PartialEq)]
pub enum ListedMarketError {
    #[error("uniform price shock must be finite and between -99 and 500 percent")]
    InvalidShock,
    #[error("turnover overflow while aggregating listed-market observations")]
    TurnoverOverflow,
    #[error("scenario price overflow for ISIN {0}")]
    PriceOverflow(String),
}

pub fn simulate_listed_market(
    market: &ListedMarketData,
    scenario: ListedMarketScenario,
) -> Result<ListedMarketScenarioReport, ListedMarketError> {
    if !scenario.uniform_price_shock_percent.is_finite()
        || !(-99.0..=500.0).contains(&scenario.uniform_price_shock_percent)
    {
        return Err(ListedMarketError::InvalidShock);
    }
    let security_names: std::collections::BTreeMap<_, _> = market
        .securities
        .iter()
        .map(|security| (security.isin.as_str(), security.security_name.as_str()))
        .collect();
    let snapshot_date = market
        .quotes
        .iter()
        .map(|quote| quote.trade_date.as_str())
        .max()
        .unwrap_or_default()
        .to_owned();
    let quotes: Vec<_> = market
        .quotes
        .iter()
        .filter(|quote| quote.trade_date == snapshot_date)
        .collect();
    let mut observations = Vec::with_capacity(quotes.len());
    let mut turnover_total = 0_u128;
    let mut weighted_actual = 0.0_f64;
    let mut weighted_scenario = 0.0_f64;
    let mut return_weight = 0_u128;

    for quote in quotes {
        let scenario_close_float =
            quote.close_paise as f64 * (1.0 + scenario.uniform_price_shock_percent / 100.0);
        if !scenario_close_float.is_finite() || scenario_close_float > u64::MAX as f64 {
            return Err(ListedMarketError::PriceOverflow(quote.isin.clone()));
        }
        let scenario_close = scenario_close_float.round().max(1.0) as u64;
        let actual_return = (quote.previous_close_paise > 0)
            .then(|| (quote.close_paise as f64 / quote.previous_close_paise as f64 - 1.0) * 100.0);
        let scenario_return = (quote.previous_close_paise > 0)
            .then(|| (scenario_close as f64 / quote.previous_close_paise as f64 - 1.0) * 100.0);
        turnover_total = turnover_total
            .checked_add(u128::from(quote.turnover_paise))
            .ok_or(ListedMarketError::TurnoverOverflow)?;
        if let (Some(actual), Some(projected)) = (actual_return, scenario_return) {
            let weight = u128::from(quote.turnover_paise);
            weighted_actual += actual * weight as f64;
            weighted_scenario += projected * weight as f64;
            return_weight = return_weight
                .checked_add(weight)
                .ok_or(ListedMarketError::TurnoverOverflow)?;
        }
        observations.push(ListedSecurityScenarioResult {
            trade_date: quote.trade_date.clone(),
            isin: quote.isin.clone(),
            company_name: security_names
                .get(quote.isin.as_str())
                .copied()
                .unwrap_or("")
                .to_owned(),
            exchange: quote.exchange.clone(),
            symbol: quote.symbol.clone(),
            series: quote.series.clone(),
            actual_close_paise: quote.close_paise,
            previous_close_paise: quote.previous_close_paise,
            actual_return_percent: actual_return,
            scenario_close_paise: scenario_close,
            scenario_return_percent: scenario_return,
            volume_shares: quote.volume,
            observed_turnover_paise: quote.turnover_paise,
            trade_count: quote.trade_count,
        });
    }
    let quoted_isins: std::collections::BTreeSet<_> = observations
        .iter()
        .map(|observation| observation.isin.as_str())
        .collect();
    let available_securities: std::collections::BTreeSet<_> = market
        .securities
        .iter()
        .map(|security| security.isin.as_str())
        .collect();
    Ok(ListedMarketScenarioReport {
        snapshot_date,
        listed_security_count: market.securities.len(),
        quote_observation_count: observations.len(),
        securities_without_quote_on_snapshot_date: available_securities
            .difference(&quoted_isins)
            .count(),
        total_observed_turnover_paise: turnover_total,
        turnover_weighted_actual_return_percent: (return_weight > 0)
            .then_some(weighted_actual / return_weight as f64),
        turnover_weighted_scenario_return_percent: (return_weight > 0)
            .then_some(weighted_scenario / return_weight as f64),
        shock_percent: scenario.uniform_price_shock_percent,
        observations,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use economic_data::{ListedMarketQuote, ListedSecurityRecord};

    fn market_data() -> ListedMarketData {
        ListedMarketData {
            securities: vec![
                ListedSecurityRecord {
                    isin: "INE000A01000".into(),
                    security_name: "Issuer A".into(),
                    nse_symbol: "AAA".into(),
                    nse_series: "EQ".into(),
                    nse_listing_date: String::new(),
                    nse_face_value_rupees: "10".into(),
                    bse_symbol: "AAA".into(),
                    bse_series: "A".into(),
                    bse_security_code: "500001".into(),
                    listed_on_nse: true,
                    listed_on_bse: true,
                    as_of_date: "2026-12-10".into(),
                },
                ListedSecurityRecord {
                    isin: "INE000B01000".into(),
                    security_name: "Issuer B".into(),
                    nse_symbol: String::new(),
                    nse_series: String::new(),
                    nse_listing_date: String::new(),
                    nse_face_value_rupees: String::new(),
                    bse_symbol: "BBB".into(),
                    bse_series: "B".into(),
                    bse_security_code: "500002".into(),
                    listed_on_nse: false,
                    listed_on_bse: true,
                    as_of_date: "2026-12-10".into(),
                },
            ],
            quotes: vec![ListedMarketQuote {
                trade_date: "2026-12-10".into(),
                isin: "INE000A01000".into(),
                exchange: "NSE".into(),
                symbol: "AAA".into(),
                series: "EQ".into(),
                open_paise: 9_500,
                high_paise: 10_500,
                low_paise: 9_000,
                close_paise: 10_000,
                previous_close_paise: 9_000,
                volume: 100,
                turnover_paise: 1_000_000,
                trade_count: 10,
            }],
        }
    }

    #[test]
    fn applies_scenario_to_every_actual_quote_and_keeps_unquoted_listings_missing() {
        let report = simulate_listed_market(
            &market_data(),
            ListedMarketScenario {
                uniform_price_shock_percent: -10.0,
            },
        )
        .unwrap();
        assert_eq!(report.listed_security_count, 2);
        assert_eq!(report.quote_observation_count, 1);
        assert_eq!(report.securities_without_quote_on_snapshot_date, 1);
        assert_eq!(report.observations[0].actual_close_paise, 10_000);
        assert_eq!(report.observations[0].scenario_close_paise, 9_000);
        assert!(
            (report.observations[0].actual_return_percent.unwrap() - (100.0 / 9.0)).abs() < 1e-12
        );
        assert_eq!(report.total_observed_turnover_paise, 1_000_000);
    }

    #[test]
    fn rejects_non_finite_and_unbounded_market_shocks() {
        assert_eq!(
            simulate_listed_market(
                &market_data(),
                ListedMarketScenario {
                    uniform_price_shock_percent: f64::NAN
                }
            )
            .unwrap_err(),
            ListedMarketError::InvalidShock
        );
        assert_eq!(
            simulate_listed_market(
                &market_data(),
                ListedMarketScenario {
                    uniform_price_shock_percent: -100.0
                }
            )
            .unwrap_err(),
            ListedMarketError::InvalidShock
        );
    }
}
