use agent_core::HouseholdAgent;
use kernel::SimRng;

const INDIA_HCES_VALIDATION_TOLERANCE_PP: f64 = 3.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IndiaHcesSectorValidation {
    pub sector: &'static str,
    pub calibration_mean_mpce: f64,
    pub calibration_median_mpce: f64,
    pub validation_mean_mpce: f64,
    pub observed_below_mean_percent: f64,
    pub predicted_below_mean_percent: f64,
    pub absolute_error_percentage_points: f64,
    pub passes: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IndiaHcesValidationReport {
    pub validation_year: u16,
    pub tolerance_percentage_points: f64,
    pub rural: IndiaHcesSectorValidation,
    pub urban: IndiaHcesSectorValidation,
}

impl IndiaHcesValidationReport {
    pub fn passes(self) -> bool {
        self.rural.passes && self.urban.passes
    }
}

/// Fit distribution shape on HCES 2022-23 and validate on the 2023-24 holdout.
///
/// Published inputs are from the MoSPI HCES reports:
/// https://www.mospi.gov.in/sites/default/files/publication_reports/Report_591_HCES_2022-23New.pdf
/// https://www.mospi.gov.in/sites/default/files/publication_reports/Final_Report_HCES_2023-24L.pdf
pub fn validate_india_hces_2023_24() -> IndiaHcesValidationReport {
    let rural = validate_hces_sector("Rural", 3_773.0, 3_268.0, 4_122.0, 61.3);
    let urban = validate_hces_sector("Urban", 6_459.0, 5_286.0, 6_996.0, 62.9);
    IndiaHcesValidationReport {
        validation_year: 2023,
        tolerance_percentage_points: INDIA_HCES_VALIDATION_TOLERANCE_PP,
        rural,
        urban,
    }
}

fn validate_hces_sector(
    sector: &'static str,
    calibration_mean: f64,
    calibration_median: f64,
    validation_mean: f64,
    observed_below_mean_percent: f64,
) -> IndiaHcesSectorValidation {
    let sigma = (2.0 * (calibration_mean / calibration_median).ln()).sqrt();
    let predicted_below_mean_percent = standard_normal_cdf(sigma / 2.0) * 100.0;
    let absolute_error_percentage_points =
        (predicted_below_mean_percent - observed_below_mean_percent).abs();
    IndiaHcesSectorValidation {
        sector,
        calibration_mean_mpce: calibration_mean,
        calibration_median_mpce: calibration_median,
        validation_mean_mpce: validation_mean,
        observed_below_mean_percent,
        predicted_below_mean_percent,
        absolute_error_percentage_points,
        passes: absolute_error_percentage_points <= INDIA_HCES_VALIDATION_TOLERANCE_PP,
    }
}

fn standard_normal_cdf(value: f64) -> f64 {
    let absolute_value = value.abs();
    let t = 1.0 / (1.0 + 0.231_641_9 * absolute_value);
    let density =
        (-absolute_value * absolute_value / 2.0).exp() / (2.0 * std::f64::consts::PI).sqrt();
    let tail = density
        * t
        * (0.319_381_530
            + t * (-0.356_563_782
                + t * (1.781_477_937 + t * (-1.821_255_978 + t * 1.330_274_429))));
    if value >= 0.0 {
        1.0 - tail
    } else {
        tail
    }
}

pub struct HouseholdState {
    pub agent: HouseholdAgent,
}

impl HouseholdState {
    pub fn new(agent: HouseholdAgent) -> Self {
        Self { agent }
    }

    /// Simulate one month for the household.
    /// cash = cash + monthly_income - monthly_expenses * price_level * (1 + employment_shock * price_sensitivity)
    pub fn step_month(&mut self, price_level: f32, employment_shock: f32, _rng: &mut SimRng) {
        let income = self.agent.monthly_income as i64;
        let base_expenses = self.agent.monthly_expenses as f64;
        let adjusted_expenses = base_expenses
            * price_level as f64
            * (1.0 + employment_shock as f64 * self.agent.price_sensitivity as f64);
        self.agent.cash += income - adjusted_expenses as i64;
    }

    pub fn is_in_distress(&self) -> bool {
        self.agent.cash < self.agent.monthly_expenses as i64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_core::HouseholdAgent;
    use kernel::SimRng;

    fn make_household() -> HouseholdState {
        // income=5000, expenses=3000, starting cash=15000 (income*3)
        let agent = HouseholdAgent::new(1, 1, 5_000, 3_000, 42);
        HouseholdState::new(agent)
    }

    #[test]
    fn household_under_price_shock() {
        let mut h = make_household();
        let mut rng = SimRng::new(1);
        let initial_cash = h.agent.cash;
        // High price level (1.5×) → expenses increase
        h.step_month(1.5, 0.0, &mut rng);
        // expenses = 3000 * 1.5 = 4500, net = 5000 - 4500 = +500
        let expected_cash = initial_cash + 500;
        assert_eq!(
            h.agent.cash, expected_cash,
            "price shock should reduce net savings"
        );
    }

    #[test]
    fn household_under_employment_shock() {
        let mut h = make_household();
        let mut rng = SimRng::new(1);
        let initial_cash = h.agent.cash;
        // Employment shock 0.5 with price_sensitivity 0.5 at price_level 1.0
        // expenses = 3000 * 1.0 * (1 + 0.5 * 0.5) = 3000 * 1.25 = 3750
        h.step_month(1.0, 0.5, &mut rng);
        let expected_cash = initial_cash + 5000 - 3750;
        assert_eq!(
            h.agent.cash, expected_cash,
            "employment shock should increase expenses"
        );
    }

    #[test]
    fn india_hces_distribution_passes_2023_24_holdout() {
        let report = validate_india_hces_2023_24();

        assert_eq!(report.validation_year, 2023);
        assert!(report.passes());
        assert!(report.rural.absolute_error_percentage_points < 1.0);
        assert!(report.urban.absolute_error_percentage_points < 1.0);
    }
}
