# India listed-company historical filings

The data collection is a source-linked archive for India-listed issuers. It
adds historical results and public exchange disclosures to the 10–11 December
2026 market/security snapshots. “All available” here means the records served
by the public NSE filing interfaces for the symbols in the supplied current
NSE security master. It does not imply complete India-wide or delisted-issuer
coverage.

## Historical financial results

The NSE financial-results interface returns quarterly and annual result rows
per symbol, including standalone/consolidated scope, audited status,
cumulative/non-cumulative treatment, reporting dates, revision/sequence
identifiers, and the original statement URL. The importer starts at 2007 and
keeps records in the requested date range.

```bash
python3 ingestion/india/import_nse_historical_results.py \
  --universe data/normalized/india-listed-securities-2026-12-10.csv \
  --from-year 2007 --to-year 2026 \
  --out data/normalized/nse-history \
  --max-source-bytes 800000000 --workers 4
```

Output under `data/normalized/nse-history/`:

- `result-metadata/<symbol>.json.gz`: every returned result row in range.
- `statements/<symbol>/*.xml` and `*.html`: original exchange-hosted statement
  documents, with their original sequence/period identifiers.
- `statements/<symbol>/*.facts.jsonl.gz`: extracted numeric XBRL facts or
  labeled legacy statement rows. Original reported values, units, periods,
  filing scope, audit status, and source URLs are retained. Legacy HTML values
  are not silently converted to rupees because rows can mix money, shares,
  percentages, and per-share figures.
- `nse-historical-results-manifest.json`: requested/received coverage, source
  bytes, parsed-fact counts, failed links, and source document paths.

After the statement archive is acquired, build the annual P&L panel used by the
economy scenario:

```bash
python3 ingestion/india/build_nse_company_annual_history.py \
  --history-dir data/normalized/nse-history/statements \
  --out data/normalized/india-listed-company-annual-history.csv \
  --from-year 2007 --to-year 2026
```

The economy scenario can consume that annual panel with
`--historical-financials data/normalized/india-listed-company-annual-history.csv`.
For companies with history, the model uses the median of up to five recent
annual revenue growth observations to trend the reported monthly revenue
baseline, and the median PBT margin to set the historical margin baseline.
Those observations must fall within five years of each company's selected
financial filing; older partial history remains archived but does not drive a
current baseline. Outlier growth rates below −95% or above +500% are excluded.
The model reports per-company history counts and trend inputs; annual values
remain nominal and are not inflation-adjusted.

Structured contract disclosures can be supplied with
`--contract-disclosures data/normalized/nse-history/india-listed-structured-contract-disclosures.csv`.
The model reports the disclosed order count/value and a monthly execution-rate
proxy for orders with a stated day count. That proxy is not recognized sales;
`--public-order-conversion-percent` is an explicit scenario control (default
0%) for the share included in the issuer revenue baseline. The execution
start date and amount recognized are not observed by the award filing, so do
not interpret the proxy as booked revenue or a forecast.

The XBRL amount field has inconsistent issuer scale use. The archive preserves
the raw value and unit in `contract_value_reported`,
`contract_value_rupees_reported`, and the per-event raw facts. The separate
`contract_value_rupees` field is populated only when an explicit rupee amount
and scale in the filing narrative reconcile to the raw amount or reveal a
factor-of-10,000,000 scale error. Conflicting or ambiguous amounts are excluded
from simulated INR flows.

Financial results may restate periods and may include both annual and
quarterly, cumulative and non-cumulative, standalone and consolidated
statements. Keep those distinctions when creating simulation inputs. Missing
values mean “not reported or not retrieved”; they are never interpreted as
zero.

## Public projects and contracts

The official NSE corporate-announcements API is archived by month from
1 January 2007. The archive keeps each returned filing field and attachment
URL. A second stream flags announcement text containing project/order/contract
terms for review. Recent structured award/Para B XBRL events are saved
separately when returned by the exchange.

```bash
python3 ingestion/india/import_nse_company_history.py \
  --from-date 01-01-2007 --to-date 11-12-2026 \
  --segments sme \
  --out data/normalized/nse-history \
  --max-source-bytes 780000000
python3 ingestion/india/import_nse_company_history.py \
  --from-date 01-01-2007 --to-date 11-12-2026 \
  --segments equities \
  --out data/normalized/nse-history \
  --max-source-bytes 780000000
```

The monthly `announcements/` archive is the full metadata stream;
`project-contract-matches/` is a keyword shortlist, not a verified label or a
complete contract database; `structured-awards/` preserves recent structured
records where the API exposes them. Download and normalize the structured
award/contract XBRL filings with:

```bash
python3 ingestion/india/import_nse_structured_award_details.py \
  --root data/normalized/nse-history --max-total-source-bytes 780000000
```

This produces `india-listed-structured-contract-disclosures.csv` with disclosed
company, counterparty, award date, amount/unit, contract nature, and execution
period, plus per-event JSONL files retaining every XBRL fact. The announcement
archive retains source attachment links but does not bulk-download every
unstructured attachment. Older project
and contract facts often occur only in those attached filings, so the link and
keyword match are evidence for follow-up extraction, not proof of a contract
amount, award date, remaining value, or completion status. Disclosures that a
company never made public cannot be recovered from an exchange feed.

Build a sparse listed-to-listed relationship panel from new order events using
exact normalized legal names only:

```bash
python3 ingestion/india/build_listed_contract_network.py \
  --universe data/normalized/india-listed-securities-2026-12-10.csv \
  --disclosures data/normalized/nse-history/india-listed-structured-contract-disclosures.csv \
  --out data/normalized/india-listed-company-contract-network.csv
```

The current structured archive yields 175 exact-match relationships among
161 current issuers. Ninety-five have a cross-checked rupee value; 34 also have
a stated single execution duration and non-related-party status. The graph
includes XBRL provenance and event-based direction. It is a sparse set of
disclosed contracts, not a recurring purchasing register.

Create a snapshot of observed NSE industry labels from the downloaded
announcement records:

```bash
python3 ingestion/india/build_nse_company_industry_classifications.py
```

The current join classifies 915 of 2,648 current NSE symbols from exchange
`smIndustry` fields (latest archive dates span June 2012–October 2021). These
labels can group issuer stress results but are not an issuer-to-MoSPI SUT
crosswalk.

## Coverage and licensing boundary

- The filing universe is the current NSE symbol list. It omits companies that
  delisted before the snapshot unless a source endpoint returns them under a
  surviving current symbol. Ticker changes and mergers can break continuity.
- This does not yet provide historical financial results for BSE-only issuers.
  BSE listing membership and exchange prices are in the market snapshot. BSE
  publishes a [financial-results page](https://www.bseindia.com/corporates/Comp_Resultsnew.aspx)
  and a [latest-results RSS feed](https://www.bseindia.com/Data/XML/FinancialResultsFeed.aspx),
  but this collector has not acquired a reliable bulk historical feed for the
  full BSE-only universe.
- NSE's [published data disclaimer](https://betanseapi.nseindia.com/static/nse-disclaimer)
  describes free research-oriented access below a 2 GB aggregate threshold for
  accredited academic institutions, recognized research organizations, and
  think tanks; voluminous datasets above the threshold are chargeable. Any
  commercial or other non-research use needs the applicable NSE permission or
  data license. The historical results and announcement importers enforce
  separate caller-set source-byte caps, not one shared aggregate cap. Their
  manifests record those sources; the latest-financials importer does not
  record response bytes, so total NSE acquisition volume is not fully
  auditable from the current manifests alone. Do not use these separate caps
  as proof that combined volume or usage rights are compliant.
- Historical result metadata is complete for the current 2,648 NSE symbols:
  172,497 annual and quarterly filing rows point to 153,529 unique statement
  documents. Statement retrieval is resumable and per-document coverage is
  recorded in `nse-historical-results-manifest.json`; a byte cap can leave some
  statement links uncollected or unavailable.
- The equities announcement archive currently reaches October 2021 under its
  source cap. The SME feed reaches December 2026. Recent structured contract
  XBRL events are a separate 2024–2026 archive. Keyword matches are noisy and
  unstructured attachment details are not extracted.
- Public statements are issuer disclosures, not a uniform statistical panel.
  Filing gaps, changing accounting taxonomies, restatements, and inconsistent
  company classifications must remain visible in any model.

For simulation, use the long-form historical statements to build company
time-series features. The current equity quote file is a single-day market
snapshot, not a 2007-to-date OHLCV archive. Observed NSE industry labels group
some company results but do not map them to MoSPI's 67 SUT industries. The SUT
represents aggregate industry input flows; the exact-match order graph captures
only a small number of publicly disclosed company counterparties.
