use accounting::{Ledger, CASH, INVENTORY, ACCOUNTS_PAYABLE, REVENUE, EXPENSES_WAGES};
use kernel::SimClock;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum TxError {
    #[error("Insufficient funds: needed {needed}, had {had}")]
    InsufficientFunds { needed: i64, had: i64 },
    #[error("Credit limit exceeded: limit {limit}, used {used}, requested {requested}")]
    CreditLimitExceeded { limit: i64, used: i64, requested: i64 },
    #[error("Invalid party: {reason}")]
    InvalidParty { reason: String },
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

pub fn settle(
    tx: &Transaction,
    ledger: &mut Ledger,
    clock: &SimClock,
) -> Result<TransactionReceipt, TxError> {
    let tick = clock.current_tick();
    match tx {
        Transaction::Purchase { buyer: _, seller: _, good_id, quantity, unit_price } => {
            let total = (*quantity as i64).checked_mul(*unit_price)
                .ok_or(TxError::InvalidParty { reason: "amount overflow".to_string() })?;
            // Check buyer has enough cash
            let buyer_cash = ledger.balance(CASH).unwrap_or(0);
            if buyer_cash < total {
                return Err(TxError::InsufficientFunds { needed: total, had: buyer_cash });
            }
            // Debit INVENTORY (buyer gets goods), credit REVENUE (seller records sale)
            ledger.post(tick, INVENTORY, REVENUE, total, "purchase").ok();
            // Buyer pays cash: debit ACCOUNTS_PAYABLE (reduce liability), credit CASH
            ledger.post(tick, ACCOUNTS_PAYABLE, CASH, total, "payment for purchase").ok();
            Ok(TransactionReceipt {
                tick,
                amount: total,
                description: format!("Purchase {}x good_{}", quantity, good_id),
            })
        }
        Transaction::Payroll { employer: _, employee: _, amount } => {
            let employer_cash = ledger.balance(CASH).unwrap_or(0);
            if employer_cash < *amount {
                return Err(TxError::InsufficientFunds { needed: *amount, had: employer_cash });
            }
            // Debit EXPENSES_WAGES, credit CASH
            ledger.post(tick, EXPENSES_WAGES, CASH, *amount, "payroll").ok();
            Ok(TransactionReceipt {
                tick,
                amount: *amount,
                description: "Payroll".to_string(),
            })
        }
        Transaction::SupplierPayment { buyer: _, supplier: _, amount, delay_ticks } => {
            // Schedule with delay; for now record as accounts payable
            ledger.post(tick, ACCOUNTS_PAYABLE, CASH, *amount, "supplier payment").ok();
            Ok(TransactionReceipt {
                tick,
                amount: *amount,
                description: format!("Supplier payment (delay {} ticks)", delay_ticks),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernel::{SimClock, TimeResolution};

    fn setup_ledger_with_cash(cash: i64) -> Ledger {
        let mut ledger = Ledger::new();
        // Seed the ledger with cash: debit CASH (asset increases), credit EQUITY
        ledger.post(0, CASH, "EQUITY", cash, "initial equity").unwrap();
        // Ensure other accounts exist
        ledger.ensure_account(ACCOUNTS_PAYABLE);
        ledger.ensure_account(INVENTORY);
        ledger.ensure_account(REVENUE);
        ledger.ensure_account(EXPENSES_WAGES);
        ledger
    }

    #[test]
    fn purchase_succeeds() {
        let mut ledger = setup_ledger_with_cash(10_000);
        let clock = SimClock::new(TimeResolution::Monthly);
        let tx = Transaction::Purchase {
            buyer: 1, seller: 2, good_id: 1, quantity: 2, unit_price: 1000,
        };
        let receipt = settle(&tx, &mut ledger, &clock).unwrap();
        assert_eq!(receipt.amount, 2000);
    }

    #[test]
    fn purchase_fails_insufficient_funds() {
        let mut ledger = setup_ledger_with_cash(500);
        let clock = SimClock::new(TimeResolution::Monthly);
        let tx = Transaction::Purchase {
            buyer: 1, seller: 2, good_id: 1, quantity: 2, unit_price: 1000,
        };
        let result = settle(&tx, &mut ledger, &clock);
        assert!(matches!(result, Err(TxError::InsufficientFunds { .. })));
    }

    #[test]
    fn payroll_posts_correctly() {
        let mut ledger = setup_ledger_with_cash(50_000);
        let clock = SimClock::new(TimeResolution::Monthly);
        let tx = Transaction::Payroll { employer: 10, employee: 20, amount: 5000 };
        let receipt = settle(&tx, &mut ledger, &clock).unwrap();
        assert_eq!(receipt.amount, 5000);
        assert!(ledger.check_invariant().is_ok());
    }
}
