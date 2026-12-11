# India market calibration and editable factor weights

## Four-year collection status

The local, capped snapshot is in
`data/india-market-calibration-2022-12-11_2026-12-11/`. It covers 11 December
2022 through 11 December 2026 and is kept out of Git because it contains raw
exchange data and third-party series with research-use terms. The collection
uses public [NSE Indices historical data](https://www.niftyindices.com/reports/historical-data),
the [BSE index archive](https://www.bseindia.com/indices/IndexArchiveData.html),
and [FRED graph CSV downloads](https://fred.stlouisfed.org/help/data/downloading/using-the-download-data-link/).

It currently contains 11,915 daily OHLC rows across SENSEX and 11 NIFTY indexes,
10,923 NIFTY total-return observations, 17 candidate factor features per index,
the raw reference series, and generated calibration/event-study artifacts. It uses
about 131 MB of the hard 10,000,000,000-byte cap. No external drive is needed.
Calibration targets use price-index closes consistently; NIFTY TRI values are
retained separately because the collected SENSEX source did not include a
matching SENSEX TRI series.

The fitted daily inputs are lagged S&P 500 and NASDAQ returns, same-session
Nikkei close return, VIX level, U.S. 2-year and 10-year yield changes, Brent
and WTI returns, broad U.S. dollar return, USD/INR return, RBI repo level, and
repo change. `macro.inr_per_usd_return_pct` is positive when USD/INR rises (the
rupee weakens); `global.usd_broad_return_pct` is positive when the broad
trade-weighted U.S. dollar strengthens. Those are separate currency signals.
Tokyo closes at 15:30 JST (06:30 UTC), before the India close at 15:30 IST
(10:00 UTC); the other daily FRED inputs are aligned to a prior source date.
The RBI repo series is built from the official RBI rate history, with 2026
changes linked to their dated MPC releases.

The [World Bank Pink Sheet](https://www.worldbank.org/en/research/commodity-markets)
adds monthly gold prices plus energy, metals/minerals, and agriculture price
indexes to the fitted factor set. The retained workbook also has monthly
series for copper, aluminum, iron ore, nickel, silver, coal, natural gas,
wheat, palm oil, and other commodities; the extract has 16,251 monthly rows
across 21 series and is saved as `world_bank_commodity_monthly.csv`. The latest
workbook was updated 2 December 2026. Monthly returns are delayed by two
calendar months after their source month to avoid guessing an exact historic
release day. They repeat across daily rows, so there are about 49 distinct
monthly signals over this four-year panel, not 992 independent commodity
observations. To limit overfitting, the daily model fits gold and the three
major commodity groups; individual copper, aluminum, iron ore, nickel, silver,
coal, natural gas, wheat, and palm oil series remain available in the monthly
file for sector-specific follow-up, but do not each receive a separate fitted
weight yet. Brent and WTI also enter separately as daily oil-market signals.

For broader INR strength, a separate candidate uses the [BIS Broad Effective
Exchange Rate for India](https://fred.stlouisfed.org/series/NBINBIS). A rising
index indicates INR appreciation against a trade-weighted basket; its monthly
return is delayed by two calendar months. The preferred exploratory fit leaves
this candidate out: it improved holdout MAE for only 3 of 12 indexes versus
the 16-factor commodity fit and reduced the number beating simple baselines
from 7 to 5. The 17-factor candidate remains available for sensitivity runs.
RBI also publishes official 40-currency NEER/REER tables
([RBI methodology and coverage](https://www.rbi.org.in/SCRIPTs/PublicationsView.aspx?id=24094)).

These are global USD monthly prices, not Indian rupee futures. The [MCX
exchange](https://www.mcxindia.com/technology/datafeed) describes end-of-day
commodity OHLC, volume, and open interest, and says historical contract data
is provided on request under its data-feed terms. The current commodity factor
fit therefore uses the compact public global benchmark series rather than
pretending it has daily MCX futures. A currency-converted Indian commodity
price panel would be a later improvement.

The downloaded monthly India CPI and 10-year government yield series are
reference-only. They are excluded from the fit because the keyless CSV does
not supply historical point-in-time vintages and precise publication
timestamps. The weekly high-yield spread is also retained raw but excluded
because its coverage would discard too many daily sessions.

The World Bank workbook and BIS effective-exchange-rate CSV are current
releases, not complete archives of past published vintages. Their monthly
features are delayed by two calendar months and are useful as exploratory
global-cost and currency proxies, but that lag does not recover each historical
revision. Treat the associated weights as provisional until as-published
monthly vintages or licensed daily sources are available.

The retained collection does **not** include historical stock-level OHLCV,
point-in-time index constituents/weights, or broad article-level news. The
GDELT historical volume-timeline request returned HTTP 429 from this server,
so no category timeline or news coefficient has been collected. The local RBI
event study covers seven repo-rate changes only; it is not a general
news-category study.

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
    "macro.inr_per_usd_return_pct": 1.0,
    "commodity.gold_usd_return_pct": 0.8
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

## Current fit and limits

The preferred exploratory artifact is
`data/india-market-calibration-2022-12-11_2026-12-11/calibration/weights_market_macro_commodity_v1.json`.
It contains standardized coefficients for 12 indexes and 16 factors per
index, with 992 complete observations per NIFTY index and 991 for SENSEX. Each
model uses the earliest
60% for fit, the next 20% for validation, and the latest 20% for a chronological
holdout. The final block is 20 February–11 December 2026 for most NIFTY indexes.
The 17-factor INR-NEER candidate is
`calibration/weights_market_macro_commodity_currency_v1.json`. Side-by-side
11-, 16-, and 17-factor results are in
`calibration/factor_set_comparison_macro_commodity_currency.json`.

On the latest holdout, 7 of 12 models beat both zero-return and training-mean
MAE baselines with the 16-factor fit, up from 2 of 12 with the prior 11-feature
set; MAE improved against that prior set for all 12 indexes on the same holdout
sessions. The separate 17-factor INR-NEER candidate beat both baselines for 5
of 12 indexes. The three headline indexes still miss the simple baselines:
NIFTY 50 MAE is 0.774%
versus 0.750% for zero and 0.750% for the training mean; NIFTY BANK is 0.935%
versus 0.918% and 0.920%; SENSEX is 0.841% versus 0.777% and 0.778%. Commodity
features are monthly, repeated on daily sessions, and sourced from the latest
workbook vintage; coefficient signs vary by index. Treat those weights as
provisional rather than standards. They are empirical sensitivity estimates,
not production defaults or forecast claims. The holdout was viewed during
feature development and is no longer an untouched final check.

The event study is stored at
`data/india-market-calibration-2022-12-11_2026-12-11/calibration/rbi_policy_event_summary.json`.
It finds seven repo-rate changes and 84 index/event rows. The observed rate
changes are not consensus surprises; returns around them include other
information, so the results are descriptive associations only. Seven events
are too few for a stable news-category coefficient.

**Current readiness:** benchmark-level historical factor fitting now includes
currency and global commodity proxies, but the full market simulation is not
ready. It still needs a
usable historical news panel and point-in-time stock membership/returns to
model constituent effects. The fitted JSON is not consumed by the Rust market
scenario command. Do not fill missing news weights with assumed values. GDELT's
public timeline modes are the intended source to retry; its [article-list
backfile](https://blog.gdeltproject.org/gdelt-article-list-historical-backfile-2020-to-present/)
is much larger and cannot be treated as a compact article-level panel without
bounded filtering. The collector's optional GDELT probe currently requests
category volume only; it has not collected tone or article-level records.

For methodological grounding, the RBI's empirical work discusses transmission
of oil, exchange-rate, and government-yield shocks to Indian sectors
([RBI research publication](https://www.rbi.org.in/Scripts/PublicationsView.aspx?id=21626)).
Those variables are included as measured inputs; their fitted coefficients
come from the collected four-year panel, not from hard-coded literature
weights. The score remains an association measure, not causal evidence.
