//! Observed NSE industry labels from public company announcements.

use std::{collections::BTreeSet, path::Path};

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListedCompanyIndustryClassification {
    pub symbol: String,
    pub isin: String,
    pub company_name: String,
    pub industry_label: String,
    pub classification_date: String,
    pub source_announcement_description: String,
    pub source_announcement_query_url: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ListedCompanyIndustryPanel {
    pub classifications: Vec<ListedCompanyIndustryClassification>,
}

#[derive(Debug, Error)]
pub enum CompanyIndustryDataError {
    #[error("company-industry CSV error: {0}")]
    Csv(#[from] csv::Error),
    #[error("company-industry data I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("company-industry data is invalid: {0}")]
    Invalid(String),
}

pub fn load_listed_company_industries(
    path: impl AsRef<Path>,
) -> Result<ListedCompanyIndustryPanel, CompanyIndustryDataError> {
    let mut reader = csv::Reader::from_path(path)?;
    let mut classifications = Vec::new();
    let mut symbols = BTreeSet::new();
    for result in reader.deserialize() {
        let row: ListedCompanyIndustryClassification = result?;
        if row.symbol.trim().is_empty()
            || row.isin.trim().is_empty()
            || row.industry_label.trim().is_empty()
            || row.source_announcement_query_url.trim().is_empty()
        {
            return Err(CompanyIndustryDataError::Invalid(
                "industry classification is missing issuer, label, or source".into(),
            ));
        }
        if !symbols.insert(row.symbol.clone()) {
            return Err(CompanyIndustryDataError::Invalid(format!(
                "duplicate industry classification for {}",
                row.symbol
            )));
        }
        classifications.push(row);
    }
    Ok(ListedCompanyIndustryPanel { classifications })
}
