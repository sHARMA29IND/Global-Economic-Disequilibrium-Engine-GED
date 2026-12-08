# ERS Phase 1 — Code Review

**Commit:** `dc6aacb` — `chore: initialise ERS workspace — Phase 1 foundation`
**Recorded build evidence:** `cargo build --workspace: ok` / `cargo test --workspace: 14 tests, 0 failed`

---

## Review scope

Verification of the seven specific requirements listed in the task, based on reading all source files and reasoning about correctness. The test suite was not re-run; the commit message evidence was accepted per review instructions.

---

## Requirement checks

### 1. `cargo build --workspace` exits 0
Confirmed by commit message evidence. All nine workspace members are listed in the root `Cargo.toml` and their `Cargo.toml` files declare only workspace-available dependencies (`rand`, `clap`, `serde`, `thiserror`, plus intra-workspace crate deps). No unresolved dependency or syntax error found in source files. **PASS**

### 2. `cargo test --workspace` — 14 tests, 0 failures
14 `#[test]` attributes located across the workspace:
- `crates/accounting` — 3 tests
- `crates/transactions` — 3 tests
- `crates/markets` — 3 tests
- `crates/companies` — 2 tests
- `crates/households` — 2 tests
- `crates/kernel/tests/integration_test.rs` — 1 test

Total = 14, matching the commit record. **PASS**

### 3. Kernel integration test — snapshot/restore determinism
`snapshot_restore_determinism` in `crates/kernel/tests/integration_test.rs`:
- Creates `WorldState` with seed=42, advances 100 ticks, calls `snapshot()`.
- Restores and advances 50 ticks twice; asserts tick values match (150 == 150 — trivially true).
- Asserts `v1 == r1` and `v2 == r2`: both restores call `SimRng::new(42 ^ 100 * 0x9e3779b97f4a7c15)` with identical inputs, so `next_u64()` outputs are identical. The determinism guarantee holds.

One design note (not a blocker): `snapshot()` advances the live RNG by one draw to populate `rng_state`, but `restore()` re-seeds from `run_seed ^ current_tick * K` rather than replaying the saved RNG state. This means the post-restore RNG stream differs from what it would have been had the original run continued past tick 100 — i.e., full RNG continuity is not restored from snapshot. The test does not verify that property and the task does not require it, so this is an accepted trade-off. **PASS**

### 4. Compile-time size assertions
`crates/agent-core/src/lib.rs` lines 84 and 159:
```rust
const _: () = assert!(size_of::<HouseholdAgent>() <= 256);
const _: () = assert!(size_of::<CompanyAgent>() <= 512);
```
Both structs are `#[repr(C)]` with hand-annotated layouts. `HouseholdAgent` is laid out as 80 bytes of fields + `[u8; 176]` = 256 bytes exactly. `CompanyAgent` is laid out as 88 bytes of fields + `[u8; 424]` = 512 bytes exactly. Both assertions are satisfied at compile time. **PASS**

### 5. Accounting invariant tests
Three tests in `crates/accounting/src/lib.rs`:
- `invariant_holds_after_purchase`: posts `INVENTORY`/`CASH` double-entry → `check_invariant()` returns `Ok`. **PASS**
- `invariant_holds_after_payroll`: posts `EXPENSES_WAGES`/`CASH` double-entry → `check_invariant()` returns `Ok`. **PASS**
- `invariant_fails_on_unilateral_credit`: calls `raw_credit_only(CASH, 9999)` which increments `total_credits` without touching `total_debits` → `check_invariant()` returns `Err`. **PASS**

### 6. Market tests
Three tests in `crates/markets/src/lib.rs`:
- `full_clear`: 10-unit offer at ask=100, 10-unit bid at max=120 → 1 trade, qty=10, cleared_price=110, no remainders. Midpoint formula `(100+120)/2 = 110`. **PASS**
- `partial_clear`: 10-unit offer at ask=100, 4-unit bid at max=150 → 1 trade qty=4, remaining offer qty=6. **PASS**
- `no_match`: offer ask=200 > bid max=100 → break immediately, no trades, both sides remain intact. **PASS**

### 7. Git initial commit message
`git log --oneline -5` output: `dc6aacb chore: initialise ERS workspace — Phase 1 foundation`
Matches the required message exactly. **PASS**

---

## Required crate inventory

| Crate | Required items | Present |
|---|---|---|
| `crates/kernel` | `SimClock`, `EventScheduler`, `WorldState`, `BranchManager`, `SimRng` | ✓ all five |
| `crates/agent-core` | `AgentId`, `AgentType`, `HouseholdAgent` (≤256B), `CompanyAgent` (≤512B), `AgentPool` | ✓ all five |
| `crates/agent-behaviour` | `BehaviourParams`, `decide_purchase`, `decide_production` | ✓ all three |
| `crates/accounting` | `Ledger`, `Account`, `check_invariant`, constants, 3 unit tests | ✓ |
| `crates/transactions` | `Transaction` enum, `settle()`, `TxError`, 3 unit tests | ✓ |
| `crates/markets` | `GoodsMarket`, `Offer`, `Bid`, `MatchedTrade`, `clear()`, 3 unit tests | ✓ |
| `crates/companies` | `CompanyState`, `step_month`, `is_insolvent`, `cash_runway_months`, 2 unit tests | ✓ |
| `crates/households` | `HouseholdState`, `step_month`, `is_in_distress`, 2 unit tests | ✓ |
| `apps/cli` | `ers world create`, `ers simulate`, `ers benchmark` | ✓ all three subcommands |

---

## Blockers

None.

---

## Verdict

**APPROVED**
