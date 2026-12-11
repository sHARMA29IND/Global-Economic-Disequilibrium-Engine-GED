//! Historical annual company statements and observed revenue changes.

use std::{collections::BTreeSet, path::Path};

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListedCompanyAnnualFinancialSnapshot {
    pub symbol: String,
    pub isin: String,
    pub company_name: String,
    pub financial_year: String,
    pub period_end: String,
    pub filing_date: String,
    pub audited_status: String,
    pub filing_scope: String,
    pub revenue_rupees: Option<f64>,
    pub total_expenses_rupees: Option<f64>,
    pub profit_before_tax_rupees: Option<f64>,
    pub revenue_yoy_change_percent: Option<f64>,
    pub source_statement_url: String,
    pub sequence_number: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ListedCompanyAnnualFinancialPanel {
    pub observations: Vec<ListedCompanyAnnualFinancialSnapshot>,
}

#[derive(Debug, Error)]
pub enum CompanyHistoryDataError {
    #[error("company-history CSV error: {0}")]
    Csv(#[from] csv::Error),
    #[error("company-history data I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("company-history data is invalid: {0}")]
    Invalid(String),
}

pub fn load_listed_company_annual_history(
    path: impl AsRef<Path>,
) -> Result<ListedCompanyAnnualFinancialPanel, CompanyHistoryDataError> {
    let mut reader = csv::Reader::from_path(path)?;
    let mut observations = Vec::new();
    let mut keys = BTreeSet::new();
    for result in reader.deserialize() {
        let row: ListedCompanyAnnualFinancialSnapshot = result?;
        if row.symbol.trim().is_empty()
            || row.period_end.trim().is_empty()
            || row.source_statement_url.trim().is_empty()
            || (row.revenue_rupees.is_none()
                && row.total_expenses_rupees.is_none()
                && row.profit_before_tax_rupees.is_none())
        {
            return Err(CompanyHistoryDataError::Invalid(format!(
                "incomplete annual statement for {}",
                row.symbol
            )));
        }
        if !keys.insert((row.symbol.clone(), row.period_end.clone())) {
            return Err(CompanyHistoryDataError::Invalid(format!(
                "duplicate company-year statement for {} at {}",
                row.symbol, row.period_end
            )));
        }
        observations.push(row);
    }
    if observations.is_empty() {
        return Err(CompanyHistoryDataError::Invalid(
            "annual company-history panel is empty".into(),
        ));
    }
    observations.sort_by(|left, right| {
        (&left.symbol, &left.period_end).cmp(&(&right.symbol, &right.period_end))
    });
    Ok(ListedCompanyAnnualFinancialPanel { observations })
}
