//! Structured public order and contract disclosures from exchange XBRL files.

use std::{collections::BTreeSet, path::Path};

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListedCompanyContractDisclosure {
    pub symbol: String,
    pub company_name: String,
    pub isin: String,
    pub event_type: String,
    pub announcement_type: String,
    pub event_occurrence_date: String,
    pub date_reported: String,
    pub date_awarded: String,
    pub counterparty: String,
    pub counterparty_country: String,
    pub domestic_or_international: String,
    pub ordinary_course: String,
    pub contract_value_reported: String,
    pub contract_value_unit: String,
    pub contract_value_rupees_reported: Option<f64>,
    pub contract_value_rupees: Option<f64>,
    pub contract_value_normalization_basis: String,
    pub nature_of_contract: String,
    pub execution_period: String,
    pub broad_consideration: String,
    pub related_party: String,
    pub counterparty_is_listed_entity: String,
    pub counterparty_listed_entity_group_name: String,
    pub counterparty_listed_entity_group_isin: String,
    pub counterparty_listed_entity_group_symbol: String,
    pub source_xbrl_url: String,
    pub source_ixbrl_url: String,
    pub source_archive_file: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ListedCompanyContractPanel {
    pub disclosures: Vec<ListedCompanyContractDisclosure>,
}

#[derive(Debug, Error)]
pub enum CompanyContractDataError {
    #[error("company-contract CSV error: {0}")]
    Csv(#[from] csv::Error),
    #[error("company-contract data I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("company-contract data is invalid: {0}")]
    Invalid(String),
}

pub fn load_listed_company_contracts(
    path: impl AsRef<Path>,
) -> Result<ListedCompanyContractPanel, CompanyContractDataError> {
    let mut reader = csv::Reader::from_path(path)?;
    let mut disclosures = Vec::new();
    let mut urls = BTreeSet::new();
    for result in reader.deserialize() {
        let row: ListedCompanyContractDisclosure = result?;
        if row.symbol.trim().is_empty() || row.source_xbrl_url.trim().is_empty() {
            return Err(CompanyContractDataError::Invalid(
                "structured contract disclosure is missing symbol or XBRL provenance".into(),
            ));
        }
        if !urls.insert(row.source_xbrl_url.clone()) {
            return Err(CompanyContractDataError::Invalid(format!(
                "duplicate structured contract source {}",
                row.source_xbrl_url
            )));
        }
        if let Some(value) = row.contract_value_rupees {
            if !value.is_finite() || value < 0.0 {
                return Err(CompanyContractDataError::Invalid(format!(
                    "invalid disclosed contract value for {}",
                    row.symbol
                )));
            }
        }
        if let Some(value) = row.contract_value_rupees_reported {
            if !value.is_finite() || value < 0.0 {
                return Err(CompanyContractDataError::Invalid(format!(
                    "invalid raw XBRL contract value for {}",
                    row.symbol
                )));
            }
        }
        disclosures.push(row);
    }
    Ok(ListedCompanyContractPanel { disclosures })
}
