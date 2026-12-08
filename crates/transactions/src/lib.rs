use accounting::{
    Ledger, LedgerEntry, ACCOUNTS_PAYABLE, ACCOUNTS_RECEIVABLE, CASH, EXPENSES_MATERIALS,
    EXPENSES_WAGES, INVENTORY, REVENUE,
};
use kernel::SimClock;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum TxError {
    #[error("Insufficient funds: needed {needed}, had {had}")]
    InsufficientFunds { needed: i64, had: i64 },
    #[error("Insufficient accounts payable: requested {requested}, owed {owed}")]
    InsufficientPayable { requested: i64, owed: i64 },
    #[error("Insufficient accounts receivable: requested {requested}, receivable {receivable}")]
    InsufficientReceivable { requested: i64, receivable: i64 },
    #[error("Credit limit exceeded: limit {limit}, used {used}, requested {requested}")]
    CreditLimitExceeded {
        limit: i64,
        used: i64,
        requested: i64,
    },
    #[error("Delayed supplier payment is not supported by immediate settlement: {ticks} ticks")]
    UnsupportedDelay { ticks: u64 },
    #[error("Invalid transaction amount: {reason}")]
    InvalidAmount { reason: String },
    #[error("Invalid party: {reason}")]
    InvalidParty { reason: String },
    #[error("Ledger posting failed: {reason}")]
    LedgerFailure { reason: String },
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct TransactionReceipt {
    pub tick: u64,
    pub amount: i64,
    pub description: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum Transaction {
    Purchase {
        buyer: u64,
        seller: u64,
        good_id: u64,
        quantity: u32,
        unit_price: i64,
    },
    Payroll {
        employer: u64,
        employee: u64,
        amount: i64,
    },
    SupplierPayment {
        buyer: u64,
        supplier: u64,
        amount: i64,
        delay_ticks: u64,
    },
}

/// Settle a transaction against the participating payer's ledger.
///
/// Purchases and payroll record the payer's side only; counterparties need
/// their own ledger postings to represent their side of the exchange.
pub fn settle(
    tx: &Transaction,
    ledger: &mut Ledger,
    clock: &SimClock,
) -> Result<TransactionReceipt, TxError> {
    ledger
        .check_invariant()
        .map_err(|error| TxError::LedgerFailure {
            reason: error.to_string(),
        })?;
    let tick = clock.current_tick();
    match tx {
        Transaction::Purchase {
            buyer,
            seller,
            good_id,
            quantity,
            unit_price,
        } => {
            validate_distinct_parties(*buyer, *seller)?;
            if *quantity == 0 || *unit_price <= 0 {
                return Err(TxError::InvalidAmount {
                    reason: "purchase quantity and unit price must be positive".to_string(),
                });
            }
            let total =
                (*quantity as i64)
                    .checked_mul(*unit_price)
                    .ok_or(TxError::InvalidAmount {
                        reason: "amount overflow".to_string(),
                    })?;
            let buyer_cash = ledger.balance(CASH).unwrap_or(0);
            if buyer_cash < total {
                return Err(TxError::InsufficientFunds {
                    needed: total,
                    had: buyer_cash,
                });
            }
            post_and_validate(ledger, tick, INVENTORY, CASH, total, "purchase goods")?;
            Ok(TransactionReceipt {
                tick,
                amount: total,
                description: format!("Purchase {}x good_{}", quantity, good_id),
            })
        }
        Transaction::Payroll {
            employer,
            employee,
            amount,
        } => {
            validate_distinct_parties(*employer, *employee)?;
            validate_positive_amount(*amount)?;
            let employer_cash = ledger.balance(CASH).unwrap_or(0);
            if employer_cash < *amount {
                return Err(TxError::InsufficientFunds {
                    needed: *amount,
                    had: employer_cash,
                });
            }
            post_and_validate(ledger, tick, EXPENSES_WAGES, CASH, *amount, "payroll")?;
            Ok(TransactionReceipt {
                tick,
                amount: *amount,
                description: "Payroll".to_string(),
            })
        }
        Transaction::SupplierPayment {
            buyer,
            supplier,
            amount,
            delay_ticks,
        } => {
            validate_distinct_parties(*buyer, *supplier)?;
            validate_positive_amount(*amount)?;
            if *delay_ticks != 0 {
                return Err(TxError::UnsupportedDelay {
                    ticks: *delay_ticks,
                });
            }
            let buyer_cash = ledger.balance(CASH).unwrap_or(0);
            if buyer_cash < *amount {
                return Err(TxError::InsufficientFunds {
                    needed: *amount,
                    had: buyer_cash,
                });
            }
            let payable_balance = ledger.balance(ACCOUNTS_PAYABLE).unwrap_or(0);
            let payable_owed =
                payable_balance
                    .checked_neg()
                    .ok_or_else(|| TxError::LedgerFailure {
                        reason: "accounts payable balance overflow".to_string(),
                    })?;
            if payable_owed < *amount {
                return Err(TxError::InsufficientPayable {
                    requested: *amount,
                    owed: payable_owed,
                });
            }
            post_and_validate(
                ledger,
                tick,
                ACCOUNTS_PAYABLE,
                CASH,
                *amount,
                "supplier payment",
            )?;
            Ok(TransactionReceipt {
                tick,
                amount: *amount,
                description: format!("Supplier payment (delay {} ticks)", delay_ticks),
            })
        }
    }
}

fn validate_distinct_parties(first: u64, second: u64) -> Result<(), TxError> {
    if first == second {
        return Err(TxError::InvalidParty {
            reason: "transaction parties must be different".to_string(),
        });
    }
    Ok(())
}

fn validate_positive_amount(amount: i64) -> Result<(), TxError> {
    if amount <= 0 {
        return Err(TxError::InvalidAmount {
            reason: format!("amount must be positive, got {amount}"),
        });
    }
    Ok(())
}

fn post_and_validate(
    ledger: &mut Ledger,
    tick: u64,
    debit_account: &str,
    credit_account: &str,
    amount: i64,
    description: &str,
) -> Result<(), TxError> {
    ledger
        .post(tick, debit_account, credit_account, amount, description)
        .map_err(|error| TxError::LedgerFailure {
            reason: error.to_string(),
        })?;
    ledger
        .check_invariant()
        .map_err(|error| TxError::LedgerFailure {
            reason: error.to_string(),
        })
}

/// Settle a purchase across the buyer's and seller's ledgers, including seller
/// inventory cost recognition.
pub fn settle_purchase_between(
    tx: &Transaction,
    buyer_ledger: &mut Ledger,
    seller_ledger: &mut Ledger,
    clock: &SimClock,
    unit_cost: i64,
) -> Result<TransactionReceipt, TxError> {
    let Transaction::Purchase {
        buyer,
        seller,
        good_id,
        quantity,
        unit_price,
    } = tx
    else {
        return Err(TxError::InvalidParty {
            reason: "settle_purchase_between requires Transaction::Purchase".to_string(),
        });
    };

    validate_distinct_parties(*buyer, *seller)?;
    if *quantity == 0 || *unit_price <= 0 || unit_cost <= 0 {
        return Err(TxError::InvalidAmount {
            reason: "purchase quantity, price, and unit cost must be positive".to_string(),
        });
    }

    let amount =
        (*quantity as i64)
            .checked_mul(*unit_price)
            .ok_or_else(|| TxError::InvalidAmount {
                reason: "purchase amount overflow".to_string(),
            })?;
    let cost = (*quantity as i64)
        .checked_mul(unit_cost)
        .ok_or_else(|| TxError::InvalidAmount {
            reason: "purchase cost overflow".to_string(),
        })?;
    let buyer_cash = buyer_ledger.balance(CASH).unwrap_or(0);
    if buyer_cash < amount {
        return Err(TxError::InsufficientFunds {
            needed: amount,
            had: buyer_cash,
        });
    }
    let seller_inventory = seller_ledger.balance(INVENTORY).unwrap_or(0);
    if seller_inventory < cost {
        return Err(TxError::InvalidParty {
            reason: format!(
                "seller inventory value {seller_inventory} is below required cost {cost}"
            ),
        });
    }

    let tick = clock.current_tick();
    let buyer_postings = [LedgerEntry {
        tick,
        debit_account: INVENTORY.to_string(),
        credit_account: CASH.to_string(),
        amount,
        description: format!("purchase {}x good_{}", quantity, good_id),
    }];
    let seller_postings = [
        LedgerEntry {
            tick,
            debit_account: CASH.to_string(),
            credit_account: REVENUE.to_string(),
            amount,
            description: format!("sale {}x good_{}", quantity, good_id),
        },
        LedgerEntry {
            tick,
            debit_account: EXPENSES_MATERIALS.to_string(),
            credit_account: INVENTORY.to_string(),
            amount: cost,
            description: format!("cost of goods sold {}x good_{}", quantity, good_id),
        },
    ];
    post_between(
        buyer_ledger,
        &buyer_postings,
        seller_ledger,
        &seller_postings,
    )?;

    Ok(TransactionReceipt {
        tick,
        amount,
        description: format!("Purchase {}x good_{}", quantity, good_id),
    })
}

/// Settle payroll across employer and employee ledgers.
pub fn settle_payroll_between(
    tx: &Transaction,
    employer_ledger: &mut Ledger,
    employee_ledger: &mut Ledger,
    clock: &SimClock,
) -> Result<TransactionReceipt, TxError> {
    let Transaction::Payroll {
        employer,
        employee,
        amount,
    } = tx
    else {
        return Err(TxError::InvalidParty {
            reason: "settle_payroll_between requires Transaction::Payroll".to_string(),
        });
    };

    validate_distinct_parties(*employer, *employee)?;
    validate_positive_amount(*amount)?;
    let employer_cash = employer_ledger.balance(CASH).unwrap_or(0);
    if employer_cash < *amount {
        return Err(TxError::InsufficientFunds {
            needed: *amount,
            had: employer_cash,
        });
    }

    let tick = clock.current_tick();
    let employer_postings = [LedgerEntry {
        tick,
        debit_account: EXPENSES_WAGES.to_string(),
        credit_account: CASH.to_string(),
        amount: *amount,
        description: "payroll expense".to_string(),
    }];
    let employee_postings = [LedgerEntry {
        tick,
        debit_account: CASH.to_string(),
        credit_account: REVENUE.to_string(),
        amount: *amount,
        description: "wages received".to_string(),
    }];
    post_between(
        employer_ledger,
        &employer_postings,
        employee_ledger,
        &employee_postings,
    )?;

    Ok(TransactionReceipt {
        tick,
        amount: *amount,
        description: "Payroll".to_string(),
    })
}

/// Settle an outstanding supplier invoice across buyer and supplier ledgers.
pub fn settle_supplier_payment_between(
    tx: &Transaction,
    buyer_ledger: &mut Ledger,
    supplier_ledger: &mut Ledger,
    clock: &SimClock,
) -> Result<TransactionReceipt, TxError> {
    let Transaction::SupplierPayment {
        buyer,
        supplier,
        amount,
        delay_ticks,
    } = tx
    else {
        return Err(TxError::InvalidParty {
            reason: "settle_supplier_payment_between requires Transaction::SupplierPayment"
                .to_string(),
        });
    };

    validate_distinct_parties(*buyer, *supplier)?;
    validate_positive_amount(*amount)?;
    if *delay_ticks != 0 {
        return Err(TxError::UnsupportedDelay {
            ticks: *delay_ticks,
        });
    }

    let buyer_cash = buyer_ledger.balance(CASH).unwrap_or(0);
    if buyer_cash < *amount {
        return Err(TxError::InsufficientFunds {
            needed: *amount,
            had: buyer_cash,
        });
    }
    let payable = buyer_ledger.balance(ACCOUNTS_PAYABLE).unwrap_or(0);
    let owed = payable
        .checked_neg()
        .ok_or_else(|| TxError::LedgerFailure {
            reason: "accounts payable balance overflow".to_string(),
        })?;
    if owed < *amount {
        return Err(TxError::InsufficientPayable {
            requested: *amount,
            owed,
        });
    }
    let receivable = supplier_ledger.balance(ACCOUNTS_RECEIVABLE).unwrap_or(0);
    if receivable < *amount {
        return Err(TxError::InsufficientReceivable {
            requested: *amount,
            receivable,
        });
    }

    let tick = clock.current_tick();
    let buyer_postings = [LedgerEntry {
        tick,
        debit_account: ACCOUNTS_PAYABLE.to_string(),
        credit_account: CASH.to_string(),
        amount: *amount,
        description: "supplier invoice payment".to_string(),
    }];
    let supplier_postings = [LedgerEntry {
        tick,
        debit_account: CASH.to_string(),
        credit_account: ACCOUNTS_RECEIVABLE.to_string(),
        amount: *amount,
        description: "supplier invoice received".to_string(),
    }];
    post_between(
        buyer_ledger,
        &buyer_postings,
        supplier_ledger,
        &supplier_postings,
    )?;

    Ok(TransactionReceipt {
        tick,
        amount: *amount,
        description: "Supplier payment".to_string(),
    })
}

fn post_between(
    first_ledger: &mut Ledger,
    first_postings: &[LedgerEntry],
    second_ledger: &mut Ledger,
    second_postings: &[LedgerEntry],
) -> Result<(), TxError> {
    for ledger in [first_ledger as &Ledger, second_ledger as &Ledger] {
        ledger
            .check_invariant()
            .map_err(|error| TxError::LedgerFailure {
                reason: error.to_string(),
            })?;
    }
    first_ledger
        .validate_batch(first_postings)
        .map_err(|error| TxError::LedgerFailure {
            reason: error.to_string(),
        })?;
    second_ledger
        .validate_batch(second_postings)
        .map_err(|error| TxError::LedgerFailure {
            reason: error.to_string(),
        })?;

    first_ledger
        .post_batch(first_postings)
        .map_err(|error| TxError::LedgerFailure {
            reason: error.to_string(),
        })?;
    second_ledger
        .post_batch(second_postings)
        .map_err(|error| TxError::LedgerFailure {
            reason: error.to_string(),
        })?;

    for ledger in [first_ledger as &Ledger, second_ledger as &Ledger] {
        ledger
            .check_invariant()
            .map_err(|error| TxError::LedgerFailure {
                reason: error.to_string(),
            })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernel::{SimClock, TimeResolution};

    fn setup_ledger_with_cash(cash: i64) -> Ledger {
        let mut ledger = Ledger::new();
        // Seed the ledger with cash: debit CASH (asset increases), credit EQUITY
        ledger
            .post(0, CASH, "EQUITY", cash, "initial equity")
            .unwrap();
        // Ensure other accounts exist
        ledger.ensure_account(ACCOUNTS_PAYABLE);
        ledger.ensure_account(INVENTORY);
        ledger.ensure_account(EXPENSES_WAGES);
        ledger
    }

    fn setup_ledger_with_inventory(value: i64) -> Ledger {
        let mut ledger = Ledger::new();
        ledger
            .post(0, INVENTORY, "EQUITY", value, "initial inventory")
            .unwrap();
        ledger
    }

    #[test]
    fn purchase_succeeds() {
        let mut ledger = setup_ledger_with_cash(10_000);
        let clock = SimClock::new(TimeResolution::Monthly);
        let tx = Transaction::Purchase {
            buyer: 1,
            seller: 2,
            good_id: 1,
            quantity: 2,
            unit_price: 1000,
        };
        let receipt = settle(&tx, &mut ledger, &clock).unwrap();
        assert_eq!(receipt.amount, 2000);
        assert_eq!(ledger.balance(CASH), Some(8000));
        assert_eq!(ledger.balance(INVENTORY), Some(2000));
        assert!(ledger.check_invariant().is_ok());
    }

    #[test]
    fn purchase_fails_insufficient_funds() {
        let mut ledger = setup_ledger_with_cash(500);
        let clock = SimClock::new(TimeResolution::Monthly);
        let tx = Transaction::Purchase {
            buyer: 1,
            seller: 2,
            good_id: 1,
            quantity: 2,
            unit_price: 1000,
        };
        let result = settle(&tx, &mut ledger, &clock);
        assert!(matches!(result, Err(TxError::InsufficientFunds { .. })));
    }

    #[test]
    fn payroll_posts_correctly() {
        let mut ledger = setup_ledger_with_cash(50_000);
        let clock = SimClock::new(TimeResolution::Monthly);
        let tx = Transaction::Payroll {
            employer: 10,
            employee: 20,
            amount: 5000,
        };
        let receipt = settle(&tx, &mut ledger, &clock).unwrap();
        assert_eq!(receipt.amount, 5000);
        assert_eq!(ledger.balance(CASH), Some(45_000));
        assert_eq!(ledger.balance(EXPENSES_WAGES), Some(5000));
        assert!(ledger.check_invariant().is_ok());
    }

    #[test]
    fn invalid_payroll_does_not_change_ledger() {
        let mut ledger = setup_ledger_with_cash(50_000);
        let clock = SimClock::new(TimeResolution::Monthly);
        let tx = Transaction::Payroll {
            employer: 10,
            employee: 20,
            amount: -1,
        };
        let entries_before = ledger.entries().len();

        assert!(matches!(
            settle(&tx, &mut ledger, &clock),
            Err(TxError::InvalidAmount { .. })
        ));
        assert_eq!(ledger.balance(CASH), Some(50_000));
        assert_eq!(ledger.entries().len(), entries_before);
        assert!(ledger.check_invariant().is_ok());
    }

    #[test]
    fn supplier_payment_cannot_exceed_outstanding_payables() {
        let mut ledger = setup_ledger_with_cash(50_000);
        ledger
            .post(0, INVENTORY, ACCOUNTS_PAYABLE, 3_000, "goods on credit")
            .unwrap();
        let clock = SimClock::new(TimeResolution::Monthly);
        let tx = Transaction::SupplierPayment {
            buyer: 10,
            supplier: 20,
            amount: 4_000,
            delay_ticks: 0,
        };
        let entries_before = ledger.entries().len();

        assert!(matches!(
            settle(&tx, &mut ledger, &clock),
            Err(TxError::InsufficientPayable {
                requested: 4_000,
                owed: 3_000
            })
        ));
        assert_eq!(ledger.balance(CASH), Some(50_000));
        assert_eq!(ledger.balance(ACCOUNTS_PAYABLE), Some(-3_000));
        assert_eq!(ledger.entries().len(), entries_before);
        assert!(ledger.check_invariant().is_ok());
    }

    #[test]
    fn bilateral_purchase_posts_both_ledgers_and_inventory_cost() {
        let mut buyer = setup_ledger_with_cash(1_000);
        let mut seller = setup_ledger_with_inventory(80);
        let clock = SimClock::new(TimeResolution::Monthly);
        let tx = Transaction::Purchase {
            buyer: 1,
            seller: 2,
            good_id: 7,
            quantity: 2,
            unit_price: 100,
        };

        settle_purchase_between(&tx, &mut buyer, &mut seller, &clock, 40).unwrap();

        assert_eq!(buyer.balance(CASH), Some(800));
        assert_eq!(buyer.balance(INVENTORY), Some(200));
        assert_eq!(seller.balance(CASH), Some(200));
        assert_eq!(seller.balance(REVENUE), Some(-200));
        assert_eq!(seller.balance(INVENTORY), Some(0));
        assert_eq!(seller.balance(EXPENSES_MATERIALS), Some(80));
        assert!(buyer.check_invariant().is_ok());
        assert!(seller.check_invariant().is_ok());
    }

    #[test]
    fn failed_bilateral_purchase_leaves_buyer_unchanged() {
        let mut buyer = setup_ledger_with_cash(1_000);
        let mut seller = setup_ledger_with_inventory(20);
        let clock = SimClock::new(TimeResolution::Monthly);
        let tx = Transaction::Purchase {
            buyer: 1,
            seller: 2,
            good_id: 7,
            quantity: 2,
            unit_price: 100,
        };
        let buyer_entries = buyer.entries().len();

        assert!(settle_purchase_between(&tx, &mut buyer, &mut seller, &clock, 40).is_err());
        assert_eq!(buyer.balance(CASH), Some(1_000));
        assert_eq!(buyer.entries().len(), buyer_entries);
        assert_eq!(seller.balance(INVENTORY), Some(20));
        assert!(buyer.check_invariant().is_ok());
        assert!(seller.check_invariant().is_ok());
    }

    #[test]
    fn bilateral_payroll_transfers_cash_and_balances_ledgers() {
        let mut employer = setup_ledger_with_cash(5_000);
        let mut employee = Ledger::new();
        let clock = SimClock::new(TimeResolution::Monthly);
        let tx = Transaction::Payroll {
            employer: 1,
            employee: 2,
            amount: 1_000,
        };

        settle_payroll_between(&tx, &mut employer, &mut employee, &clock).unwrap();

        assert_eq!(employer.balance(CASH), Some(4_000));
        assert_eq!(employee.balance(CASH), Some(1_000));
        assert!(employer.check_invariant().is_ok());
        assert!(employee.check_invariant().is_ok());
    }

    #[test]
    fn bilateral_supplier_payment_clears_payable_and_receivable() {
        let mut buyer = setup_ledger_with_cash(5_000);
        buyer
            .post(0, INVENTORY, ACCOUNTS_PAYABLE, 1_000, "supplier invoice")
            .unwrap();
        let mut supplier = setup_ledger_with_inventory(1_000);
        supplier
            .post(
                0,
                ACCOUNTS_RECEIVABLE,
                REVENUE,
                1_000,
                "supplier sale on credit",
            )
            .unwrap();
        supplier
            .post(
                0,
                EXPENSES_MATERIALS,
                INVENTORY,
                1_000,
                "supplier cost of goods sold",
            )
            .unwrap();
        let clock = SimClock::new(TimeResolution::Monthly);
        let tx = Transaction::SupplierPayment {
            buyer: 1,
            supplier: 2,
            amount: 1_000,
            delay_ticks: 0,
        };

        settle_supplier_payment_between(&tx, &mut buyer, &mut supplier, &clock).unwrap();

        assert_eq!(buyer.balance(CASH), Some(4_000));
        assert_eq!(buyer.balance(ACCOUNTS_PAYABLE), Some(0));
        assert_eq!(supplier.balance(CASH), Some(1_000));
        assert_eq!(supplier.balance(ACCOUNTS_RECEIVABLE), Some(0));
        assert!(buyer.check_invariant().is_ok());
        assert!(supplier.check_invariant().is_ok());
    }
}
