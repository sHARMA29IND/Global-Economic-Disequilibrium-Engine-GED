#!/usr/bin/env python3
"""Fit editable, walk-forward India index factor weights from observed data.

The learned coefficients describe conditional associations with same-session
index returns. They are not causal effects or investment recommendations.
The exchange's constituent weights are separate observed data and must never
be tuned by this model. See docs/india-market-calibration.md.
"""

from __future__ import annotations

import argparse
import csv
import datetime as dt
import json
import math
from collections import defaultdict
from pathlib import Path
from statistics import mean
from typing import Any
from zoneinfo import ZoneInfo


IST = ZoneInfo("Asia/Kolkata")
RIDGE_ALPHAS = (0.0, 0.01, 0.1, 1.0, 10.0, 100.0)


def read_rows(path: Path) -> list[dict[str, str]]:
    with path.open(encoding="utf-8-sig", newline="") as stream:
        return list(csv.DictReader(stream))


def parse_time(value: str) -> dt.datetime:
    text = value.strip().replace("Z", "+00:00")
    parsed = dt.datetime.fromisoformat(text)
    if parsed.tzinfo is None:
        raise ValueError(f"timestamp must include a timezone: {value!r}")
    return parsed.astimezone(dt.timezone.utc)


def finite_number(value: str, name: str) -> float:
    try:
        parsed = float(value.replace(",", ""))
    except ValueError as error:
        raise ValueError(f"invalid {name} value {value!r}") from error
    if not math.isfinite(parsed):
        raise ValueError(f"non-finite {name} value")
    return parsed


def solve(matrix: list[list[float]], vector: list[float]) -> list[float]:
    """Solve a positive-definite linear system by partial-pivot Gauss-Jordan."""
    size = len(vector)
    augmented = [matrix[row][:] + [vector[row]] for row in range(size)]
    for column in range(size):
        pivot = max(range(column, size), key=lambda row: abs(augmented[row][column]))
        if abs(augmented[pivot][column]) < 1e-14:
            raise ValueError("singular calibration system")
        augmented[column], augmented[pivot] = augmented[pivot], augmented[column]
        divisor = augmented[column][column]
        augmented[column] = [value / divisor for value in augmented[column]]
        for row in range(size):
            if row == column:
                continue
            multiplier = augmented[row][column]
            if multiplier:
                augmented[row] = [
                    value - multiplier * pivot_value
                    for value, pivot_value in zip(augmented[row], augmented[column])
                ]
    return [augmented[row][-1] for row in range(size)]


def fit_ridge(
    features: list[list[float]],
    targets: list[float],
    alpha: float,
) -> tuple[float, list[float], list[float], list[float]]:
    if not features or len(features) != len(targets):
        raise ValueError("cannot fit an empty or mismatched panel")
    width = len(features[0])
    means = [mean(row[column] for row in features) for column in range(width)]
    scales = []
    for column in range(width):
        variance = mean((row[column] - means[column]) ** 2 for row in features)
        scales.append(math.sqrt(variance) if variance > 1e-20 else 1.0)
    standardized = [
        [(value - means[column]) / scales[column] for column, value in enumerate(row)]
        for row in features
    ]
    target_mean = mean(targets)
    centered_targets = [target - target_mean for target in targets]
    gram = [[0.0] * width for _ in range(width)]
    cross = [0.0] * width
    for row, target in zip(standardized, centered_targets):
        for left in range(width):
            cross[left] += row[left] * target
            for right in range(width):
                gram[left][right] += row[left] * row[right]
    observation_count = len(standardized)
    gram = [[value / observation_count for value in row] for row in gram]
    cross = [value / observation_count for value in cross]
    # A tiny diagonal stabilizer handles collinear market/news features even
    # when alpha=0 is being compared as the unregularized candidate.
    stabilizer = max(alpha, 1e-10)
    for column in range(width):
        gram[column][column] += stabilizer
    coefficients = solve(gram, cross)
    return target_mean, means, scales, coefficients


def predict(
    row: list[float],
    intercept: float,
    means: list[float],
    scales: list[float],
    coefficients: list[float],
    multipliers: list[float],
) -> float:
    return intercept + sum(
        coefficients[index] * multipliers[index] * (value - means[index]) / scales[index]
        for index, value in enumerate(row)
    )


def metrics(actual: list[float], predicted: list[float]) -> dict[str, float | None]:
    if not actual:
        return {"observation_count": 0, "mae_percent": None, "rmse_percent": None, "directional_accuracy_percent": None}
    errors = [estimate - observed for estimate, observed in zip(predicted, actual)]
    directional = [
        (estimate >= 0.0) == (observed >= 0.0)
        for estimate, observed in zip(predicted, actual)
        if observed != 0.0
    ]
    return {
        "observation_count": len(actual),
        "mae_percent": mean(abs(error) for error in errors),
        "rmse_percent": math.sqrt(mean(error * error for error in errors)),
        "directional_accuracy_percent": mean(directional) * 100.0 if directional else None,
    }


def chronological_folds(count: int, minimum_training: int) -> list[tuple[int, int]]:
    starts = [int(count * fraction) for fraction in (0.50, 0.60, 0.70)]
    ends = [int(count * fraction) for fraction in (0.60, 0.70, 0.80)]
    return [
        (start, end)
        for start, end in zip(starts, ends)
        if start >= minimum_training and end > start
    ]


def choose_alpha(features: list[list[float]], targets: list[float], minimum_training: int) -> tuple[float, dict[str, float]]:
    folds = chronological_folds(len(targets), minimum_training)
    if not folds:
        raise ValueError(
            f"only {len(targets)} pre-holdout observations; need enough data for an expanding-window calibration fold"
        )
    scores: dict[str, float] = {}
    for alpha in RIDGE_ALPHAS:
        errors: list[float] = []
        for start, end in folds:
            intercept, means, scales, coefficients = fit_ridge(
                features[:start], targets[:start], alpha
            )
            for index in range(start, end):
                estimate = predict(
                    features[index], intercept, means, scales, coefficients,
                    [1.0] * len(coefficients),
                )
                errors.append(abs(estimate - targets[index]))
        scores[f"{alpha:g}"] = mean(errors)
    selected = min(RIDGE_ALPHAS, key=lambda alpha: (scores[f"{alpha:g}"], alpha))
    return selected, scores


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--index-daily", type=Path, required=True)
    parser.add_argument("--features", type=Path, required=True)
    parser.add_argument("--weight-overrides", type=Path, help="Optional JSON mapping index -> feature -> coefficient multiplier")
    parser.add_argument(
        "--evaluate-final-overrides",
        action="store_true",
        help="Evaluate frozen overrides once on the final holdout; do not tune against that result.",
    )
    parser.add_argument("--out", type=Path, required=True, help="Calibration JSON output")
    parser.add_argument("--predictions-out", type=Path, help="Optional chronological holdout predictions CSV")
    parser.add_argument("--holdout-fraction", type=float, default=0.20)
    parser.add_argument("--minimum-training-sessions", type=int, default=252)
    args = parser.parse_args()
    if not 0.05 <= args.holdout_fraction <= 0.4:
        parser.error("--holdout-fraction must be between 0.05 and 0.4")
    if args.minimum_training_sessions < 30:
        parser.error("--minimum-training-sessions must be at least 30")
    if args.evaluate_final_overrides and not args.weight_overrides:
        parser.error("--evaluate-final-overrides requires --weight-overrides")

    index_rows_by_symbol: dict[str, dict[dt.date, dict[str, str]]] = defaultdict(dict)
    for row in read_rows(args.index_daily):
        day = dt.date.fromisoformat(row["date"][:10])
        index_symbol = row["index_symbol"].strip().upper()
        key = (index_symbol, day)
        if day in index_rows_by_symbol[index_symbol]:
            raise ValueError(f"duplicate index/date row: {key}")
        index_rows_by_symbol[index_symbol][day] = row

    index_values: dict[tuple[str, dt.date], float] = {}
    index_basis: dict[str, str] = {}
    sessions_by_index: dict[str, list[dt.date]] = defaultdict(list)
    for index_symbol, rows_by_day in index_rows_by_symbol.items():
        has_complete_tri = all(
            row.get("total_return_close", "").strip()
            and finite_number(row["total_return_close"], "total_return_close") > 0
            for row in rows_by_day.values()
        )
        basis = "total_return_close" if has_complete_tri else "close"
        index_basis[index_symbol] = basis
        for day, row in rows_by_day.items():
            raw_value = row.get(basis, "").strip()
            if not raw_value:
                raise ValueError(f"missing {basis} for {index_symbol} on {day}; refusing to mix index return bases")
            value = finite_number(raw_value, basis)
            if value <= 0:
                raise ValueError(f"non-positive {basis} for {index_symbol} on {day}")
            index_values[(index_symbol, day)] = value
            sessions_by_index[index_symbol].append(day)

    targets: dict[tuple[str, dt.date], float] = {}
    for index_symbol, days in sessions_by_index.items():
        ordered = sorted(set(days))
        for previous_day, day in zip(ordered, ordered[1:]):
            targets[(index_symbol, day)] = (
                index_values[(index_symbol, day)] / index_values[(index_symbol, previous_day)] - 1.0
            ) * 100.0

    feature_values: dict[tuple[str, dt.date], dict[str, float]] = defaultdict(dict)
    feature_sources: dict[str, set[str]] = defaultdict(set)
    feature_source_urls: dict[str, set[str]] = defaultdict(set)
    feature_units: dict[str, str] = {}
    for row in read_rows(args.features):
        day = dt.date.fromisoformat(row["date"][:10])
        index_symbol = row["index_symbol"].strip().upper()
        feature_name = row["feature_name"].strip()
        feature_unit = row.get("feature_unit", "").strip()
        if not feature_name:
            raise ValueError(f"empty feature_name: {row}")
        if not feature_unit:
            raise ValueError(f"empty feature_unit for {feature_name}: {row}")
        if feature_name in feature_units and feature_units[feature_name] != feature_unit:
            raise ValueError(f"inconsistent feature units for {feature_name}: {feature_units[feature_name]!r} and {feature_unit!r}")
        feature_units[feature_name] = feature_unit
        observed_at = parse_time(row["observed_at_utc"])
        vintage_at = parse_time(row["vintage_timestamp_utc"])
        market_close_utc = dt.datetime.combine(day, dt.time(15, 30), tzinfo=IST).astimezone(dt.timezone.utc)
        if observed_at > market_close_utc or vintage_at > market_close_utc:
            raise ValueError(f"feature or data vintage available after India close on {day}: {row}")
        key = (index_symbol, day)
        if feature_name in feature_values[key]:
            raise ValueError(f"duplicate date/index/feature row: {key}/{feature_name}")
        feature_values[key][feature_name] = finite_number(row["feature_value"], "feature_value")
        source_record_id = row.get("source_record_id", "").strip()
        source_url = row.get("source_url", "").strip()
        if not source_record_id or not source_url:
            raise ValueError(f"feature row needs source_record_id and source_url: {row}")
        feature_sources[feature_name].add(source_record_id)
        feature_source_urls[feature_name].add(source_url)

    overrides: dict[str, dict[str, float]] = {}
    if args.weight_overrides:
        overrides = json.loads(args.weight_overrides.read_text(encoding="utf-8"))
        if not isinstance(overrides, dict):
            raise ValueError("weight override JSON must be an object keyed by index symbol")
        unknown_indexes = set(overrides) - set(sessions_by_index)
        if unknown_indexes:
            raise ValueError(f"unknown index symbols in weight overrides: {sorted(unknown_indexes)}")
        for index_symbol, feature_map in overrides.items():
            if not isinstance(feature_map, dict):
                raise ValueError(f"weight overrides for {index_symbol} must be an object keyed by feature name")
            for feature_name, value in feature_map.items():
                multiplier = float(value)
                if not math.isfinite(multiplier) or abs(multiplier) > 100.0:
                    raise ValueError(f"weight multiplier must be finite and within ±100: {index_symbol}/{feature_name}")
                feature_map[feature_name] = multiplier

    models = []
    prediction_rows = []
    for index_symbol in sorted(sessions_by_index):
        available_days = sorted(
            day for symbol, day in targets
            if symbol == index_symbol and (symbol, day) in feature_values
        )
        feature_names = sorted({
            name
            for day in available_days
            for name in feature_values[(index_symbol, day)]
        })
        unknown_overrides = set(overrides.get(index_symbol, {})) - set(feature_names)
        if unknown_overrides:
            raise ValueError(f"unknown features in weight overrides for {index_symbol}: {sorted(unknown_overrides)}")
        complete_days = [
            day for day in available_days
            if all(name in feature_values[(index_symbol, day)] for name in feature_names)
        ]
        if len(complete_days) < args.minimum_training_sessions + 30:
            continue
        x = [[feature_values[(index_symbol, day)][name] for name in feature_names] for day in complete_days]
        y = [targets[(index_symbol, day)] for day in complete_days]
        test_start = int(len(y) * (1.0 - args.holdout_fraction))
        validation_start = int(len(y) * (1.0 - 2.0 * args.holdout_fraction))
        if validation_start < args.minimum_training_sessions:
            raise ValueError(
                f"insufficient training rows for {index_symbol}; increase history or reduce --holdout-fraction"
            )
        if test_start - validation_start < 30 or len(y) - test_start < 30:
            raise ValueError(f"insufficient validation or final holdout rows for {index_symbol}")
        development_x, development_y = x[:validation_start], y[:validation_start]
        alpha, cv_mae = choose_alpha(
            development_x, development_y, args.minimum_training_sessions // 2
        )
        intercept, means, scales, coefficients = fit_ridge(development_x, development_y, alpha)
        weight_map = overrides.get(index_symbol, {})
        multipliers = [float(weight_map.get(name, 1.0)) for name in feature_names]
        validation_actual = y[validation_start:test_start]
        validation_predictions = [
            predict(x[index], intercept, means, scales, coefficients, multipliers)
            for index in range(validation_start, test_start)
        ]
        test_actual = y[test_start:]
        unadjusted_test_predictions = [
            predict(x[index], intercept, means, scales, coefficients, [1.0] * len(coefficients))
            for index in range(test_start, len(y))
        ]
        final_multipliers = multipliers if args.evaluate_final_overrides else [1.0] * len(coefficients)
        test_predictions = [
            predict(x[index], intercept, means, scales, coefficients, final_multipliers)
            for index in range(test_start, len(y))
        ]
        zero_predictions = [0.0] * len(test_actual)
        training_mean_predictions = [intercept] * len(test_actual)
        validation_metrics = metrics(validation_actual, validation_predictions)
        validation_zero_metrics = metrics(validation_actual, [0.0] * len(validation_actual))
        validation_mean_metrics = metrics(validation_actual, [intercept] * len(validation_actual))
        final_unadjusted_metrics = metrics(test_actual, unadjusted_test_predictions)
        final_adjusted_metrics = metrics(test_actual, test_predictions) if args.evaluate_final_overrides else None
        final_zero_metrics = metrics(test_actual, zero_predictions)
        final_mean_metrics = metrics(test_actual, training_mean_predictions)
        model = {
            "index_symbol": index_symbol,
            "target": "same_session_index_return_percent",
            "target_price_basis": index_basis[index_symbol],
            "feature_availability_cutoff": "15:30 Asia/Kolkata on each target date",
            "feature_count": len(feature_names),
            "index_target_session_count": sum(symbol == index_symbol for symbol, _day in targets),
            "sessions_with_any_features": len(available_days),
            "complete_observation_count": len(y),
            "sessions_dropped_for_incomplete_features": len(available_days) - len(complete_days),
            "target_sessions_without_feature_rows": (
                sum(symbol == index_symbol for symbol, _day in targets) - len(available_days)
            ),
            "training_observation_count": validation_start,
            "validation_observation_count": test_start - validation_start,
            "final_holdout_observation_count": len(y) - test_start,
            "training_period": [complete_days[0].isoformat(), complete_days[validation_start - 1].isoformat()],
            "validation_period": [complete_days[validation_start].isoformat(), complete_days[test_start - 1].isoformat()],
            "final_holdout_period": [complete_days[test_start].isoformat(), complete_days[-1].isoformat()],
            "ridge_alpha": alpha,
            "expanding_window_cv_mae_percent_by_alpha": cv_mae,
            "validation_metrics_after_manual_weight_multipliers": validation_metrics,
            "validation_manual_weight_overrides_applied": bool(weight_map),
            "validation_zero_return_baseline_metrics": validation_zero_metrics,
            "validation_training_mean_baseline_metrics": validation_mean_metrics,
            "final_holdout_metrics_unadjusted": final_unadjusted_metrics,
            "final_holdout_metrics_with_manual_multipliers": final_adjusted_metrics,
            "final_holdout_overrides_applied": args.evaluate_final_overrides,
            "final_holdout_zero_return_baseline_metrics": final_zero_metrics,
            "final_holdout_training_mean_baseline_metrics": final_mean_metrics,
            "unadjusted_model_beats_zero_baseline_on_holdout_mae": (
                final_unadjusted_metrics["mae_percent"] < final_zero_metrics["mae_percent"]
            ),
            "unadjusted_model_beats_training_mean_baseline_on_holdout_mae": (
                final_unadjusted_metrics["mae_percent"] < final_mean_metrics["mae_percent"]
            ),
            "intercept_percent": intercept,
            "factors": [
                {
                    "feature_name": name,
                    "feature_unit": feature_units[name],
                    "coefficient_standardized": coefficients[position],
                    "coefficient_per_feature_unit": coefficients[position] / scales[position],
                    "training_mean": means[position],
                    "training_scale": scales[position],
                    "manual_weight_multiplier": multipliers[position],
                    "source_record_id_count": len(feature_sources.get(name, set())),
                    "source_record_ids": sorted(feature_sources.get(name, set())),
                    "source_urls": sorted(feature_source_urls.get(name, set())),
                }
                for position, name in enumerate(feature_names)
            ],
            "interpretation": "empirical association for scenario sensitivity; not causal and not a validated future-return forecast",
        }
        models.append(model)
        for split, start, end, split_predictions, overrides_applied in (
            ("validation", validation_start, test_start, validation_predictions, bool(weight_map)),
            ("final_holdout", test_start, len(y), test_predictions, args.evaluate_final_overrides),
        ):
            for offset, row_index in enumerate(range(start, end)):
                actual = y[row_index]
                prediction_rows.append({
                    "date": complete_days[row_index].isoformat(),
                    "index_symbol": index_symbol,
                    "actual_return_percent": actual,
                    "predicted_return_percent": split_predictions[offset],
                    "zero_return_baseline_percent": 0.0,
                    "residual_percent": actual - split_predictions[offset],
                    "split": split,
                    "manual_weight_overrides_applied": overrides_applied,
                    "feature_count": len(feature_names),
                    "ridge_alpha": alpha,
                })

    if not models:
        raise ValueError(
            "no index had enough complete observations; check feature coverage and minimum-session settings"
        )

    result = {
        "model_version": "india-market-factor-ridge-v1",
        "generated_at_utc": dt.datetime.now(dt.timezone.utc).isoformat(),
        "index_daily_input": str(args.index_daily),
        "features_input": str(args.features),
        "weight_overrides_input": str(args.weight_overrides) if args.weight_overrides else None,
        "final_holdout_overrides_applied": args.evaluate_final_overrides,
        "validation_fraction": args.holdout_fraction,
        "final_holdout_fraction": args.holdout_fraction,
        "split_rule": "earliest data for fitting, next block for manual weight adjustment, latest block for final holdout; never shuffled",
        "models": models,
        "limitations": [
            "This estimates associations from features available by the India close, not news or factor causation.",
            "Results are only as representative as the input's point-in-time feature, index, and source coverage.",
            "Official index constituent weights are separate observed data and are not changed by fitted coefficients.",
            "Use later dates as holdouts after every material feature, weight, or model change.",
        ],
    }
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    if args.predictions_out:
        args.predictions_out.parent.mkdir(parents=True, exist_ok=True)
        fields = [
            "date", "index_symbol", "actual_return_percent", "predicted_return_percent",
            "zero_return_baseline_percent", "residual_percent", "split",
            "manual_weight_overrides_applied", "feature_count", "ridge_alpha",
        ]
        with args.predictions_out.open("w", encoding="utf-8", newline="") as stream:
            writer = csv.DictWriter(stream, fieldnames=fields)
            writer.writeheader()
            writer.writerows(prediction_rows)
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
