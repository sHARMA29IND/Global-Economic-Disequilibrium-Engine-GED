# India index, constituent, and news attribution network

## Goal and period

Build a dated network for the four years ending 11 December 2026, starting with
S&P BSE SENSEX, NIFTY 50, and NIFTY BANK. Add other headline and sector indices
through configuration (for example NIFTY 500, NIFTY IT, and NIFTY Financial
Services).

Four years of index OHLC history have now been collected locally for SENSEX,
NIFTY 50, NIFTY BANK, NIFTY Financial Services, NIFTY IT, NIFTY Auto, NIFTY
FMCG, NIFTY Pharma, NIFTY Metal, NIFTY 500, NIFTY MIDCAP 150, and NIFTY
SMALLCAP 250. NIFTY total-return series are also stored separately. The
dedicated dataset is at
`data/india-market-calibration-2022-12-11_2026-12-11/` and uses about 131 MB of
its 10 GB cap, including USD/INR, trade-weighted currency, and monthly global
commodity factors. It is
local-only because raw exchange data and some factor series have source terms
limiting redistribution.

The network still has no four-year stock OHLCV panel, historical point-in-time
index membership/weights, or article-level news. GDELT historical volume
timeline requests from this server returned HTTP 429. The existing company filings and
contract network are separate sources and do not fill those gaps. In
particular, the local equities-announcement archive reaches only October 2021,
so it cannot provide company news for this period.

The builder is [build_index_stock_news_network.py](../ingestion/india/build_index_stock_news_network.py).
It transforms normalized, source-linked CSVs into network edges and a coverage
manifest. It does not download or fabricate historical inputs. The four-year
network is partially populated at the index level, not at the stock membership,
stock-price, or article-link level.
For empirical, editable weights on aligned news, macro, and global-market
features, see the [market calibration workflow](india-market-calibration.md).

## Network objects

| Object or edge | Meaning | Required evidence |
|---|---|---|
| Index → stock membership | A stock was in an index on a given session, with its investible weight | Point-in-time constituent/weight record, effective date, source |
| Stock → index return contribution | Mechanical contribution to that index's daily return | Session weight and corporate-action-adjusted stock return |
| Stock → market sensitivity | Rolling beta and leave-one-stock-out residual return | Synchronized index and stock price history; prior-window-only estimation |
| Index ↔ global market factor | Rolling association with a time-aligned factor change | Factor observation timestamp no later than Indian close; source and alignment method |
| Article → company/index | An article refers to a company or index | Original URL, publication timestamp, source, language, entity-match evidence |
| Article → price reaction | Returns in the first post-publication close and later sessions | Timestamp-aligned event window, broad-market/sector benchmark, estimated abnormal return |

For a constituent with a 10% opening weight and a 5% return, the direct
single-stock contribution is about 0.5 percentage points before index-method,
dividend, corporate-action, and rounding residuals. The model should report
that residual rather than force contributions to equal the published index
return.

## Normalized inputs

The future build step should accept source-linked CSVs with these minimum
fields:

- `index_daily.csv`: session date, index symbol, OHLC, close or total-return
  close, volume/turnover if published, and source URL.
- `index_constituents.csv`: effective session date, index symbol, ISIN, symbol,
  investible weight, and source URL. Weights must be point-in-time and aligned
  to the return session; current membership must never be projected backwards.
- `stock_daily.csv`: session date, ISIN, OHLC, close and, where
  licensed/available, adjusted or total-return close, volume, turnover,
  trade count, and source URL. Available OHLCV fields are copied onto the
  daily index-stock edge alongside the return and contribution.
- `news_articles.csv`: publication timestamp with timezone, title, URL, source
  domain, language, deduplication key, matched symbols/indexes, entity-match
  method and evidence, event/topic tags, and tone/sentiment if available.
- Optional `market_factors.csv`: India session date, factor symbol, numeric
  change, unit, observation timestamp in UTC, alignment method, and source.
  Useful series include S&P 500, Nasdaq, Hang Seng, Nikkei, Brent, gold,
  USD/INR, DXY, VIX, U.S. Treasury yields, and FII/DII flows. For each Indian
  session, the factor observation must be available by the NSE/BSE close;
  using a same-calendar-day U.S. close would introduce look-ahead.

Each input can include a `source_record_id`; the generated market edges retain
those IDs and source URLs. Stock returns use the exact previous observed
session for the same index. The builder skips a return if either adjacent
session's price is absent or if its price basis changes.

The resulting edges should retain the input row IDs and source URLs. Missing
prices, missing weights, and unmatched stories remain uncovered; they are not
zeros. A news event is linked to a price window by its publication time, not
merely its calendar date.

## Attribution method

1. Calculate index and adjusted stock returns by trading session.
2. Calculate stock contributions from the point-in-time constituent weight.
3. Estimate rolling beta using only earlier sessions and a benchmark that
   excludes the stock's own index contribution.
4. Resolve news entities using identifiers and aliases, and save the matched
   text/evidence. Keep ambiguous matches unlinked.
5. Measure first-session and three-session returns after each article at the
   first post-publication close. Compare the stock with its index and report
   the cumulative abnormal return only when the prior-window beta is available.
6. Compare index returns with global-factor changes using only observations
   available by the Indian close, and estimate rolling beta/correlation from
   prior sessions. These are associations, not causal effects.
7. Deduplicate syndicated articles, record source diversity, and retain event
   overlap so earnings, macro releases, and geopolitical stories are not each
   presented as the sole cause of the same move.

The output describes contribution and event-study association. Price movement
around a story does not prove that the story caused the move. A causal claim
would require a defensible identification strategy and controls for overlapping
news, scheduled releases, market-wide shocks, liquidity, and endogeneity.

## Source and coverage constraints

- NSE publishes historical index values and security-wise price/volume archive
  downloads. BSE publishes SENSEX factsheets and market archives. The
  collection should use official exchange sources and retain the exact query,
  file, period, and retrieval date.
- NSE Indices describes end-of-day index constituent data as a subscription
  product that includes identifiers, market capitalization, weights, and
  prices. Public index pages and factsheets provide useful dated snapshots,
  but must not be treated as a complete daily historical weight feed without
  checking their archive coverage and terms.
- GDELT offers historical news data and article metadata, but its raw news
  knowledge graph is very large. For this four-year project, use targeted entity
  queries or a bounded cloud query; do not download the whole global corpus.
  GDELT coverage and entity extraction are not exhaustive, and article links
  can expire.
- Before market or constituent data are collected for research or product use,
  confirm the applicable exchange terms, eligibility, volume thresholds, and
  redistribution rights. Raw exchange datasets must not be placed in the
  public Git repository without permission.

The historical index page is available from [NSE Indices](https://www.niftyindices.com/reports/historical-data),
and NSE's [historical reports](https://www.nseindia.com/resources/historical-reports-capital-market-daily-monthly-archives)
list index and security price/volume archives. NSE Indices says its daily
constituent product includes identifiers and weights and is a
[subscription product](https://www.niftyindices.com/offerings/data-subscription);
this is the main completeness gap for precise daily contribution attribution.
BSE's [SENSEX factsheets](https://www.bseindices.com/Downloads/Factsheet/Factsheet_BSESENSEX_Dec2024.pdf)
provide dated constituent/weight examples, but snapshots must not be silently
treated as daily observations. The [GDELT historical article-list backfile](https://blog.gdeltproject.org/gdelt-article-list-historical-backfile-2020-to-present/)
covers the requested dates; finding all India-relevant stories among global
coverage still requires bounded queries and entity resolution.

To build once those inputs are collected and normalized:

```bash
python3 ingestion/india/build_index_stock_news_network.py \
  --index-daily data/normalized/index_daily.csv \
  --constituents data/normalized/index_constituents.csv \
  --stock-daily data/normalized/stock_daily.csv \
  --news data/normalized/news_articles.csv \
  --market-factors data/normalized/market_factors.csv \
  --out data/normalized/index-news-network
```

Omit `--market-factors` until that optional input is available.

The output directory contains daily index-stock contribution edges, optional
index to global-factor association edges, article to stock/index event links,
and a manifest. Article event links carry the exact
session dates, requested and observed session counts, first-session reaction,
three-session cumulative reaction, and a fixed “event-study association only”
label. They do not state that an article caused a move.

## Acceptance checks

- Every index session has one observed index level and a documented source.
- Constituent weights are point-in-time, sum to approximately 100% for each
  covered index/session, and show explicit coverage gaps.
- Weighted stock contributions reconcile to the index return within a reported
  residual; no future constituent list or future price enters an earlier row.
- Every article edge retains timestamp, source URL, entity-match evidence, and
  the benchmark/return window used for its event study.
- Reports label the result as measured contribution or event-study association,
  never as proven news causation without an identification design.
