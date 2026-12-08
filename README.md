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
