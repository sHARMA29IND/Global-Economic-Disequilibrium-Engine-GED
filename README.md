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
