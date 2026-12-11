//! Typed ingestion for India's official product-by-industry Supply and Use
//! Table input coefficients.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SutIndustryCoefficient {
    pub reference_year: String,
    pub supplier_industry: String,
    pub buyer_industry: String,
    pub intermediate_input_crore: f64,
    pub buyer_gross_output_crore: f64,
    pub input_coefficient: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SutIndustryOutput {
    pub reference_year: String,
    pub industry: String,
    pub gross_output_crore: f64,
    pub domestic_intermediate_sales_crore: f64,
    pub balanced_domestic_intermediate_sales_crore: f64,
    pub intermediate_consumption_crore: f64,
    pub derived_final_demand_crore: f64,
    pub gva_production_approach_crore: f64,
    pub compensation_employees_crore: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct IndiaSupplyUseTable {
    pub reference_year: String,
    pub coefficients: Vec<SutIndustryCoefficient>,
    pub industries: Vec<SutIndustryOutput>,
}

#[derive(Debug, Error)]
pub enum SutDataError {
    #[error("Supply and Use Table CSV error: {0}")]
    Csv(#[from] csv::Error),
    #[error("Supply and Use Table I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Supply and Use Table data is invalid: {0}")]
    Invalid(String),
}

pub fn load_india_supply_use_table(
    coefficient_path: impl AsRef<Path>,
    industry_path: impl AsRef<Path>,
) -> Result<IndiaSupplyUseTable, SutDataError> {
    let mut coefficient_reader = csv::Reader::from_path(coefficient_path)?;
    let mut coefficients = Vec::new();
    let mut years = BTreeSet::new();
    let mut industry_names = BTreeSet::new();
    let mut pairs = BTreeSet::new();
    for result in coefficient_reader.deserialize() {
        let row: SutIndustryCoefficient = result?;
        if row.reference_year.trim().is_empty()
            || row.supplier_industry.trim().is_empty()
            || row.buyer_industry.trim().is_empty()
            || !row.intermediate_input_crore.is_finite()
            || row.intermediate_input_crore < -1e-8
            || !row.buyer_gross_output_crore.is_finite()
            || row.buyer_gross_output_crore <= 0.0
            || !row.input_coefficient.is_finite()
            || row.input_coefficient < -1e-10
        {
            return Err(SutDataError::Invalid(format!(
                "invalid coefficient row {} -> {}",
                row.supplier_industry, row.buyer_industry
            )));
        }
        years.insert(row.reference_year.clone());
        industry_names.insert(row.supplier_industry.clone());
        industry_names.insert(row.buyer_industry.clone());
        if !pairs.insert((row.supplier_industry.clone(), row.buyer_industry.clone())) {
            return Err(SutDataError::Invalid(format!(
                "duplicate coefficient {} -> {}",
                row.supplier_industry, row.buyer_industry
            )));
        }
        coefficients.push(row);
    }

    let mut industry_reader = csv::Reader::from_path(industry_path)?;
    let mut industries = Vec::new();
    let mut industry_years = BTreeSet::new();
    let mut outputs = BTreeMap::new();
    for result in industry_reader.deserialize() {
        let row: SutIndustryOutput = result?;
        if row.reference_year.trim().is_empty()
            || row.industry.trim().is_empty()
            || !row.gross_output_crore.is_finite()
            || row.gross_output_crore <= 0.0
            || !row.derived_final_demand_crore.is_finite()
            || row.derived_final_demand_crore < -1e-6
        {
            return Err(SutDataError::Invalid(format!(
                "invalid output row for {}",
                row.industry
            )));
        }
        industry_years.insert(row.reference_year.clone());
        if outputs
            .insert(row.industry.clone(), row.gross_output_crore)
            .is_some()
        {
            return Err(SutDataError::Invalid(format!(
                "duplicate industry output {}",
                row.industry
            )));
        }
        industries.push(row);
    }

    if years.len() != 1 || industry_years != years {
        return Err(SutDataError::Invalid(
            "coefficient and output files must have one matching reference year".into(),
        ));
    }
    if industries.len() != 67 || industry_names.len() != 67 {
        return Err(SutDataError::Invalid(format!(
            "expected 67 industries, found {} output rows and {} coefficient names",
            industries.len(),
            industry_names.len()
        )));
    }
    if coefficients.len() != 67 * 67 || pairs.len() != 67 * 67 {
        return Err(SutDataError::Invalid(format!(
            "expected a complete 67 x 67 coefficient matrix, found {} rows",
            coefficients.len()
        )));
    }
    for row in &coefficients {
        let expected = row.intermediate_input_crore / row.buyer_gross_output_crore;
        if (expected - row.input_coefficient).abs() > 1e-8 {
            return Err(SutDataError::Invalid(format!(
                "coefficient does not reconcile for {} -> {}",
                row.supplier_industry, row.buyer_industry
            )));
        }
        if !outputs.contains_key(&row.supplier_industry)
            || !outputs.contains_key(&row.buyer_industry)
        {
            return Err(SutDataError::Invalid(
                "coefficient refers to an unknown industry".into(),
            ));
        }
    }
    coefficients.sort_by(|a, b| {
        (&a.supplier_industry, &a.buyer_industry).cmp(&(&b.supplier_industry, &b.buyer_industry))
    });
    industries.sort_by(|a, b| a.industry.cmp(&b.industry));

    Ok(IndiaSupplyUseTable {
        reference_year: years.into_iter().next().expect("checked one year"),
        coefficients,
        industries,
    })
}
