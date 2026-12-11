//! India industry-level input-output simulation using MoSPI Supply and Use
//! Table coefficients. This models sector flows, not firm-to-firm contracts.

use std::collections::BTreeMap;

use economic_data::IndiaSupplyUseTable;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InputOutputShock {
    /// Industry whose derived final demand is changed.
    pub industry: String,
    /// Percentage change to the industry's final demand, bounded to [-100, 500].
    pub final_demand_change_percent: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IndustryOutputImpact {
    pub industry: String,
    pub baseline_output_crore: f64,
    pub scenario_output_crore: f64,
    pub change_crore: f64,
    pub change_percent: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InputOutputReport {
    pub reference_year: String,
    pub industry_count: usize,
    pub coefficients_used: usize,
    pub shock_industry: String,
    pub final_demand_change_percent: f64,
    pub baseline_output_total_crore: f64,
    pub scenario_output_total_crore: f64,
    pub total_output_change_crore: f64,
    pub total_output_change_percent: f64,
    pub outputs: Vec<IndustryOutputImpact>,
}

#[derive(Debug, Error, PartialEq)]
pub enum InputOutputError {
    #[error("final-demand shock must be finite and between -100 and 500 percent")]
    InvalidShock,
    #[error("unknown industry in final-demand shock: {0}")]
    UnknownIndustry(String),
    #[error("invalid input-output matrix: {0}")]
    InvalidData(String),
    #[error("input-output model did not converge")]
    NoConvergence,
}

pub fn simulate_input_output_shock(
    table: &IndiaSupplyUseTable,
    shock: InputOutputShock,
) -> Result<InputOutputReport, InputOutputError> {
    if !shock.final_demand_change_percent.is_finite()
        || !(-100.0..=500.0).contains(&shock.final_demand_change_percent)
    {
        return Err(InputOutputError::InvalidShock);
    }
    let names: Vec<_> = table
        .industries
        .iter()
        .map(|row| row.industry.clone())
        .collect();
    let n = names.len();
    if n == 0 || table.coefficients.len() != n * n {
        return Err(InputOutputError::InvalidData(
            "coefficient matrix must be square and match the industry list".into(),
        ));
    }
    let industry_index: BTreeMap<_, _> = names
        .iter()
        .enumerate()
        .map(|(index, name)| (name.as_str(), index))
        .collect();
    let Some(&shock_index) = industry_index.get(shock.industry.as_str()) else {
        return Err(InputOutputError::UnknownIndustry(shock.industry));
    };

    let mut matrix = vec![vec![0.0_f64; n]; n];
    let mut seen = vec![false; n * n];
    for coefficient in &table.coefficients {
        let Some(&supplier) = industry_index.get(coefficient.supplier_industry.as_str()) else {
            return Err(InputOutputError::InvalidData(format!(
                "unknown supplier industry {}",
                coefficient.supplier_industry
            )));
        };
        let Some(&buyer) = industry_index.get(coefficient.buyer_industry.as_str()) else {
            return Err(InputOutputError::InvalidData(format!(
                "unknown buyer industry {}",
                coefficient.buyer_industry
            )));
        };
        let flat = supplier * n + buyer;
        if seen[flat]
            || !coefficient.input_coefficient.is_finite()
            || coefficient.input_coefficient < -1e-10
        {
            return Err(InputOutputError::InvalidData(
                "duplicate or invalid input coefficient".into(),
            ));
        }
        seen[flat] = true;
        matrix[supplier][buyer] = coefficient.input_coefficient.max(0.0);
    }
    if seen.iter().any(|value| !value) {
        return Err(InputOutputError::InvalidData(
            "coefficient matrix contains missing supplier-buyer pairs".into(),
        ));
    }

    let mut baseline = vec![0.0; n];
    let mut final_demand = vec![0.0; n];
    for (index, row) in table.industries.iter().enumerate() {
        if !row.gross_output_crore.is_finite()
            || row.gross_output_crore <= 0.0
            || !row.derived_final_demand_crore.is_finite()
            || row.derived_final_demand_crore < -1e-6
        {
            return Err(InputOutputError::InvalidData(format!(
                "invalid output or final demand for {}",
                row.industry
            )));
        }
        baseline[index] = row.gross_output_crore;
        final_demand[index] = row.derived_final_demand_crore.max(0.0);
    }

    let reconstructed = one_step(&matrix, &final_demand, &baseline);
    let scale = baseline.iter().copied().fold(1.0_f64, f64::max);
    if reconstructed
        .iter()
        .zip(&baseline)
        .any(|(modeled, observed)| (modeled - observed).abs() > scale * 1e-7)
    {
        return Err(InputOutputError::InvalidData(
            "baseline output does not reconcile with the imported coefficients".into(),
        ));
    }

    final_demand[shock_index] *= 1.0 + shock.final_demand_change_percent / 100.0;
    let scenario = solve_leontief(&matrix, &final_demand, &baseline)?;
    let outputs: Vec<_> = names
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let change = scenario[index] - baseline[index];
            IndustryOutputImpact {
                industry: name.clone(),
                baseline_output_crore: baseline[index],
                scenario_output_crore: scenario[index],
                change_crore: change,
                change_percent: change / baseline[index] * 100.0,
            }
        })
        .collect();
    let baseline_total: f64 = baseline.iter().sum();
    let scenario_total: f64 = scenario.iter().sum();

    Ok(InputOutputReport {
        reference_year: table.reference_year.clone(),
        industry_count: n,
        coefficients_used: table.coefficients.len(),
        shock_industry: shock.industry,
        final_demand_change_percent: shock.final_demand_change_percent,
        baseline_output_total_crore: baseline_total,
        scenario_output_total_crore: scenario_total,
        total_output_change_crore: scenario_total - baseline_total,
        total_output_change_percent: (scenario_total / baseline_total - 1.0) * 100.0,
        outputs,
    })
}

fn one_step(matrix: &[Vec<f64>], demand: &[f64], output: &[f64]) -> Vec<f64> {
    demand
        .iter()
        .enumerate()
        .map(|(supplier, final_use)| {
            final_use
                + matrix[supplier]
                    .iter()
                    .zip(output)
                    .map(|(coefficient, buyer_output)| coefficient * buyer_output)
                    .sum::<f64>()
        })
        .collect()
}

fn solve_leontief(
    matrix: &[Vec<f64>],
    demand: &[f64],
    initial: &[f64],
) -> Result<Vec<f64>, InputOutputError> {
    let scale = initial.iter().copied().fold(1.0_f64, f64::max);
    let tolerance = scale * 1e-10;
    let mut output = initial.to_vec();
    for _ in 0..100_000 {
        let next = one_step(matrix, demand, &output);
        if next
            .iter()
            .zip(&output)
            .map(|(left, right)| (left - right).abs())
            .fold(0.0_f64, f64::max)
            <= tolerance
        {
            return Ok(next);
        }
        output = next;
    }
    Err(InputOutputError::NoConvergence)
}

#[cfg(test)]
mod tests {
    use super::*;
    use economic_data::{SutIndustryCoefficient, SutIndustryOutput};

    fn table() -> IndiaSupplyUseTable {
        let industries = vec![
            SutIndustryOutput {
                reference_year: "2023-24".into(),
                industry: "Upstream".into(),
                gross_output_crore: 100.0,
                domestic_intermediate_sales_crore: 30.0,
                balanced_domestic_intermediate_sales_crore: 30.0,
                intermediate_consumption_crore: 20.0,
                derived_final_demand_crore: 70.0,
                gva_production_approach_crore: 70.0,
                compensation_employees_crore: 20.0,
            },
            SutIndustryOutput {
                reference_year: "2023-24".into(),
                industry: "Downstream".into(),
                gross_output_crore: 100.0,
                domestic_intermediate_sales_crore: 10.0,
                balanced_domestic_intermediate_sales_crore: 10.0,
                intermediate_consumption_crore: 20.0,
                derived_final_demand_crore: 90.0,
                gva_production_approach_crore: 60.0,
                compensation_employees_crore: 15.0,
            },
        ];
        let values = [
            ("Upstream", "Upstream", 0.1),
            ("Upstream", "Downstream", 0.2),
            ("Downstream", "Upstream", 0.1),
            ("Downstream", "Downstream", 0.0),
        ];
        let coefficients = values
            .into_iter()
            .map(
                |(supplier, buyer, input_coefficient)| SutIndustryCoefficient {
                    reference_year: "2023-24".into(),
                    supplier_industry: supplier.into(),
                    buyer_industry: buyer.into(),
                    intermediate_input_crore: input_coefficient * 100.0,
                    buyer_gross_output_crore: 100.0,
                    input_coefficient,
                },
            )
            .collect();
        IndiaSupplyUseTable {
            reference_year: "2023-24".into(),
            coefficients,
            industries,
        }
    }

    #[test]
    fn zero_shock_reconstructs_baseline_and_negative_demand_propagates_upstream() {
        let table = table();
        let baseline = simulate_input_output_shock(
            &table,
            InputOutputShock {
                industry: "Downstream".into(),
                final_demand_change_percent: 0.0,
            },
        )
        .unwrap();
        assert!(baseline
            .outputs
            .iter()
            .all(|row| (row.scenario_output_crore - 100.0).abs() < 1e-6));

        let shocked = simulate_input_output_shock(
            &table,
            InputOutputShock {
                industry: "Downstream".into(),
                final_demand_change_percent: -20.0,
            },
        )
        .unwrap();
        assert!(shocked.outputs[0].scenario_output_crore < 100.0);
        assert!(shocked.outputs[1].scenario_output_crore < 100.0);
    }

    #[test]
    fn rejects_unknown_sectors_and_unbounded_shocks() {
        assert_eq!(
            simulate_input_output_shock(
                &table(),
                InputOutputShock {
                    industry: "missing".into(),
                    final_demand_change_percent: 0.0,
                }
            )
            .unwrap_err(),
            InputOutputError::UnknownIndustry("missing".into())
        );
        assert_eq!(
            simulate_input_output_shock(
                &table(),
                InputOutputShock {
                    industry: "Downstream".into(),
                    final_demand_change_percent: -100.1,
                }
            )
            .unwrap_err(),
            InputOutputError::InvalidShock
        );
    }
}
