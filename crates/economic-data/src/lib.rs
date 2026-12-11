use std::collections::{BTreeMap, BTreeSet};

use thiserror::Error;

pub mod listed_market;
pub use listed_market::{
    load_listed_market_data, ListedDataError, ListedMarketData, ListedMarketQuote,
    ListedSecurityRecord,
};
pub mod company_financials;
pub use company_financials::{
    load_listed_company_financials, CompanyFinancialDataError, ListedCompanyFinancialPanel,
    ListedCompanyFinancialSnapshot,
};
pub mod company_history;
pub mod company_industries;
pub use company_history::{
    load_listed_company_annual_history, CompanyHistoryDataError, ListedCompanyAnnualFinancialPanel,
    ListedCompanyAnnualFinancialSnapshot,
};
pub use company_industries::{
    load_listed_company_industries, CompanyIndustryDataError, ListedCompanyIndustryClassification,
    ListedCompanyIndustryPanel,
};
pub mod company_contract_network;
pub mod company_contracts;
pub use company_contract_network::{
    load_listed_company_contract_network, ContractNetworkDataError,
    ListedCompanyContractNetworkLink, ListedCompanyContractNetworkPanel,
};
pub use company_contracts::{
    load_listed_company_contracts, CompanyContractDataError, ListedCompanyContractDisclosure,
    ListedCompanyContractPanel,
};
pub mod supply_use;
pub use supply_use::{
    load_india_supply_use_table, IndiaSupplyUseTable, SutDataError, SutIndustryCoefficient,
    SutIndustryOutput,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MeasurementKind {
    Stock,
    Flow,
    Rate,
    Index,
    Count,
    Category,
    BehaviouralCoefficient,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Frequency {
    Daily,
    Monthly,
    EveryTwoMonths,
    Quarterly,
    Annual,
    Irregular,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParameterRole {
    StructuralInput,
    BehaviouralParameter,
    ValidationTarget,
    DiagnosticOnly,
    ScenarioControl,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValueStatus {
    Observed,
    Estimated,
    Assumed,
    Calculated,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ParameterDefinition {
    pub id: String,
    pub label: String,
    pub category: String,
    pub unit: String,
    pub kind: MeasurementKind,
    pub frequency: Option<Frequency>,
    pub role: ParameterRole,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SourceReference {
    pub publisher: String,
    pub title: String,
    pub url: String,
    pub release_date: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct UncertaintyRange {
    pub lower: f64,
    pub upper: f64,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ParameterObservation {
    pub parameter_id: String,
    pub period: String,
    pub geography: String,
    pub sector: Option<String>,
    pub value: f64,
    pub status: ValueStatus,
    pub source: Option<SourceReference>,
    pub uncertainty: Option<UncertaintyRange>,
    pub sampling_standard_error: Option<f64>,
    pub base_year: Option<u16>,
    pub notes: Option<String>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum DataError {
    #[error("parameter definition has an empty {0}")]
    EmptyDefinitionField(&'static str),
    #[error("parameter definition already exists: {0}")]
    DuplicateDefinition(String),
    #[error("parameter definition does not exist: {0}")]
    UnknownParameter(String),
    #[error("observation has an empty {0}")]
    EmptyObservationField(&'static str),
    #[error("observation value must be finite")]
    NonFiniteValue,
    #[error("observed or estimated data must have a source reference")]
    MissingSource,
    #[error("source reference has an empty {0}")]
    EmptySourceField(&'static str),
    #[error("uncertainty bounds must be finite and ordered")]
    InvalidUncertainty,
    #[error("uncertainty range must contain the observation value")]
    UncertaintyExcludesValue,
    #[error("sampling standard error must be finite and non-negative")]
    InvalidStandardError,
    #[error("observation already exists for this parameter, period, geography, and sector")]
    DuplicateObservation,
}

#[derive(Debug, Default)]
pub struct ParameterCatalog {
    definitions: BTreeMap<String, ParameterDefinition>,
    observations: Vec<ParameterObservation>,
    observation_keys: BTreeSet<(String, String, String, Option<String>)>,
}

impl ParameterCatalog {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_records(
        definitions: impl IntoIterator<Item = ParameterDefinition>,
        observations: impl IntoIterator<Item = ParameterObservation>,
    ) -> Result<Self, DataError> {
        let mut catalog = Self::new();
        for definition in definitions {
            catalog.add_definition(definition)?;
        }
        for observation in observations {
            catalog.add_observation(observation)?;
        }
        Ok(catalog)
    }

    pub fn add_definition(&mut self, definition: ParameterDefinition) -> Result<(), DataError> {
        validate_definition(&definition)?;
        if self.definitions.contains_key(&definition.id) {
            return Err(DataError::DuplicateDefinition(definition.id));
        }
        self.definitions.insert(definition.id.clone(), definition);
        Ok(())
    }

    pub fn add_observation(&mut self, observation: ParameterObservation) -> Result<(), DataError> {
        validate_observation(&observation)?;
        if !self.definitions.contains_key(&observation.parameter_id) {
            return Err(DataError::UnknownParameter(observation.parameter_id));
        }

        let key = (
            observation.parameter_id.clone(),
            observation.period.clone(),
            observation.geography.clone(),
            observation.sector.clone(),
        );
        if !self.observation_keys.insert(key) {
            return Err(DataError::DuplicateObservation);
        }

        self.observations.push(observation);
        Ok(())
    }

    pub fn definition(&self, parameter_id: &str) -> Option<&ParameterDefinition> {
        self.definitions.get(parameter_id)
    }

    pub fn observations<'a>(
        &'a self,
        parameter_id: &'a str,
    ) -> impl Iterator<Item = &'a ParameterObservation> + 'a {
        self.observations
            .iter()
            .filter(move |observation| observation.parameter_id == parameter_id)
    }

    pub fn definitions(&self) -> impl Iterator<Item = &ParameterDefinition> {
        self.definitions.values()
    }

    pub fn all_observations(&self) -> &[ParameterObservation] {
        &self.observations
    }
}

fn validate_definition(definition: &ParameterDefinition) -> Result<(), DataError> {
    for (field, value) in [
        ("id", definition.id.as_str()),
        ("label", definition.label.as_str()),
        ("category", definition.category.as_str()),
        ("unit", definition.unit.as_str()),
    ] {
        if value.trim().is_empty() {
            return Err(DataError::EmptyDefinitionField(field));
        }
    }
    Ok(())
}

fn validate_observation(observation: &ParameterObservation) -> Result<(), DataError> {
    for (field, value) in [
        ("parameter id", observation.parameter_id.as_str()),
        ("period", observation.period.as_str()),
        ("geography", observation.geography.as_str()),
    ] {
        if value.trim().is_empty() {
            return Err(DataError::EmptyObservationField(field));
        }
    }
    if !observation.value.is_finite() {
        return Err(DataError::NonFiniteValue);
    }
    if matches!(
        observation.status,
        ValueStatus::Observed | ValueStatus::Estimated
    ) {
        validate_source(
            observation
                .source
                .as_ref()
                .ok_or(DataError::MissingSource)?,
        )?;
    }
    if let Some(range) = observation.uncertainty {
        if !range.lower.is_finite() || !range.upper.is_finite() || range.lower > range.upper {
            return Err(DataError::InvalidUncertainty);
        }
        if observation.value < range.lower || observation.value > range.upper {
            return Err(DataError::UncertaintyExcludesValue);
        }
    }
    if observation
        .sampling_standard_error
        .is_some_and(|standard_error| !standard_error.is_finite() || standard_error < 0.0)
    {
        return Err(DataError::InvalidStandardError);
    }
    Ok(())
}

fn validate_source(source: &SourceReference) -> Result<(), DataError> {
    for (field, value) in [
        ("publisher", source.publisher.as_str()),
        ("title", source.title.as_str()),
        ("url", source.url.as_str()),
    ] {
        if value.trim().is_empty() {
            return Err(DataError::EmptySourceField(field));
        }
    }
    Ok(())
}

pub fn india_reference_catalog() -> Result<ParameterCatalog, DataError> {
    let mut catalog = ParameterCatalog::new();
    let rbi_source = |title: &str, url: &str| SourceReference {
        publisher: "Reserve Bank of India".to_owned(),
        title: title.to_owned(),
        url: url.to_owned(),
        release_date: Some("2026-12-04".to_owned()),
    };
    let mospi_source = |title: &str, url: &str| SourceReference {
        publisher: "Ministry of Statistics and Programme Implementation".to_owned(),
        title: title.to_owned(),
        url: url.to_owned(),
        release_date: None,
    };

    let urban_confidence_url = "https://www.rbi.org.in/scripts/PublicationsView.aspx?id=24132";
    let rural_confidence_url = "https://www.rbi.org.in/scripts/PublicationsView.aspx?id=24134";
    let urban_expectations_url = "https://www.rbi.org.in/scripts/PublicationsView.aspx?id=24133";
    let plfs_url = "https://esankhyiki.mospi.gov.in/macroindicators?product=plfs";
    let hces_url = "https://esankhyiki.mospi.gov.in/macroindicators?product=hces";

    let definitions = [
        ParameterDefinition {
            id: "labor.plfs.lfpr".to_owned(),
            label: "Labour force participation rate, age 15+".to_owned(),
            category: "labor".to_owned(),
            unit: "percent".to_owned(),
            kind: MeasurementKind::Rate,
            frequency: Some(Frequency::Annual),
            role: ParameterRole::DiagnosticOnly,
        },
        ParameterDefinition {
            id: "labor.plfs.wpr".to_owned(),
            label: "Worker population ratio, age 15+".to_owned(),
            category: "labor".to_owned(),
            unit: "percent".to_owned(),
            kind: MeasurementKind::Rate,
            frequency: Some(Frequency::Annual),
            role: ParameterRole::DiagnosticOnly,
        },
        ParameterDefinition {
            id: "labor.plfs.unemployment_rate".to_owned(),
            label: "Unemployment rate, age 15+".to_owned(),
            category: "labor".to_owned(),
            unit: "percent".to_owned(),
            kind: MeasurementKind::Rate,
            frequency: Some(Frequency::Annual),
            role: ParameterRole::DiagnosticOnly,
        },
        ParameterDefinition {
            id: "households.hces.mpce.rural".to_owned(),
            label: "Rural monthly per-capita consumption expenditure".to_owned(),
            category: "household consumption".to_owned(),
            unit: "INR per person per month".to_owned(),
            kind: MeasurementKind::Flow,
            frequency: Some(Frequency::Annual),
            role: ParameterRole::ValidationTarget,
        },
        ParameterDefinition {
            id: "households.hces.mpce.urban".to_owned(),
            label: "Urban monthly per-capita consumption expenditure".to_owned(),
            category: "household consumption".to_owned(),
            unit: "INR per person per month".to_owned(),
            kind: MeasurementKind::Flow,
            frequency: Some(Frequency::Annual),
            role: ParameterRole::ValidationTarget,
        },
        ParameterDefinition {
            id: "rbi.urban.consumer_confidence.csi".to_owned(),
            label: "Urban Current Situation Index".to_owned(),
            category: "household sentiment".to_owned(),
            unit: "index points".to_owned(),
            kind: MeasurementKind::Index,
            frequency: Some(Frequency::EveryTwoMonths),
            role: ParameterRole::DiagnosticOnly,
        },
        ParameterDefinition {
            id: "rbi.rural.consumer_confidence.csi".to_owned(),
            label: "Rural Current Situation Index".to_owned(),
            category: "household sentiment".to_owned(),
            unit: "index points".to_owned(),
            kind: MeasurementKind::Index,
            frequency: Some(Frequency::EveryTwoMonths),
            role: ParameterRole::DiagnosticOnly,
        },
        ParameterDefinition {
            id: "rbi.rural.consumer_confidence.fei".to_owned(),
            label: "Rural Future Expectations Index".to_owned(),
            category: "household sentiment".to_owned(),
            unit: "index points".to_owned(),
            kind: MeasurementKind::Index,
            frequency: Some(Frequency::EveryTwoMonths),
            role: ParameterRole::DiagnosticOnly,
        },
        ParameterDefinition {
            id: "rbi.urban.inflation_expectation.current_median".to_owned(),
            label: "Urban household median current inflation perception".to_owned(),
            category: "household inflation expectations".to_owned(),
            unit: "percent".to_owned(),
            kind: MeasurementKind::Rate,
            frequency: Some(Frequency::EveryTwoMonths),
            role: ParameterRole::DiagnosticOnly,
        },
        ParameterDefinition {
            id: "rbi.urban.inflation_expectation.three_month_median".to_owned(),
            label: "Urban household median three-month inflation expectation".to_owned(),
            category: "household inflation expectations".to_owned(),
            unit: "percent".to_owned(),
            kind: MeasurementKind::Rate,
            frequency: Some(Frequency::EveryTwoMonths),
            role: ParameterRole::DiagnosticOnly,
        },
        ParameterDefinition {
            id: "rbi.urban.inflation_expectation.one_year_median".to_owned(),
            label: "Urban household median one-year inflation expectation".to_owned(),
            category: "household inflation expectations".to_owned(),
            unit: "percent".to_owned(),
            kind: MeasurementKind::Rate,
            frequency: Some(Frequency::EveryTwoMonths),
            role: ParameterRole::DiagnosticOnly,
        },
        ParameterDefinition {
            id: "rbi.rural.inflation_perception.median".to_owned(),
            label: "Rural household median current inflation perception".to_owned(),
            category: "household inflation expectations".to_owned(),
            unit: "percent".to_owned(),
            kind: MeasurementKind::Rate,
            frequency: Some(Frequency::EveryTwoMonths),
            role: ParameterRole::DiagnosticOnly,
        },
        ParameterDefinition {
            id: "rbi.rural.inflation_expectation.one_year_median".to_owned(),
            label: "Rural household median one-year inflation expectation".to_owned(),
            category: "household inflation expectations".to_owned(),
            unit: "percent".to_owned(),
            kind: MeasurementKind::Rate,
            frequency: Some(Frequency::EveryTwoMonths),
            role: ParameterRole::DiagnosticOnly,
        },
        ParameterDefinition {
            id: "rbi.financial_inclusion.index".to_owned(),
            label: "RBI Financial Inclusion Index".to_owned(),
            category: "financial inclusion".to_owned(),
            unit: "index points".to_owned(),
            kind: MeasurementKind::Index,
            frequency: Some(Frequency::Annual),
            role: ParameterRole::DiagnosticOnly,
        },
        ParameterDefinition {
            id: "rbi.house_price.index".to_owned(),
            label: "All-India House Price Index".to_owned(),
            category: "housing".to_owned(),
            unit: "index points".to_owned(),
            kind: MeasurementKind::Index,
            frequency: Some(Frequency::Quarterly),
            role: ParameterRole::DiagnosticOnly,
        },
    ];
    for definition in definitions {
        catalog.add_definition(definition)?;
    }

    let observations = [
        (
            "labor.plfs.lfpr",
            60.1,
            "India",
            None,
            "2023-24",
            mospi_source("Periodic Labour Force Survey - Annual 2023-24", plfs_url),
            None,
            Some("Usual status (principal plus subsidiary), persons aged 15+, rural and urban combined.".to_owned()),
        ),
        (
            "labor.plfs.wpr",
            58.2,
            "India",
            None,
            "2023-24",
            mospi_source("Periodic Labour Force Survey - Annual 2023-24", plfs_url),
            None,
            Some("Usual status (principal plus subsidiary), persons aged 15+, rural and urban combined.".to_owned()),
        ),
        (
            "labor.plfs.unemployment_rate",
            3.2,
            "India",
            None,
            "2023-24",
            mospi_source("Periodic Labour Force Survey - Annual 2023-24", plfs_url),
            None,
            Some("Usual status (principal plus subsidiary), persons aged 15+, rural and urban combined.".to_owned()),
        ),
        (
            "households.hces.mpce.rural",
            4_122.0,
            "India",
            Some("rural".to_owned()),
            "2023-24",
            mospi_source("Household Consumption Expenditure Survey - 2023-24", hces_url),
            None,
            Some("Average monthly per-capita consumption expenditure, without imputation.".to_owned()),
        ),
        (
            "households.hces.mpce.urban",
            6_996.0,
            "India",
            Some("urban".to_owned()),
            "2023-24",
            mospi_source("Household Consumption Expenditure Survey - 2023-24", hces_url),
            None,
            Some("Average monthly per-capita consumption expenditure, without imputation.".to_owned()),
        ),
        (
            "rbi.urban.consumer_confidence.csi",
            87.9,
            "India: urban, 19 major cities",
            None,
            "2026-11",
            rbi_source(
                "Urban Consumer Confidence Survey - November 2026",
                urban_confidence_url,
            ),
            None,
            Some("Bi-monthly survey; CSI summarizes current perceptions, not a causal economic input.".to_owned()),
        ),
        (
            "rbi.rural.consumer_confidence.csi",
            91.6,
            "India: rural and semi-urban areas",
            None,
            "2026-11",
            rbi_source(
                "Rural Consumer Confidence Survey - November 2026",
                rural_confidence_url,
            ),
            None,
            Some("Survey covered rural and semi-urban areas across all states and three major UTs.".to_owned()),
        ),
        (
            "rbi.rural.consumer_confidence.fei",
            114.8,
            "India: rural and semi-urban areas",
            None,
            "2026-11",
            rbi_source(
                "Rural Consumer Confidence Survey - November 2026",
                rural_confidence_url,
            ),
            None,
            Some("Survey expectations index; retain as diagnostic unless separately calibrated.".to_owned()),
        ),
        (
            "rbi.urban.inflation_expectation.current_median",
            8.4,
            "India: urban, 19 major cities",
            None,
            "2026-11",
            rbi_source(
                "Inflation Expectations Survey of Households - November 2026",
                urban_expectations_url,
            ),
            Some(0.13),
            Some("Median of survey respondents' current inflation perceptions; not measured CPI inflation.".to_owned()),
        ),
        (
            "rbi.urban.inflation_expectation.three_month_median",
            10.0,
            "India: urban, 19 major cities",
            None,
            "2026-11",
            rbi_source(
                "Inflation Expectations Survey of Households - November 2026",
                urban_expectations_url,
            ),
            Some(0.14),
            Some("Median expectation for three months ahead; survey standard error reported by RBI.".to_owned()),
        ),
        (
            "rbi.urban.inflation_expectation.one_year_median",
            10.2,
            "India: urban, 19 major cities",
            None,
            "2026-11",
            rbi_source(
                "Inflation Expectations Survey of Households - November 2026",
                urban_expectations_url,
            ),
            Some(0.08),
            Some("Median expectation for one year ahead; survey standard error reported by RBI.".to_owned()),
        ),
        (
            "rbi.rural.inflation_perception.median",
            6.9,
            "India: rural and semi-urban areas",
            None,
            "2026-11",
            rbi_source(
                "Rural Consumer Confidence Survey - November 2026",
                rural_confidence_url,
            ),
            Some(0.26),
            Some("Median of survey respondents' current inflation perceptions; not measured CPI inflation.".to_owned()),
        ),
        (
            "rbi.rural.inflation_expectation.one_year_median",
            8.1,
            "India: rural and semi-urban areas",
            None,
            "2026-11",
            rbi_source(
                "Rural Consumer Confidence Survey - November 2026",
                rural_confidence_url,
            ),
            Some(0.27),
            Some("Median expectation for one year ahead; survey standard error reported by RBI.".to_owned()),
        ),
        (
            "rbi.financial_inclusion.index",
            70.0,
            "India",
            None,
            "2026-03",
            SourceReference {
                publisher: "Reserve Bank of India".to_owned(),
                title: "Financial Inclusion Index for March 2026".to_owned(),
                url: "https://www.rbi.org.in/scripts/FS_PressRelease.aspx?prid=63164"
                    .to_owned(),
                release_date: Some("2026-07-16".to_owned()),
            },
            None,
            Some("Composite index; diagnostic only, not an independent causal input.".to_owned()),
        ),
        (
            "rbi.house_price.index",
            115.9,
            "India: 18 major cities",
            None,
            "FY2025-26-Q4",
            SourceReference {
                publisher: "Reserve Bank of India".to_owned(),
                title: "All-India House Price Index for Q4:2025-26".to_owned(),
                url: "https://www.rbi.org.in/Scripts/BS_PressReleaseDisplay.aspx?prid=62833"
                    .to_owned(),
                release_date: Some("2026-05-29".to_owned()),
            },
            None,
            Some("Base year 2022-23; transaction-level data from registration authorities.".to_owned()),
        ),
    ];

    for (parameter_id, value, geography, sector, period, source, sampling_standard_error, notes) in
        observations
    {
        catalog.add_observation(ParameterObservation {
            parameter_id: parameter_id.to_owned(),
            period: period.to_owned(),
            geography: geography.to_owned(),
            sector,
            value,
            status: ValueStatus::Observed,
            source: Some(source),
            uncertainty: None,
            sampling_standard_error,
            base_year: (parameter_id == "rbi.house_price.index").then_some(2022),
            notes,
        })?;
    }

    Ok(catalog)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn definition() -> ParameterDefinition {
        ParameterDefinition {
            id: "test.rate".to_owned(),
            label: "Test rate".to_owned(),
            category: "test".to_owned(),
            unit: "percent".to_owned(),
            kind: MeasurementKind::Rate,
            frequency: Some(Frequency::Monthly),
            role: ParameterRole::StructuralInput,
        }
    }

    fn observed_value() -> ParameterObservation {
        ParameterObservation {
            parameter_id: "test.rate".to_owned(),
            period: "test-period".to_owned(),
            geography: "test-geography".to_owned(),
            sector: None,
            value: 5.0,
            status: ValueStatus::Observed,
            source: Some(SourceReference {
                publisher: "Test publisher".to_owned(),
                title: "Fixture source".to_owned(),
                url: "https://example.org/reference".to_owned(),
                release_date: None,
            }),
            uncertainty: None,
            sampling_standard_error: None,
            base_year: None,
            notes: None,
        }
    }

    #[test]
    fn catalog_requires_definitions_and_source_for_observations() {
        let mut catalog = ParameterCatalog::new();
        let mut observation = observed_value();
        assert_eq!(
            catalog.add_observation(observation.clone()),
            Err(DataError::UnknownParameter(
                observation.parameter_id.clone()
            ))
        );

        catalog.add_definition(definition()).unwrap();
        observation.source = None;
        assert_eq!(
            catalog.add_observation(observation),
            Err(DataError::MissingSource)
        );
    }

    #[test]
    fn catalog_rejects_duplicate_observations_and_bad_uncertainty() {
        let mut catalog = ParameterCatalog::new();
        catalog.add_definition(definition()).unwrap();

        let observation = observed_value();
        catalog.add_observation(observation.clone()).unwrap();
        assert_eq!(
            catalog.add_observation(observation),
            Err(DataError::DuplicateObservation)
        );

        let mut invalid_range = observed_value();
        invalid_range.period = "2026-11".to_owned();
        invalid_range.uncertainty = Some(UncertaintyRange {
            lower: 1.0,
            upper: 2.0,
        });
        assert_eq!(
            catalog.add_observation(invalid_range),
            Err(DataError::UncertaintyExcludesValue)
        );
    }

    #[test]
    fn catalog_revalidates_records_when_reconstructed() {
        let mut original = ParameterCatalog::new();
        original.add_definition(definition()).unwrap();
        original.add_observation(observed_value()).unwrap();

        let restored = ParameterCatalog::from_records(
            original.definitions().cloned(),
            original.all_observations().iter().cloned(),
        )
        .unwrap();

        assert_eq!(restored.definitions().count(), 1);
        assert_eq!(restored.all_observations().len(), 1);
        assert_eq!(
            restored.observations("test.rate").next().unwrap().value,
            5.0
        );
    }

    #[test]
    fn scenario_assumptions_can_be_recorded_without_claiming_observed_data() {
        let mut catalog = ParameterCatalog::new();
        catalog.add_definition(definition()).unwrap();
        let mut assumption = observed_value();
        assumption.status = ValueStatus::Assumed;
        assumption.source = None;
        assumption.period = "scenario:baseline".to_owned();

        catalog.add_observation(assumption).unwrap();
        assert_eq!(catalog.observations("test.rate").count(), 1);
    }

    #[test]
    fn india_reference_catalog_preserves_official_survey_metadata() {
        let catalog = india_reference_catalog().unwrap();
        let rural_fei = catalog
            .observations("rbi.rural.consumer_confidence.fei")
            .next()
            .unwrap();

        assert_eq!(rural_fei.value, 114.8);
        assert_eq!(rural_fei.period, "2026-11");
        assert_eq!(rural_fei.status, ValueStatus::Observed);
        assert_eq!(
            catalog
                .definition("rbi.rural.consumer_confidence.fei")
                .unwrap()
                .role,
            ParameterRole::DiagnosticOnly
        );
        assert_eq!(catalog.all_observations().len(), 15);
    }
}
