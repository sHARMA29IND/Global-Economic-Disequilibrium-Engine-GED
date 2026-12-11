//! Exact-match listed-company edges from structured NSE order disclosures.

use std::{collections::BTreeSet, path::Path};

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListedCompanyContractNetworkLink {
    pub event_occurrence_date: String,
    pub date_reported: String,
    pub event_type: String,
    pub announcement_type: String,
    pub supplier_symbol: String,
    pub supplier_name: String,
    pub supplier_isin: String,
    pub buyer_symbol: String,
    pub buyer_name: String,
    pub buyer_isin: String,
    pub counterparty_as_disclosed: String,
    pub contract_value_rupees: Option<f64>,
    pub contract_value_unit: String,
    pub contract_value_normalization_basis: String,
    pub execution_period: String,
    pub execution_days: Option<f64>,
    pub monthly_execution_flow_rupees: Option<f64>,
    pub related_party: String,
    pub ordinary_course: String,
    pub direction_basis: String,
    pub relationship_evidence: String,
    pub source_xbrl_url: String,
    pub source_ixbrl_url: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ListedCompanyContractNetworkPanel {
    pub links: Vec<ListedCompanyContractNetworkLink>,
}

#[derive(Debug, Error)]
pub enum ContractNetworkDataError {
    #[error("company-contract-network CSV error: {0}")]
    Csv(#[from] csv::Error),
    #[error("company-contract-network data I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("company-contract-network data is invalid: {0}")]
    Invalid(String),
}

pub fn load_listed_company_contract_network(
    path: impl AsRef<Path>,
) -> Result<ListedCompanyContractNetworkPanel, ContractNetworkDataError> {
    let mut reader = csv::Reader::from_path(path)?;
    let mut links = Vec::new();
    let mut urls = BTreeSet::new();
    for result in reader.deserialize() {
        let row: ListedCompanyContractNetworkLink = result?;
        if row.supplier_isin.trim().is_empty()
            || row.buyer_isin.trim().is_empty()
            || row.supplier_isin == row.buyer_isin
            || row.source_xbrl_url.trim().is_empty()
            || row.relationship_evidence.trim().is_empty()
        {
            return Err(ContractNetworkDataError::Invalid(
                "contract edge needs distinct listed companies and XBRL provenance".into(),
            ));
        }
        if !urls.insert(row.source_xbrl_url.clone()) {
            return Err(ContractNetworkDataError::Invalid(format!(
                "duplicate contract relationship source {}",
                row.source_xbrl_url
            )));
        }
        if let Some(amount) = row.contract_value_rupees {
            if !amount.is_finite() || amount <= 0.0 {
                return Err(ContractNetworkDataError::Invalid(format!(
                    "invalid cross-checked contract amount for {}",
                    row.source_xbrl_url
                )));
            }
        }
        if let Some(days) = row.execution_days {
            if !days.is_finite() || !(0.0..=3650.0).contains(&days) {
                return Err(ContractNetworkDataError::Invalid(format!(
                    "invalid execution period for {}",
                    row.source_xbrl_url
                )));
            }
        }
        if let Some(flow) = row.monthly_execution_flow_rupees {
            if !flow.is_finite() || flow <= 0.0 || row.contract_value_rupees.is_none() {
                return Err(ContractNetworkDataError::Invalid(format!(
                    "invalid contract execution flow for {}",
                    row.source_xbrl_url
                )));
            }
        }
        links.push(row);
    }
    Ok(ListedCompanyContractNetworkPanel { links })
}
