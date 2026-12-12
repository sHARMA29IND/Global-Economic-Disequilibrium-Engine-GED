# Economic Reality Simulator (ERS)

A computational economic environment for simulating real-world decisions,
discovering hidden risks, identifying opportunities, and measuring the
difference between theoretical expectations and actual economic behaviour.

## Core product direction

ERS is a general-purpose, agent-based economic simulator. Its central model is
the interaction of households, companies, markets, banks, government, and
international trade through auditable transactions and shared economic
constraints. India-specific data importers, sector tables, and stock-market
calibration are empirical adapters that inform this model. Development
priority is the closed, reproducible economy engine, with each added mechanism
calibrated against independent observations before it is treated as reliable.
The current kernel work makes its random stream restorable and economic event
ordering explicit; see [Phase 6 status](docs/phase-6-status.md) for the separate
empirical adapter's coverage and limits.

Kernel RNG note: simulations now use a serialized SplitMix64 state so
snapshots resume the same random stream across platforms. Seeded outputs from
older builds that used `SmallRng` will differ and should be kept under their
original model version.

## Quickstart

```bash
cargo build --workspace
cargo test --workspace
```

## CLI

```bash
cargo run -p cli -- world create --agents 1000 --seed 42
cargo run -p cli -- simulate --months 12 --seed 42 --agents 1000
cargo run -p cli -- benchmark --agents 100000
```

### V0.2 synthetic economy

Run a deterministic economy with 10,000 agents (9,997 households, an employer,
a goods seller, and a supplier):

```bash
cargo run -p cli -- simulate --months 12 --seed 42 --agents 10000
```

The simulation runs payroll, a supplier invoice/payment, and market-cleared
purchases through double-entry ledgers. It checks each settlement, final cash
non-negativity, cash conservation, and inventory reconciliation before
reporting results. `cargo test -p cli` includes a 10,000-agent seeded
reproducibility check.

### V0.3 company decision comparison

Compare a baseline company with a proposed price change using paired demand
shocks:

```bash
cargo run -p cli -- compare --months 12 --runs 1000 --seed 42 \
  --price-change-percent 10 --demand-elasticity 1 --inflation 0.02
```

Both strategies start from the same company state and receive the same seeded
demand path for every run. The report compares average revenue, costs, profit,
ending cash, insolvency rate, and the alternative-minus-baseline deltas. The
prototype uses uniform monthly demand signals from 0.7 to 1.3, a linear
price-elasticity response, and the sample company parameters in the CLI; these
are explicit synthetic assumptions, not empirically calibrated forecasts.

### Phase 2 operating-company environment

Run a seeded company for three years with capacity, household demand, a
competitor price, payroll, supplier credit terms, and a bank working-capital
facility:

```bash
cargo run -p cli -- company simulate --months 36 --seed 42 \
  --price-change-percent 10 --supplier-payment-delay-months 2 \
  --demand-shock-start-month 13 --demand-shock-percent -35 \
  --supplier-cost-shock-start-month 13 --supplier-cost-shock-percent 25
```

The simulation caps production at configured capacity, varies demand with a
seeded monthly signal and the company's price relative to one competitor,
books material invoices to a supplier, pays wages to an employee cohort, and
settles or accrues credit with a bank. The report traces monthly sales,
production, cash, debt, supplier payables, and failure. It checks each
counterparty ledger and aggregate cash conservation. Supplier invoices use the
configured due-month delay; the bank facility has a bounded credit line, annual
interest accrued monthly and capitalized to debt, and principal repayments
from cash above the reserve.

This is a synthetic operating model, not an empirically calibrated company
forecast: demand, pricing response, capacity, wages, materials costs, and
credit terms are simplified assumptions. It does not yet model multiple
competing companies, production input stocks, taxes, or audited company data.

### Phase 3 paired operating-company analysis

Compare a price decision across paired Monte Carlo runs of the operating
company:

```bash
cargo run -p cli -- company compare --months 36 --runs 250 --seed 42 \
  --price-change-percent 10 --demand-elasticity 1 \
  --demand-shock-start-month 13 --demand-shock-percent -35 \
  --supplier-cost-shock-start-month 13 --supplier-cost-shock-percent 25
```

Each run compares baseline and alternative decisions with the same opening
customer cash and seeded monthly demand path. The report includes profit
percentiles, paired profit deltas, average sales and cash, bank debt, and
simulated failure rates. The percentiles describe this run set; they are not
confidence intervals, and failure rates are not real-world probabilities. The
workload is bounded to 2,000,000 simulated company-months across both
strategies. This analysis uses the same synthetic assumptions and limitations
as the operating-company model above.

### Phase 4 / V0.4 automated trap discovery

Search a bounded demand-drop and cost-inflation grid for insolvency under a
proposed pricing decision:

```bash
cargo run -p cli -- traps discover --months 36 --grid-points 11 \
  --max-demand-drop-percent 100 --max-cost-inflation-percent 100 \
  --price-change-percent 10 --demand-elasticity 1
```

The search reports the five least-stress failure scenarios, their monthly
cash/payables path, a baseline-price counterfactual, and tested fixed-cost
mitigation. It currently discovers pricing and liquidity traps for the
simplified company cash-flow model; grid frequency is not a real-world
probability.

### India MPCE distribution validation

Run the first India-only empirical holdout check:

```bash
cargo run -p cli -- validate india-hces
```

The lognormal model's rural and urban shape parameters are fitted from
MoSPI's [HCES 2022-23 report](https://www.mospi.gov.in/sites/default/files/publication_reports/Report_591_HCES_2022-23New.pdf)
using each sector's mean and median monthly per-capita consumption expenditure
(MPCE). It then predicts the share of the population below mean MPCE and
checks that statistic against the [HCES 2023-24 report](https://www.mospi.gov.in/sites/default/files/publication_reports/Final_Report_HCES_2023-24L.pdf),
which is held out from fitting. The acceptance tolerance is 3 percentage
points for each sector.

This validates only the cross-sectional MPCE distribution shape for rural and
urban India. It does not validate the broader ERS household dynamics, income
generation, or causal behavior.

### Phase 5 / V0.5 official India data and parameter provenance

The `economic-data` crate provides a typed catalog for parameter definitions
and observations. Each observation records its unit through its definition,
period, geography, sector, observed/estimated/assumed/calculated status, source,
optional uncertainty, and index base year. Duplicate observations, missing
definitions, non-finite values, and missing provenance for observed data are
rejected.

`india_reference_catalog()` currently includes source-linked reference values:

| Indicator | Reference value | Period and scope | Source |
|---|---:|---|---|
| PLFS labour-force participation rate | 60.1% | 2023-24, India, age 15+, usual status | [MoSPI PLFS](https://esankhyiki.mospi.gov.in/macroindicators?product=plfs) |
| PLFS worker-population ratio | 58.2% | 2023-24, India, age 15+, usual status | [MoSPI PLFS](https://esankhyiki.mospi.gov.in/macroindicators?product=plfs) |
| PLFS unemployment rate | 3.2% | 2023-24, India, age 15+, usual status | [MoSPI PLFS](https://esankhyiki.mospi.gov.in/macroindicators?product=plfs) |
| HCES monthly per-capita consumption | ₹4,122 rural; ₹6,996 urban | 2023-24, without imputation | [MoSPI HCES](https://esankhyiki.mospi.gov.in/macroindicators?product=hces) |
| RBI Financial Inclusion Index | 70.0 | March 2026 | [RBI release](https://www.rbi.org.in/scripts/FS_PressRelease.aspx?prid=63164) |
| RBI all-India House Price Index | 115.9 | Q4 FY2025-26, base 2022-23 | [RBI release](https://www.rbi.org.in/Scripts/BS_PressReleaseDisplay.aspx?prid=62833) |
| RBI consumer confidence and inflation expectations | survey indices and medians | November 2026, urban or rural survey populations | [UCCS](https://www.rbi.org.in/scripts/PublicationsView.aspx?id=24132), [IESH](https://www.rbi.org.in/scripts/PublicationsView.aspx?id=24133), [RCCS](https://www.rbi.org.in/scripts/PublicationsView.aspx?id=24134) |

These are observed reference or validation data, not calibrated causal inputs.
For example, RBI consumer-confidence and household inflation-expectation
surveys measure sentiment, not realized CPI inflation. Composite indices remain
diagnostic until their overlap and causal role are estimated. None of these
observations silently changes the existing synthetic simulations.

The official [MoSPI eSankhyiki MCP service](https://mcp.mospi.gov.in/) currently
advertises 34 datasets and 500+ indicators, including PLFS, HCES, ASUSE, ASI,
NAS, CPI, IIP, NFHS, GENDER, NSS surveys, TUS, UDISE, energy, environment, and
services. These cover many checklist domains, but availability of an official
series does not itself implement a model mechanism. Demographic cohorts,
health and education transitions, government and banking systems, trade,
infrastructure, firm networks, and national-accounting dynamics are not yet
implemented in ERS. Behavioral parameters such as elasticities and
pass-through still require estimation or explicit scenario assumptions.

`OperatingCompanyConfig::parameter_catalog()` exports the operating model's
economic inputs with `Assumed` status and identifies elasticity as an
uncalibrated behavioral parameter. This is metadata only; it does not change
the simulation. See the [full checklist-to-source coverage map](docs/india-parameter-coverage.md)
for implemented areas and remaining gaps.

The Phase 5 offline prediction archive stores versioned predictions and
source-labeled outcomes, evaluates only outcomes marked independent, reports
MAE/RMSE/interval coverage, fits a transparent least-squares calibration from
independent outcomes, and permits candidate promotion only after paired RMSE
improvement. Example commands:

```bash
cargo run -p cli -- reality record-prediction --archive data/normalized/predictions.json \
  --target revenue --period 2026-01 --model-version company-v1 --predicted 100000 \
  --interval-lower 80000 --interval-upper 120000
cargo run -p cli -- reality record-outcome --archive data/normalized/predictions.json \
  --target revenue --period 2026-01 --actual 95000 --source audited-result --independent
cargo run -p cli -- reality evaluate --archive data/normalized/predictions.json \
  --model-version company-v1
cargo run -p cli -- reality calibrate --archive data/normalized/predictions.json \
  --model-version company-v1
```

### Phase 6 / V0.6 India rice/wheat staple-market simulation

Run the aggregate rural and urban rice/wheat markets:

```bash
cargo run -p cli -- industry india-staples --months 12 \
  --people-per-segment 10000 --firms-per-market 5 \
  --supply-shock-percent 0 --demand-shock-percent 0 --price-elasticity 1
```

The monthly rice and wheat consumption quantities, MPCE, food budget shares,
and cereal expenditure shares are anchored to MoSPI's
[HCES 2023-24 report](https://www.mospi.gov.in/sites/default/files/publication_reports/Final_Report_HCES_2023-24L.pdf).
The cereal expenditure per person is divided by reported total cereal
consumption to estimate an average cereal unit value. The rice-to-wheat price
ratio is informed by a fixed
[AGMARKNET daily-price API](https://api.data.gov.in/resource/9ef84268-d588-465a-a308-a864a43d0070)
snapshot: rice's modal-price median was ₹4,100/quintal over 79 returned
records, while wheat's ₹2,875/quintal median used only the first 10 records
because the API rate-limited further retrieval. These are indicative reference
values, not national retail-price estimates; the price snapshot and HCES
quantities are from different years.

The number of people is a scale for each of the two segments, not an estimate
of India's population or a rural/urban population weighting. Suppliers are
stylized competitors with equal fixed monthly capacity. Supply and demand
shocks are constant over the run; prices respond through a constant-elasticity
demand curve, bounded between 0.5 and 3 times the reference price. Supplier
unit costs are assumed to be 75% of reference prices. The model checks market
clearing quantities, double-entry ledgers, cash conservation, and inventory
reconciliation. It does not model production decisions, stocks across years,
seasonality, transport, public procurement/PDS, taxes, or a full value chain,
and it is not an independently validated forecast.

For example, model a 20% supply shortfall and a 10% demand increase:

```bash
cargo run -p cli -- industry india-staples --months 12 \
  --supply-shock-percent -20 --demand-shock-percent 10
```

### Phase 6 / V0.6 official India listed-economy stress run

The exchange ingestion normalizes the active NSE/BSE equity universe and
exchange EOD quotes. The NSE filing importer fetches each symbol's latest
available integrated financial XBRL filing in the selected date window,
preserves every numeric XBRL fact in a long-form archive, and keeps a compact
statement panel for simulation. Install `ingestion/requirements.txt`, then
run the importer as documented in [Phase 6 status](docs/phase-6-status.md).

`india-listed-economy` consumes the actual listed-equity universe and latest
quotes, selected company financials, and the official 67-industry MoSPI
Supply and Use Table. The SUT intermediate-use matrix drives the industry
shock; reported company revenue, expenses and PBT form an issuer stress panel;
the actual quoted shares receive an explicit market-price scenario. The output
is JSON with every issuer filing and market observation, sector results,
coverage counts, and provenance.

This is an India listed-market and sector stress prototype, not a complete
whole-economy simulator. NSE financial filings do not cover BSE-only issuers in
the present open-data pipeline. The importer retains missing filings and
missing concepts as missing. A partial company graph now comes from 175 exact
legal-name matches in public structured order disclosures; 34 have a
cross-checked INR value, stated duration, and non-related-party status. This
is not a complete recurring supplier graph. A full issuer-to-SUT industry
crosswalk and company-bank exposure matrix are still missing. Read
[Phase 6 status](docs/phase-6-status.md) for the exact command and limitations.

Both SUT vintages use 5,600 exchange-listed equity ISINs, 7,427 EOD
observations, 2,373 successfully parsed NSE company filings, 1,233,979 numeric
XBRL facts, and 4,489 observed SUT coefficients. Under the same 20% Agriculture
final-demand shock, modeled gross output falls ₹392,481.81 crore (0.734%) with
2022-23 coefficients and ₹399,503.35 crore (0.694%) with 2023-24 coefficients.
The outputs are
`outputs/simulation-runs/india-listed-economy-contract-network-classified-sut-2022-23-2026-12-11.json`
and
`outputs/simulation-runs/india-listed-economy-contract-network-classified-2026-12-11.json`;
the cross-vintage comparison is
`outputs/simulation-runs/india-listed-economy-sut-vintage-comparison-2026-12-11.json`.

Observed NSE industry labels classify 915 of 2,648 current symbols and 892 of
the selected financial filings. They group company P&L results but are not an
issuer-to-MoSPI SUT crosswalk; the underlying labels date from 2012–2021.

### Historical company filings and public contract disclosures

The NSE result API returned 172,497 annual and quarterly filing rows for the
2,648 symbols in the current NSE universe, spanning 2007–2026. Statement
documents are fetched under a source-byte cap; the manifest holds current
per-document coverage. Equities announcement metadata reaches October 2021
under its current cap; SME metadata reaches December 2026. The archive has
6,314 structured order-event XBRL documents. Announcement attachments are
linked but not bulk-downloaded. Structured contract rupee values are used only
when the filing text reconciles to the raw XBRL value or identifies a scale
error. The annual revenue and PBT panel feeds recent historical trends into the
company baseline when available. Order-flow conversion defaults to zero
because disclosed awards are not recognized sales.
The full coverage, commands, field semantics, missing-data limits, and
source-volume boundary are documented in
[India listed-company historical filings](docs/india-public-company-history.md).
The follow-on [two-year index, constituent, and news attribution network](docs/india-index-news-attribution-network.md)
specifies the SENSEX/NIFTY50/NIFTY BANK data model, event windows, sources, and
coverage checks. The [network builder](ingestion/india/build_index_stock_news_network.py)
produces source-linked contribution and news-event edges from normalized CSVs.
Its required two-year historical inputs have not yet been acquired or populated.
The [market calibration workflow](docs/india-market-calibration.md) keeps
official index constituent weights separate from adjustable, walk-forward
fitted weights for news, macro, and global market factors. It cannot fit
coefficients until the historical feature panel is collected.

The network demo uses an illustrative company graph. The listed-economy run
also accepts exact-match observed order links. This example shocks demand for
orders from BHEL by 20%:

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
  --public-order-conversion-percent 10 --listed-equity-price-change-percent -10 \
  --output outputs/simulation-runs/india-listed-economy-contract-network-classified-2026-12-11.json
```

Under this scenario the linked Power Mech Projects supplier has a direct
−₹1.18 crore/month order-flow change, using the selected 10% order conversion
and 20% buyer-demand shock. This is a one-hop sensitivity, not repeat-order
behavior or a forecast. Run `cargo run -p cli -- serve` for the loopback-only
local company scenario dashboard. Phase 4 commercial and Phase 5 real-world
validation gates remain evidence-dependent; see
[Phase 4–6 status](docs/phase-6-status.md).
