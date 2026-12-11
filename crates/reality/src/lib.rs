//! Offline, append-only prediction and outcome archive for reality learning.
//! Candidate model promotion requires paired independent outcomes and lower
//! RMSE than the active version; no model is promoted automatically on ingest.

use std::{collections::BTreeMap, fs, path::Path};

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Prediction {
    pub target: String,
    pub period: String,
    pub model_version: String,
    pub predicted: f64,
    pub interval_lower: Option<f64>,
    pub interval_upper: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Outcome {
    pub actual: f64,
    pub source: String,
    pub independent: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ModelRegistry {
    pub active_version: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PredictionArchive {
    predictions: Vec<Prediction>,
    outcomes: Vec<(String, String, Outcome)>,
    pub registry: ModelRegistry,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelScore {
    pub observations: usize,
    pub mae: f64,
    pub rmse: f64,
    pub interval_coverage: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CalibrationFit {
    pub observations: usize,
    pub intercept: f64,
    pub slope: f64,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ArchiveError {
    #[error("archive field is empty: {0}")]
    EmptyField(&'static str),
    #[error("numeric values must be finite")]
    NonFinite,
    #[error("prediction interval bounds must be supplied together and ordered")]
    InvalidInterval,
    #[error("prediction already exists for model, target, and period")]
    DuplicatePrediction,
    #[error("outcome already exists for target and period")]
    DuplicateOutcome,
    #[error("no matching prediction or outcome is available")]
    NoEvaluationData,
    #[error("at least two varying independent predictions are required for calibration")]
    InsufficientCalibrationData,
    #[error("candidate model did not improve RMSE on paired independent outcomes")]
    CandidateDidNotImprove,
    #[error("at least one paired observation is required")]
    InvalidMinimum,
    #[error("archive I/O error: {0}")]
    Io(String),
    #[error("archive encoding error: {0}")]
    Encoding(String),
}

impl PredictionArchive {
    pub fn record_prediction(&mut self, prediction: Prediction) -> Result<(), ArchiveError> {
        validate_text(&prediction.target, "target")?;
        validate_text(&prediction.period, "period")?;
        validate_text(&prediction.model_version, "model version")?;
        if !prediction.predicted.is_finite()
            || prediction
                .interval_lower
                .is_some_and(|value| !value.is_finite())
            || prediction
                .interval_upper
                .is_some_and(|value| !value.is_finite())
        {
            return Err(ArchiveError::NonFinite);
        }
        match (prediction.interval_lower, prediction.interval_upper) {
            (Some(lower), Some(upper)) if lower <= upper => {}
            (None, None) => {}
            _ => return Err(ArchiveError::InvalidInterval),
        }
        if self.predictions.iter().any(|existing| {
            existing.model_version == prediction.model_version
                && existing.target == prediction.target
                && existing.period == prediction.period
        }) {
            return Err(ArchiveError::DuplicatePrediction);
        }
        self.predictions.push(prediction);
        Ok(())
    }

    pub fn record_outcome(
        &mut self,
        target: impl Into<String>,
        period: impl Into<String>,
        outcome: Outcome,
    ) -> Result<(), ArchiveError> {
        let target = target.into();
        let period = period.into();
        validate_text(&target, "target")?;
        validate_text(&period, "period")?;
        validate_text(&outcome.source, "outcome source")?;
        if !outcome.actual.is_finite() {
            return Err(ArchiveError::NonFinite);
        }
        if self
            .outcomes
            .iter()
            .any(|(existing_target, existing_period, _)| {
                existing_target == &target && existing_period == &period
            })
        {
            return Err(ArchiveError::DuplicateOutcome);
        }
        self.outcomes.push((target, period, outcome));
        Ok(())
    }

    pub fn score(&self, model_version: &str) -> Result<ModelScore, ArchiveError> {
        let errors: Vec<_> = self
            .predictions
            .iter()
            .filter(|prediction| prediction.model_version == model_version)
            .filter_map(|prediction| {
                let (_, _, outcome) = self.outcomes.iter().find(|(target, period, _)| {
                    target == &prediction.target && period == &prediction.period
                })?;
                if !outcome.independent {
                    return None;
                }
                Some((prediction, outcome.actual - prediction.predicted))
            })
            .collect();
        summarize(&errors)
    }

    /// Fit a transparent least-squares calibration from archived predictions
    /// to independent outcomes. The archive is unchanged; callers can version
    /// this fitted transform as a separate candidate model.
    pub fn calibration(&self, model_version: &str) -> Result<CalibrationFit, ArchiveError> {
        let pairs: Vec<_> = self
            .predictions
            .iter()
            .filter(|prediction| prediction.model_version == model_version)
            .filter_map(|prediction| {
                let (_, _, outcome) = self.outcomes.iter().find(|(target, period, _)| {
                    target == &prediction.target && period == &prediction.period
                })?;
                outcome
                    .independent
                    .then_some((prediction.predicted, outcome.actual))
            })
            .collect();
        if pairs.len() < 2 {
            return Err(ArchiveError::InsufficientCalibrationData);
        }
        let count = pairs.len() as f64;
        let mean_prediction = pairs.iter().map(|(x, _)| x).sum::<f64>() / count;
        let mean_actual = pairs.iter().map(|(_, y)| y).sum::<f64>() / count;
        let variance = pairs
            .iter()
            .map(|(x, _)| (x - mean_prediction).powi(2))
            .sum::<f64>();
        if variance <= f64::EPSILON {
            return Err(ArchiveError::InsufficientCalibrationData);
        }
        let covariance = pairs
            .iter()
            .map(|(x, y)| (x - mean_prediction) * (y - mean_actual))
            .sum::<f64>();
        let slope = covariance / variance;
        Ok(CalibrationFit {
            observations: pairs.len(),
            intercept: mean_actual - slope * mean_prediction,
            slope,
        })
    }

    /// Promote a candidate only when it beats the incumbent RMSE on the same
    /// target-period keys with independent outcomes and enough paired records.
    pub fn promote_if_better(
        &mut self,
        candidate: &str,
        incumbent: &str,
        minimum_paired_observations: usize,
    ) -> Result<ModelScore, ArchiveError> {
        if minimum_paired_observations == 0 {
            return Err(ArchiveError::InvalidMinimum);
        }
        let candidate_predictions: BTreeMap<_, _> = self
            .predictions
            .iter()
            .filter(|p| p.model_version == candidate)
            .map(|p| ((p.target.clone(), p.period.clone()), p))
            .collect();
        let incumbent_predictions: BTreeMap<_, _> = self
            .predictions
            .iter()
            .filter(|p| p.model_version == incumbent)
            .map(|p| ((p.target.clone(), p.period.clone()), p))
            .collect();
        let mut candidate_errors = Vec::new();
        let mut incumbent_errors = Vec::new();
        for (key, candidate_prediction) in candidate_predictions {
            let Some(incumbent_prediction) = incumbent_predictions.get(&key).copied() else {
                continue;
            };
            let Some((_, _, outcome)) = self.outcomes.iter().find(|(target, period, outcome)| {
                target == &key.0 && period == &key.1 && outcome.independent
            }) else {
                continue;
            };
            candidate_errors.push((
                candidate_prediction,
                outcome.actual - candidate_prediction.predicted,
            ));
            incumbent_errors.push((
                incumbent_prediction,
                outcome.actual - incumbent_prediction.predicted,
            ));
        }
        let candidate_score = summarize(&candidate_errors)?;
        let incumbent_score = summarize(&incumbent_errors)?;
        if candidate_score.observations < minimum_paired_observations
            || candidate_score.rmse >= incumbent_score.rmse
        {
            return Err(ArchiveError::CandidateDidNotImprove);
        }
        self.registry.active_version = Some(candidate.to_owned());
        Ok(candidate_score)
    }

    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), ArchiveError> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(io_error)?;
        }
        let bytes = serde_json::to_vec_pretty(self)
            .map_err(|error| ArchiveError::Encoding(error.to_string()))?;
        let mut temporary = path.as_os_str().to_owned();
        temporary.push(".tmp");
        let temporary = std::path::PathBuf::from(temporary);
        fs::write(&temporary, bytes).map_err(io_error)?;
        fs::rename(temporary, path).map_err(io_error)
    }

    pub fn load(path: impl AsRef<Path>) -> Result<Self, ArchiveError> {
        let bytes = fs::read(path).map_err(io_error)?;
        let archive: Self = serde_json::from_slice(&bytes)
            .map_err(|error| ArchiveError::Encoding(error.to_string()))?;
        archive.validate_loaded()?;
        Ok(archive)
    }

    fn validate_loaded(&self) -> Result<(), ArchiveError> {
        let mut validator = PredictionArchive::default();
        for prediction in &self.predictions {
            validator.record_prediction(prediction.clone())?;
        }
        for (target, period, outcome) in &self.outcomes {
            validator.record_outcome(target.clone(), period.clone(), outcome.clone())?;
        }
        if let Some(active) = &self.registry.active_version {
            validate_text(active, "active model version")?;
        }
        Ok(())
    }
}

fn summarize(errors: &[(&Prediction, f64)]) -> Result<ModelScore, ArchiveError> {
    if errors.is_empty() {
        return Err(ArchiveError::NoEvaluationData);
    }
    let count = errors.len() as f64;
    let mae = errors.iter().map(|(_, error)| error.abs()).sum::<f64>() / count;
    let rmse = (errors.iter().map(|(_, error)| error * error).sum::<f64>() / count).sqrt();
    let intervals: Vec<_> = errors
        .iter()
        .filter_map(|(prediction, error)| {
            Some((
                prediction.interval_lower?,
                prediction.interval_upper?,
                prediction.predicted + error,
            ))
        })
        .collect();
    let interval_coverage = (!intervals.is_empty()).then(|| {
        intervals
            .iter()
            .filter(|(lower, upper, actual)| actual >= lower && actual <= upper)
            .count() as f64
            / intervals.len() as f64
    });
    Ok(ModelScore {
        observations: errors.len(),
        mae,
        rmse,
        interval_coverage,
    })
}

fn validate_text(value: &str, field: &'static str) -> Result<(), ArchiveError> {
    if value.trim().is_empty() {
        Err(ArchiveError::EmptyField(field))
    } else {
        Ok(())
    }
}

fn io_error(error: std::io::Error) -> ArchiveError {
    ArchiveError::Io(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prediction(version: &str, period: &str, value: f64) -> Prediction {
        Prediction {
            target: "revenue".into(),
            period: period.into(),
            model_version: version.into(),
            predicted: value,
            interval_lower: Some(value - 2.0),
            interval_upper: Some(value + 2.0),
        }
    }

    #[test]
    fn scores_only_independent_outcomes_and_checks_interval_coverage() {
        let mut archive = PredictionArchive::default();
        archive
            .record_prediction(prediction("v1", "2026-01", 10.0))
            .unwrap();
        archive
            .record_prediction(prediction("v1", "2026-02", 10.0))
            .unwrap();
        archive
            .record_outcome(
                "revenue",
                "2026-01",
                Outcome {
                    actual: 11.0,
                    source: "audited result".into(),
                    independent: true,
                },
            )
            .unwrap();
        archive
            .record_outcome(
                "revenue",
                "2026-02",
                Outcome {
                    actual: 15.0,
                    source: "scenario assumption".into(),
                    independent: false,
                },
            )
            .unwrap();
        let score = archive.score("v1").unwrap();
        assert_eq!(score.observations, 1);
        assert_eq!(score.mae, 1.0);
        assert_eq!(score.interval_coverage, Some(1.0));
    }

    #[test]
    fn only_promotes_on_paired_independent_rmse_improvement() {
        let mut archive = PredictionArchive::default();
        for (period, actual) in [("p1", 10.0), ("p2", 20.0)] {
            archive
                .record_prediction(prediction("old", period, actual - 3.0))
                .unwrap();
            archive
                .record_prediction(prediction("candidate", period, actual - 1.0))
                .unwrap();
            archive
                .record_outcome(
                    "revenue",
                    period,
                    Outcome {
                        actual,
                        source: "independent observation".into(),
                        independent: true,
                    },
                )
                .unwrap();
        }
        let score = archive.promote_if_better("candidate", "old", 2).unwrap();
        assert_eq!(score.observations, 2);
        assert_eq!(
            archive.registry.active_version.as_deref(),
            Some("candidate")
        );
    }

    #[test]
    fn calibration_fit_uses_independent_observations() {
        let mut archive = PredictionArchive::default();
        for (period, predicted, actual) in [("p1", 1.0, 3.0), ("p2", 2.0, 5.0), ("p3", 3.0, 7.0)] {
            archive
                .record_prediction(Prediction {
                    target: "revenue".into(),
                    period: period.into(),
                    model_version: "v1".into(),
                    predicted,
                    interval_lower: None,
                    interval_upper: None,
                })
                .unwrap();
            archive
                .record_outcome(
                    "revenue",
                    period,
                    Outcome {
                        actual,
                        source: "holdout".into(),
                        independent: true,
                    },
                )
                .unwrap();
        }
        let fit = archive.calibration("v1").unwrap();
        assert_eq!(fit.observations, 3);
        assert!((fit.intercept - 1.0).abs() < 1e-12);
        assert!((fit.slope - 2.0).abs() < 1e-12);
    }

    #[test]
    fn persists_and_revalidates_the_archive() {
        let dir = std::env::temp_dir().join(format!("ers-reality-{}", std::process::id()));
        let path = dir.join("archive.json");
        let mut archive = PredictionArchive::default();
        archive
            .record_prediction(prediction("v1", "p1", 4.0))
            .unwrap();
        archive.save(&path).unwrap();
        let loaded = PredictionArchive::load(&path).unwrap();
        assert_eq!(loaded, archive);
        fs::remove_dir_all(dir).unwrap();
    }
}
