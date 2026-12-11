# India market calibration and editable factor weights

## Keep observed weights separate from model weights

The exchange's point-in-time index constituent weights are observations. They
determine the mechanical contribution of each stock to SENSEX, NIFTY 50, or
NIFTY BANK and must be sourced by effective date. A fitted factor coefficient
does not replace or modify those index weights.

Model weights are different. They estimate how aligned news, global markets,
and macroeconomic features relate to a market index return. Those coefficients
should be fitted from time-stamped historical data and remain editable as
explicit multipliers. Each run retains the fitted value, the applied
multiplier, feature definition, training period, source, and holdout score.

## Calibration input

`calibrate_india_market_weights.py` expects:

- `index_daily.csv`: `date`, `index_symbol`, and either `total_return_close`
  or `close`. The total-return close is used only when it is present for the
  full series; otherwise the script uses the price close consistently and
  rejects missing values rather than mixing return bases.
- `india_market_features.csv`: one row for every observed feature and index
  session, with `date`, `index_symbol`, `feature_name`, `feature_unit`,
  `feature_value`, `observed_at_utc`, `vintage_timestamp_utc`,
  `source_record_id`, and `source_url`.

Feature names can cover global return/rate changes, domestic macro releases,
news tone and event counts, company-specific news exposure, or market
microstructure. Feature values must represent information available no later
than 15:30 IST on the target session. News must be timestamped and entity
resolved; features assembled from later articles are rejected by the same
time cutoff. For revised macro series, use the value known in that historical
vintage, not today's revised back-series; the script rejects vintages dated
after the target session. Give a genuine zero only when the source coverage
establishes that there were zero events. Missing measurements should remain
missing, so the corresponding session is excluded from a complete-feature fit.

## Fit and evaluate

The fitter uses standardized ridge regression and selects the penalty from
expanding-window validation folds in the earliest portion of the sample. It
then reserves the next chronological block for manual coefficient
multipliers and the latest block as a final holdout. Rows are never shuffled.
It reports MAE, RMSE, and direction accuracy against zero-return and
training-mean baselines. Keep learned weights only if the final holdout beats
those baselines; otherwise use the baseline. Use the validation block to
adjust weights and preserve the final block for an unbiased check.

Example:

```bash
python3 ingestion/india/calibrate_india_market_weights.py \
  --index-daily data/normalized/index_daily.csv \
  --features data/normalized/india_market_features.csv \
  --out outputs/calibration/india-market-weights.json \
  --predictions-out outputs/calibration/india-market-holdout-predictions.csv
```

After creating an override JSON, pass it with `--weight-overrides
config/india-market-weight-overrides.json` to adjust feature coefficients on
the validation block.

Once those multipliers are frozen, add `--evaluate-final-overrides` for a
single final check against the last block. That consumes the final holdout;
do not use its score to keep tuning the same weights.

The optional override file maps index and feature names to coefficient
multipliers, for example:

```json
{
  "NIFTY 50": {
    "global.usd_inr_return_percent": 1.0,
    "news.domestic_policy.sentiment": 0.8
  }
}
```

The numbers above only illustrate the file shape; they are not calibrated
Indian-market weights.

The calibration output stores each feature's unit, original fitted
coefficients, training mean/scale, and applied multipliers. The prediction
formula is `training_mean_return + sum(standardized_coefficient × multiplier ×
(feature_value - training_feature_mean) / training_feature_scale)`. Changing a
multiplier changes validation predictions and scores; it does not alter the
source observations or official index composition.

## Current accuracy boundary

No factor coefficients are fitted yet because the repository lacks the
historical index-return and time-aligned news/macro feature panels. Current
market prices are a one-day snapshot. The newly added two-year network builder
also consumes normalized inputs rather than collecting them. The historical
company filing panel covers current NSE symbols and is not a survivorship-free
daily equity universe. See [Phase 6 status](phase-6-status.md) and the
[index/news data requirements](india-index-news-attribution-network.md).
The fitted artifact is not yet consumed by the Rust market scenario command.

The score measures this model's historical association/reconstruction
performance. It is not proof of causality or a guarantee of future-market
accuracy. Regime changes, policy shifts, feature coverage, source quality, and
corporate actions can change performance. Refit only on data preceding each
evaluation window, record the resulting model version, and compare it with the
same baselines.
