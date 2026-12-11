//! Experimental multi-firm supply-network simulation (Phase 6).
//!
//! The default coefficients are scenario assumptions. The API preserves source
//! metadata so empirically estimated relationships can replace them explicitly.

use std::collections::{BTreeMap, BTreeSet};

use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelationshipEvidence {
    pub status: EvidenceStatus,
    pub source: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidenceStatus {
    Assumed,
    Estimated,
    Observed,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NetworkFirm {
    pub id: u64,
    pub name: String,
    pub sector: String,
    pub monthly_capacity_units: f64,
    pub monthly_final_demand_units: f64,
    pub unit_price_rupees: f64,
    pub variable_cost_rupees_per_unit: f64,
    pub monthly_fixed_cost_rupees: f64,
    pub opening_cash_rupees: f64,
    pub credit_limit_rupees: f64,
    pub annual_interest_rate_percent: f64,
    pub demand_elasticity: f64,
    pub competitor_price_rupees: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SupplyRelationship {
    pub supplier_id: u64,
    pub buyer_id: u64,
    /// Units of this supplier's output required per unit of buyer output.
    pub input_units_per_output: f64,
    pub evidence: RelationshipEvidence,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SectorShock {
    /// One-based simulation month.
    pub start_month: u32,
    pub sector: &'static str,
    /// Capacity change in percent, bounded to [-100, 300].
    pub capacity_change_percent: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NetworkConfig {
    pub months: u32,
    pub firms: Vec<NetworkFirm>,
    pub relationships: Vec<SupplyRelationship>,
    pub shocks: Vec<SectorShock>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FirmMonth {
    pub month: u32,
    pub firm_id: u64,
    pub output_units: f64,
    pub unmet_demand_units: f64,
    pub revenue_rupees: f64,
    pub intermediate_purchases_rupees: f64,
    pub operating_cost_rupees: f64,
    pub interest_rupees: f64,
    pub credit_drawn_rupees: f64,
    pub principal_repaid_rupees: f64,
    pub cash_end_rupees: f64,
    pub bank_debt_end_rupees: f64,
    pub defaulted: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NetworkReport {
    pub months: u32,
    pub firm_months: Vec<FirmMonth>,
    pub total_output_units: f64,
    pub total_unmet_final_demand_units: f64,
    pub peak_bank_debt_rupees: f64,
    pub defaults: Vec<u64>,
    pub all_relationships_have_evidence_metadata: bool,
}

#[derive(Debug, Error, PartialEq)]
pub enum NetworkError {
    #[error("invalid network configuration: {0}")]
    InvalidConfig(String),
    #[error("supply network contains a cycle")]
    Cycle,
    #[error("network arithmetic overflow while calculating {0}")]
    Overflow(&'static str),
}

/// Simulate linked producers in topological order. Supplier capacity is split
/// among buyers in proportion to their unconstrained input requirements.
pub fn simulate_network(config: &NetworkConfig) -> Result<NetworkReport, NetworkError> {
    validate(config)?;
    let order = topological_order(&config.firms, &config.relationships)?;
    let by_id: BTreeMap<_, _> = config.firms.iter().map(|firm| (firm.id, firm)).collect();
    let mut outgoing: BTreeMap<u64, Vec<&SupplyRelationship>> = BTreeMap::new();
    let mut incoming: BTreeMap<u64, Vec<&SupplyRelationship>> = BTreeMap::new();
    for edge in &config.relationships {
        outgoing.entry(edge.supplier_id).or_default().push(edge);
        incoming.entry(edge.buyer_id).or_default().push(edge);
    }

    let mut cash: BTreeMap<u64, f64> = config
        .firms
        .iter()
        .map(|firm| (firm.id, firm.opening_cash_rupees))
        .collect();
    let mut debt: BTreeMap<u64, f64> = config.firms.iter().map(|firm| (firm.id, 0.0)).collect();
    let mut rows = Vec::with_capacity(config.months as usize * config.firms.len());
    let mut defaults = BTreeSet::new();
    let mut peak_debt: f64 = 0.0;

    for month in 1..=config.months {
        let mut output = BTreeMap::<u64, f64>::new();
        let mut required_output = BTreeMap::<u64, f64>::new();
        let mut target_output = BTreeMap::<u64, f64>::new();
        let mut allocations = BTreeMap::<(u64, u64), f64>::new();

        // Plan upstream production from final demand before applying supply
        // constraints, so capacity without a downstream buyer is not produced.
        for firm_id in order.iter().rev() {
            let firm = by_id[firm_id];
            let shock_factor = config
                .shocks
                .iter()
                .filter(|shock| shock.sector == firm.sector && month >= shock.start_month)
                .fold(1.0, |factor, shock| {
                    factor * (1.0 + shock.capacity_change_percent / 100.0)
                });
            let capacity = firm.monthly_capacity_units * shock_factor.clamp(0.0, 4.0);
            let required = if let Some(edges) = outgoing.get(firm_id) {
                edges
                    .iter()
                    .map(|edge| target_output[&edge.buyer_id] * edge.input_units_per_output)
                    .sum()
            } else {
                elastic_demand(firm)
            };
            required_output.insert(*firm_id, required);
            target_output.insert(*firm_id, required.min(capacity));
        }

        // Propagate available output from upstream firms to downstream firms.
        for firm_id in &order {
            let unconstrained = target_output[firm_id];
            let capacity = unconstrained;

            let mut input_limit = f64::INFINITY;
            if let Some(edges) = incoming.get(firm_id) {
                for edge in edges {
                    let available = allocations
                        .get(&(edge.supplier_id, *firm_id))
                        .copied()
                        .unwrap_or(0.0);
                    input_limit = input_limit.min(available / edge.input_units_per_output);
                }
            }
            let produced = capacity.min(unconstrained).min(input_limit);
            output.insert(*firm_id, produced.max(0.0));

            if let Some(edges) = outgoing.get(firm_id) {
                let requirements: Vec<_> = edges
                    .iter()
                    .map(|edge| {
                        (
                            edge,
                            target_output[&edge.buyer_id] * edge.input_units_per_output,
                        )
                    })
                    .collect();
                let total_need: f64 = requirements.iter().map(|(_, need)| need).sum();
                for (edge, need) in requirements {
                    let allocation = if total_need == 0.0 {
                        0.0
                    } else {
                        produced * need / total_need
                    };
                    allocations.insert((*firm_id, edge.buyer_id), allocation);
                }
            }
        }

        for firm_id in &order {
            let firm = by_id[firm_id];
            let units = output[firm_id];
            let sold_units = if let Some(edges) = outgoing.get(firm_id) {
                edges
                    .iter()
                    .map(|edge| output[&edge.buyer_id] * edge.input_units_per_output)
                    .sum()
            } else {
                units
            };
            let revenue = (sold_units * firm.unit_price_rupees).round();
            let intermediate_purchases = incoming.get(firm_id).map_or(0.0, |edges| {
                edges
                    .iter()
                    .map(|edge| {
                        units
                            * edge.input_units_per_output
                            * by_id[&edge.supplier_id].unit_price_rupees
                    })
                    .sum::<f64>()
                    .round()
            });
            let operating_cost = (units * firm.variable_cost_rupees_per_unit).round()
                + intermediate_purchases
                + firm.monthly_fixed_cost_rupees;
            let prior_debt = debt[firm_id];
            let interest = (prior_debt * firm.annual_interest_rate_percent / 1200.0).round();
            let mut end_cash = cash[firm_id] + revenue - operating_cost - interest;
            let mut end_debt = prior_debt + interest;
            let shortfall = (-end_cash).max(0.0);
            let drawn = shortfall.min((firm.credit_limit_rupees - end_debt).max(0.0));
            end_cash += drawn;
            end_debt += drawn;
            let insolvent = end_cash < -1e-9 || end_debt > firm.credit_limit_rupees + 1e-9;
            let repayable = (end_cash - firm.opening_cash_rupees).max(0.0).min(end_debt);
            let repaid = if insolvent { 0.0 } else { repayable };
            end_cash -= repaid;
            end_debt -= repaid;
            if insolvent {
                defaults.insert(*firm_id);
            }
            cash.insert(*firm_id, end_cash);
            debt.insert(*firm_id, end_debt);
            peak_debt = peak_debt.max(end_debt);
            rows.push(FirmMonth {
                month,
                firm_id: *firm_id,
                output_units: units,
                unmet_demand_units: (required_output[firm_id] - units).max(0.0),
                revenue_rupees: revenue,
                intermediate_purchases_rupees: intermediate_purchases,
                operating_cost_rupees: operating_cost,
                interest_rupees: interest,
                credit_drawn_rupees: drawn,
                principal_repaid_rupees: repaid,
                cash_end_rupees: end_cash,
                bank_debt_end_rupees: end_debt,
                defaulted: insolvent,
            });
        }
    }

    let final_ids: BTreeSet<_> = config
        .firms
        .iter()
        .filter(|firm| !outgoing.contains_key(&firm.id))
        .map(|firm| firm.id)
        .collect();
    let total_output_units = rows.iter().map(|row| row.output_units).sum();
    let total_unmet_final_demand_units = rows
        .iter()
        .filter(|row| final_ids.contains(&row.firm_id))
        .map(|row| row.unmet_demand_units)
        .sum();
    Ok(NetworkReport {
        months: config.months,
        firm_months: rows,
        total_output_units,
        total_unmet_final_demand_units,
        peak_bank_debt_rupees: peak_debt,
        defaults: defaults.into_iter().collect(),
        all_relationships_have_evidence_metadata: config.relationships.iter().all(|edge| {
            edge.evidence.status == EvidenceStatus::Assumed
                || edge
                    .evidence
                    .source
                    .as_ref()
                    .is_some_and(|source| !source.trim().is_empty())
        }),
    })
}

fn elastic_demand(firm: &NetworkFirm) -> f64 {
    firm.monthly_final_demand_units
        * (firm.unit_price_rupees / firm.competitor_price_rupees).powf(-firm.demand_elasticity)
}

fn validate(config: &NetworkConfig) -> Result<(), NetworkError> {
    if config.months == 0
        || config.months > 1200
        || config.firms.is_empty()
        || config.firms.len() > 10_000
    {
        return Err(NetworkError::InvalidConfig(
            "months must be 1..=1200 and firms 1..=10000".into(),
        ));
    }
    let mut ids = BTreeSet::new();
    for firm in &config.firms {
        if !ids.insert(firm.id) {
            return Err(NetworkError::InvalidConfig(format!(
                "duplicate firm id {}",
                firm.id
            )));
        }
        let values = [
            firm.monthly_capacity_units,
            firm.monthly_final_demand_units,
            firm.unit_price_rupees,
            firm.variable_cost_rupees_per_unit,
            firm.monthly_fixed_cost_rupees,
            firm.opening_cash_rupees,
            firm.credit_limit_rupees,
            firm.annual_interest_rate_percent,
            firm.demand_elasticity,
            firm.competitor_price_rupees,
        ];
        let monetary_values = [
            firm.unit_price_rupees,
            firm.variable_cost_rupees_per_unit,
            firm.monthly_fixed_cost_rupees,
            firm.opening_cash_rupees,
            firm.credit_limit_rupees,
            firm.competitor_price_rupees,
        ];
        if firm.name.trim().is_empty()
            || firm.sector.trim().is_empty()
            || values.iter().any(|v| !v.is_finite())
            || values.iter().any(|v| v.abs() > 1.0e12)
            || monetary_values.iter().any(|v| v.fract() != 0.0)
            || firm.monthly_capacity_units < 0.0
            || firm.monthly_final_demand_units < 0.0
            || firm.unit_price_rupees <= 0.0
            || firm.variable_cost_rupees_per_unit < 0.0
            || firm.monthly_fixed_cost_rupees < 0.0
            || firm.opening_cash_rupees < 0.0
            || firm.credit_limit_rupees < 0.0
            || firm.annual_interest_rate_percent < 0.0
            || !(0.0..=5.0).contains(&firm.demand_elasticity)
            || firm.competitor_price_rupees <= 0.0
        {
            return Err(NetworkError::InvalidConfig(format!(
                "invalid values for firm {}",
                firm.id
            )));
        }
    }
    for edge in &config.relationships {
        if edge.supplier_id == edge.buyer_id
            || !ids.contains(&edge.supplier_id)
            || !ids.contains(&edge.buyer_id)
            || !edge.input_units_per_output.is_finite()
            || edge.input_units_per_output <= 0.0
            || edge.input_units_per_output > 1.0e6
            || (edge.evidence.status != EvidenceStatus::Assumed
                && edge
                    .evidence
                    .source
                    .as_ref()
                    .is_none_or(|s| s.trim().is_empty()))
        {
            return Err(NetworkError::InvalidConfig(
                "invalid supply relationship or missing evidence source".into(),
            ));
        }
    }
    for shock in &config.shocks {
        if shock.start_month == 0
            || shock.start_month > config.months
            || !shock.capacity_change_percent.is_finite()
            || !(-100.0..=300.0).contains(&shock.capacity_change_percent)
            || !config.firms.iter().any(|firm| firm.sector == shock.sector)
        {
            return Err(NetworkError::InvalidConfig("invalid sector shock".into()));
        }
    }
    Ok(())
}

fn topological_order(
    firms: &[NetworkFirm],
    edges: &[SupplyRelationship],
) -> Result<Vec<u64>, NetworkError> {
    let mut indegree: BTreeMap<u64, usize> = firms.iter().map(|firm| (firm.id, 0)).collect();
    let mut outgoing: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
    for edge in edges {
        *indegree.get_mut(&edge.buyer_id).expect("validated buyer") += 1;
        outgoing
            .entry(edge.supplier_id)
            .or_default()
            .push(edge.buyer_id);
    }
    let mut ready: BTreeSet<u64> = indegree
        .iter()
        .filter_map(|(id, degree)| (*degree == 0).then_some(*id))
        .collect();
    let mut ordered = Vec::with_capacity(firms.len());
    while let Some(id) = ready.pop_first() {
        ordered.push(id);
        if let Some(children) = outgoing.get(&id) {
            for child in children {
                let degree = indegree.get_mut(child).expect("validated child");
                *degree -= 1;
                if *degree == 0 {
                    ready.insert(*child);
                }
            }
        }
    }
    if ordered.len() != firms.len() {
        return Err(NetworkError::Cycle);
    }
    Ok(ordered)
}

/// Three-company illustrative chain. Coefficients and bank terms are explicit
/// scenario assumptions, not estimates of a real Indian industry.
pub fn india_staple_chain_demo(months: u32, shock: Option<SectorShock>) -> NetworkConfig {
    let evidence = RelationshipEvidence {
        status: EvidenceStatus::Assumed,
        source: None,
    };
    NetworkConfig {
        months,
        firms: vec![
            NetworkFirm {
                id: 1,
                name: "Grain producer".into(),
                sector: "agriculture".into(),
                monthly_capacity_units: 1000.0,
                monthly_final_demand_units: 0.0,
                unit_price_rupees: 12.0,
                variable_cost_rupees_per_unit: 8.0,
                monthly_fixed_cost_rupees: 1000.0,
                opening_cash_rupees: 30_000.0,
                credit_limit_rupees: 20_000.0,
                annual_interest_rate_percent: 12.0,
                demand_elasticity: 1.0,
                competitor_price_rupees: 12.0,
            },
            NetworkFirm {
                id: 2,
                name: "Staple processor".into(),
                sector: "processing".into(),
                monthly_capacity_units: 800.0,
                monthly_final_demand_units: 0.0,
                unit_price_rupees: 22.0,
                variable_cost_rupees_per_unit: 12.0,
                monthly_fixed_cost_rupees: 2500.0,
                opening_cash_rupees: 40_000.0,
                credit_limit_rupees: 30_000.0,
                annual_interest_rate_percent: 12.0,
                demand_elasticity: 1.0,
                competitor_price_rupees: 22.0,
            },
            NetworkFirm {
                id: 3,
                name: "Staple retailer".into(),
                sector: "retail".into(),
                monthly_capacity_units: 700.0,
                monthly_final_demand_units: 700.0,
                unit_price_rupees: 30.0,
                variable_cost_rupees_per_unit: 22.0,
                monthly_fixed_cost_rupees: 3500.0,
                opening_cash_rupees: 50_000.0,
                credit_limit_rupees: 40_000.0,
                annual_interest_rate_percent: 12.0,
                demand_elasticity: 1.0,
                competitor_price_rupees: 30.0,
            },
        ],
        relationships: vec![
            SupplyRelationship {
                supplier_id: 1,
                buyer_id: 2,
                input_units_per_output: 1.0,
                evidence: evidence.clone(),
            },
            SupplyRelationship {
                supplier_id: 2,
                buyer_id: 3,
                input_units_per_output: 1.0,
                evidence,
            },
        ],
        shocks: shock.into_iter().collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upstream_shock_propagates_to_downstream_output_and_demand() {
        let baseline = simulate_network(&india_staple_chain_demo(3, None)).unwrap();
        let shocked = simulate_network(&india_staple_chain_demo(
            3,
            Some(SectorShock {
                start_month: 2,
                sector: "agriculture",
                capacity_change_percent: -50.0,
            }),
        ))
        .unwrap();
        let baseline_retail = baseline
            .firm_months
            .iter()
            .find(|row| row.month == 2 && row.firm_id == 3)
            .unwrap();
        let shocked_retail = shocked
            .firm_months
            .iter()
            .find(|row| row.month == 2 && row.firm_id == 3)
            .unwrap();
        assert_eq!(baseline_retail.output_units, 700.0);
        assert_eq!(shocked_retail.output_units, 500.0);
        assert!(shocked_retail.unmet_demand_units > baseline_retail.unmet_demand_units);
    }

    #[test]
    fn rejects_cycles_and_records_assumption_provenance() {
        let mut config = india_staple_chain_demo(2, None);
        config.relationships.push(SupplyRelationship {
            supplier_id: 3,
            buyer_id: 1,
            input_units_per_output: 0.1,
            evidence: RelationshipEvidence {
                status: EvidenceStatus::Assumed,
                source: None,
            },
        });
        assert_eq!(simulate_network(&config).unwrap_err(), NetworkError::Cycle);
        let report = simulate_network(&india_staple_chain_demo(2, None)).unwrap();
        assert!(report.all_relationships_have_evidence_metadata);
        assert!(report.peak_bank_debt_rupees.is_finite());
    }

    #[test]
    fn working_capital_credit_is_capped_and_default_is_recorded() {
        let mut config = india_staple_chain_demo(2, None);
        let retailer = config.firms.iter_mut().find(|firm| firm.id == 3).unwrap();
        retailer.opening_cash_rupees = 0.0;
        retailer.monthly_fixed_cost_rupees = 100_000.0;
        retailer.credit_limit_rupees = 500.0;
        let report = simulate_network(&config).unwrap();
        assert!(report.defaults.contains(&3));
        assert_eq!(report.peak_bank_debt_rupees, 505.0);
        let row = report
            .firm_months
            .iter()
            .find(|row| row.month == 1 && row.firm_id == 3)
            .unwrap();
        assert_eq!(row.credit_drawn_rupees, 500.0);
        assert!(row.cash_end_rupees < 0.0);
    }
}
