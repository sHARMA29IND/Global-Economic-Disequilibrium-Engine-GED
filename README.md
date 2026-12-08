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
