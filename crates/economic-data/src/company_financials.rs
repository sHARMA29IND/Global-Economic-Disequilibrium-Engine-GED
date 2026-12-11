//! Actual listed-company financial results normalized from exchange XBRL filings.

use std::{collections::BTreeSet, path::Path};

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListedCompanyFinancialSnapshot {
    pub symbol: String,
    pub isin: String,
    pub company_name: String,
    pub listing_exchange: String,
    pub nse_series: String,
    pub report_period_start: String,
    pub report_period_end: String,
    pub report_period_days: u32,
    pub filing_created_at: String,
    pub filing_scope: String,
    pub audited_status: String,
    pub revision_status: String,
    pub filing_currency: String,
    pub rounding_level: String,
    pub source_filing_url: String,
    pub source_xbrl_url: String,
    pub numeric_fact_count: usize,
    pub revenue_rupees: Option<i64>,
    pub other_income_rupees: Option<i64>,
    pub total_income_rupees: Option<i64>,
    pub total_expenses_rupees: Option<i64>,
    pub profit_before_tax_rupees: Option<i64>,
    pub tax_expense_rupees: Option<i64>,
    pub net_profit_rupees: Option<i64>,
    pub employee_benefit_expense_rupees: Option<i64>,
    pub materials_consumed_rupees: Option<i64>,
    pub stock_purchases_rupees: Option<i64>,
    pub finance_costs_rupees: Option<i64>,
    pub depreciation_rupees: Option<i64>,
    pub total_assets_rupees: Option<i64>,
    pub current_assets_rupees: Option<i64>,
    pub total_liabilities_rupees: Option<i64>,
    pub equity_rupees: Option<i64>,
    pub current_borrowings_rupees: Option<i64>,
    pub noncurrent_borrowings_rupees: Option<i64>,
    pub cash_and_equivalents_rupees: Option<i64>,
    pub inventories_rupees: Option<i64>,
    pub trade_receivables_rupees: Option<i64>,
    pub trade_payables_rupees: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedCompanyFinancialPanel {
    pub companies: Vec<ListedCompanyFinancialSnapshot>,
}

#[derive(Debug, Error)]
pub enum CompanyFinancialDataError {
    #[error("company-financial CSV error: {0}")]
    Csv(#[from] csv::Error),
    #[error("company-financial data I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("company-financial data is invalid: {0}")]
    Invalid(String),
}

pub fn load_listed_company_financials(
    path: impl AsRef<Path>,
) -> Result<ListedCompanyFinancialPanel, CompanyFinancialDataError> {
    let mut reader = csv::Reader::from_path(path)?;
    let mut companies = Vec::new();
    let mut symbols = BTreeSet::new();
    for result in reader.deserialize() {
        let company: ListedCompanyFinancialSnapshot = result?;
        if company.symbol.trim().is_empty()
            || company.isin.trim().is_empty()
            || company.company_name.trim().is_empty()
            || company.report_period_start.trim().is_empty()
            || company.report_period_end.trim().is_empty()
            || company.report_period_days == 0
            || company.source_xbrl_url.trim().is_empty()
        {
            return Err(CompanyFinancialDataError::Invalid(format!(
                "incomplete financial filing metadata for {}",
                company.symbol
            )));
        }
        if !symbols.insert(company.symbol.clone()) {
            return Err(CompanyFinancialDataError::Invalid(format!(
                "multiple selected filings for NSE symbol {}",
                company.symbol
            )));
        }
        companies.push(company);
    }
    if companies.is_empty() {
        return Err(CompanyFinancialDataError::Invalid(
            "company-financial panel is empty".into(),
        ));
    }
    companies.sort_by(|a, b| a.symbol.cmp(&b.symbol));
    Ok(ListedCompanyFinancialPanel { companies })
}
