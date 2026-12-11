# Blueprint Phases 4–6 status

This status maps directly to the user-supplied ERS Blueprint v1.0. Software
features can be implemented locally; commercial and empirical acceptance gates
need external evidence and are not inferred from a passing test suite.

| Phase | Blueprint acceptance | Current status |
|---|---|---|
| 4 — Commercial MVP | Web interface, account management, authorized company-data upload, reports, payment integration | A loopback-only local dashboard accepts a JSON scenario and returns a report. There is no account system, payment-provider integration, paid customer, repeat-purchase evidence, or contribution-margin evidence. Those business gates remain open. |
| 5 — Reality learning | Prediction archive, outcome collection, calibration, statistical evaluation, versioned deployment; independent outcomes and demonstrable model improvement | Offline archive, source-tagged outcomes, holdout-only MAE/RMSE/interval coverage, least-squares calibration, paired model comparison, and guarded active-version promotion are implemented. No independent company outcome dataset has been supplied, so real-world improvement and deployment acceptance remain unverified. |
| 6 — Industry simulation | Interconnected companies, supply chains, sector behavior, banking interactions, disturbance propagation using empirically defensible relationships | `india-listed-economy` joins actual NSE filings, NSE/BSE market observations, MoSPI's 67-industry Supply and Use Table, and public NSE order disclosures. Measured SUT coefficients drive sector shock propagation. A sparse company graph now uses 175 exact legal-name matches from structured orders; 34 links have cross-checked INR values, stated duration, and non-related-party status. A targeted buyer shock changes the linked suppliers' order-flow revenue in the company panel. The gate remains partial: this is not a recurring supplier register, a complete issuer-to-SUT crosswalk, or a company-bank exposure matrix; direct company propagation stops after one contract edge. |

## Run the local features

```bash
cargo run -p cli -- serve
cargo run -p cli -- industry network-demo --months 12 \
  --shock-start-month 4 --shock-sector agriculture --shock-percent -40
```

## Official India data run

Acquire a fresh NSE financial filing panel (latest filing per NSE symbol, from
January 2025 through the requested date) after installing
`ingestion/requirements.txt`:

```bash
python3 -m pip install -r ingestion/requirements.txt
python3 ingestion/india/import_nse_company_financials.py \
  --universe data/normalized/india-listed-securities-2026-12-10.csv \
  --from-date 01-01-2025 --to-date 11-12-2026 --workers 2
```

The importer writes a compact company P&L/balance-sheet file, a long-form file
with all numeric XBRL facts (including dimensioned facts), and a coverage/error
manifest under the ignored `data/normalized/` directory. Missing filings and
taxonomy concepts remain missing. The financial feed covers NSE-listed
symbols; BSE exposes a financial-results page and latest-results RSS feed, but
this pipeline has not acquired a reliable bulk historical feed for BSE-only
issuers. Do not treat the result as complete India-wide issuer financial
coverage.

Snapshot pulled 11 December 2026: the source exchange universe contains 5,600
unique equity ISINs, including 2,648 NSE symbols. The financial query selected
2,380 NSE symbols; 2,373 XBRL documents parsed, of which 2,321 had revenue,
expenses, and PBT. Seven XBRL URLs returned 404; 268 symbols had no selected
filing in the 1 January 2025–11 December 2026 window. The successful records
contain 1,233,979 numeric facts. The 10 December 2026 EOD quote file contains
7,427 exchange observations, covering 4,957 of the 5,600 ISINs; the other 643
remain unquoted. See the importer manifest for each missing symbol and failed
URL.

Run one scenario that consumes the exchange universe and quotes, company
filings, and the MoSPI supply-use network:

```bash
cargo run -p cli -- industry india-listed-economy \
  --universe data/normalized/india-listed-securities-2026-12-10.csv \
  --quotes data/normalized/india-listed-eod-quotes-2026-12-10.csv \
  --financials data/normalized/india-listed-company-financials-2026-12-11.csv \
  --contract-disclosures data/normalized/nse-history/india-listed-structured-contract-disclosures.csv \
  --contract-network data/normalized/india-listed-company-contract-network.csv \
  --industry-classifications data/normalized/india-listed-company-industry-classifications.csv \
  --contract-network-buyer-symbol BHEL \
  --contract-network-buyer-demand-change-percent -20 \
  --coefficients data/normalized/india-sut-industry-coefficients-2023-24.csv \
  --industry-output data/normalized/india-sut-industry-output-2023-24.csv \
  --industry Agriculture --industry-final-demand-change-percent -20 \
  --company-revenue-change-percent -10 --company-cost-change-percent 10 \
  --public-order-conversion-percent 10 \
  --listed-equity-price-change-percent -10 \
  --output outputs/simulation-runs/india-listed-economy.json
```

This joins observed baselines but does not infer a company-to-sector causal
map. The SUT coefficients are national industry accounting relationships. The
contract links are exact-name matches from new structured award disclosures;
ambiguous and fuzzy matches are excluded. The report embeds company filing
URLs, quote observations, industry impacts, contract links, and coverage. In
the BHEL example, a 20% buyer-demand decrease, 10% order conversion, and 10%
general issuer-revenue decrease produce a direct −₹1.18 crore/month order-flow
change for Power Mech Projects. This is a one-hop scenario sensitivity, not a
forecast.

The same run has now been executed against both MoSPI table vintages, each with
the 10 December 2026 market snapshot and 11 December 2026 company filings. A
20% Agriculture final-demand shock reduced modeled gross output by
₹392,481.81 crore (0.734%) under 2022-23 coefficients and ₹399,503.35 crore
(0.694%) under 2023-24 coefficients. These are separate input-output table
vintages, not combined accounting periods. The issuer-panel assumption of a
10% revenue decrease and 10% expense increase moved the monthly PBT sum for
the 2,321 complete statements from ₹159,255.07 crore to −₹56,281.89 crore.
The panel combines filing periods and scopes; its sum is not a national-accounts
total or a validated forecast. The historical statement archive currently has
no annual observations within the five-year company-baseline trend window. The
2023-24 and 2022-23 reports are
`outputs/simulation-runs/india-listed-economy-contract-network-classified-2026-12-11.json`
and
`outputs/simulation-runs/india-listed-economy-contract-network-classified-sut-2022-23-2026-12-11.json`.
The machine-readable cross-vintage summary is
`outputs/simulation-runs/india-listed-economy-sut-vintage-comparison-2026-12-11.json`.

Historical result metadata returned 172,497 annual and quarterly rows for all
2,648 current NSE symbols, with 153,529 unique statement URLs. Statement
retrieval is resumable and capped by source bytes; use the per-document job
records in `nse-historical-results-manifest.json` for current coverage. The
equities announcement feed currently reaches October 2021 under its source
cap, while the SME feed reaches December 2026. The keyword shortlist is not
verified contract data, and announcement attachments are retained as links
rather than bulk-downloaded.

The 6,314 structured order-event files preserve every source XBRL fact. A
simulation rupee amount is populated only when the explicit rupee amount and
scale in the filing text reconcile to the XBRL value or reveal a factor of
10,000,000 XBRL scale error. Conflicting or ambiguous amounts remain in the
raw record and are excluded from simulated INR flows.

The observed NSE announcement industry labels classify 915 of 2,648 current
NSE symbols, including 892 of the 2,373 selected company filings. They support
company P&L grouping in the output; their latest archived dates are from
June 2012–October 2021, and they are not a MoSPI SUT crosswalk.

The dashboard binds only to `127.0.0.1`; it has no user accounts and should not
be exposed as a public service. It accepts a synthetic `OperatingCompanyConfig`
JSON document and returns a simulation report. It is a local product prototype,
not the complete commercial MVP.

The reality archive is an offline JSON file. Independent outcome eligibility
is an explicit caller-supplied flag and source label; it does not authenticate
data or prove independence. Least-squares calibration is diagnostic until it
is evaluated on a separate holdout. Promotion compares candidate and incumbent
RMSE on the same target-period records and requires a caller-selected minimum
sample. It does not automatically recalibrate parameters or deploy executable
models.

The separate `network-demo` remains an illustrative acyclic supplier graph
with assumed coefficients. The listed-economy run now uses actual MoSPI
industry coefficients and one-hop public contract links, but it does not claim
audited inter-company settlement, multi-bank balance sheets, a complete
supplier graph, or independently validated causal propagation. Phase 6's full
research acceptance gate therefore remains open.
