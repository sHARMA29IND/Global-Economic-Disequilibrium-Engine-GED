# Economic Reality Simulator (ERS)

A computational economic environment for simulating real-world decisions,
discovering hidden risks, identifying opportunities, and measuring the
difference between theoretical expectations and actual economic behaviour.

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

### V0.4 automated trap discovery

Search a bounded demand-drop and cost-inflation grid for insolvency under a
proposed pricing decision:

```bash
cargo run -p cli -- traps discover --months 36 --grid-points 11 \
  --max-demand-drop-percent 100 --max-cost-inflation-percent 100 \
  --price-change-percent 10 --demand-elasticity 1
```

The search reports the five least-stress failure scenarios, their monthly
cash/payables path, a baseline-price counterfactual, and tested fixed-cost
mitigation. It currently discovers pricing and liquidity traps for this
synthetic company model; grid frequency is not a real-world probability.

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

### India rice/wheat staple-market simulation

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
