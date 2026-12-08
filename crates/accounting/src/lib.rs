use std::collections::HashMap;
use thiserror::Error;

// Standard account name constants
pub const CASH: &str = "CASH";
pub const INVENTORY: &str = "INVENTORY";
pub const ACCOUNTS_PAYABLE: &str = "ACCOUNTS_PAYABLE";
pub const ACCOUNTS_RECEIVABLE: &str = "ACCOUNTS_RECEIVABLE";
pub const EQUITY: &str = "EQUITY";
pub const REVENUE: &str = "REVENUE";
pub const EXPENSES_WAGES: &str = "EXPENSES_WAGES";
pub const EXPENSES_MATERIALS: &str = "EXPENSES_MATERIALS";
pub const EXPENSES_CONSUMPTION: &str = "EXPENSES_CONSUMPTION";
pub const BANK_DEBT: &str = "BANK_DEBT";
pub const BANK_LOANS_RECEIVABLE: &str = "BANK_LOANS_RECEIVABLE";
pub const EXPENSES_INTEREST: &str = "EXPENSES_INTEREST";
pub const INTEREST_INCOME: &str = "INTEREST_INCOME";
pub const WAGES_PAYABLE: &str = "WAGES_PAYABLE";

#[derive(Debug, Error)]
pub enum AccountingError {
    #[error("Ledger invariant violated: total debits ({debits}) != total credits ({credits})")]
    InvariantViolated { debits: i64, credits: i64 },
    #[error("Posting amount must be positive, got {amount}")]
    InvalidAmount { amount: i64 },
    #[error("Debit and credit accounts must differ: {name}")]
    SameAccount { name: String },
    #[error("Balance overflow in account {name}")]
    BalanceOverflow { name: String },
    #[error("Ledger total overflow")]
    TotalOverflow,
    #[error("Account not found: {name}")]
    AccountNotFound { name: String },
    #[error("Insufficient funds in account {name}: balance {balance}, required {required}")]
    InsufficientFunds {
        name: String,
        balance: i64,
        required: i64,
    },
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Account {
    pub name: String,
    pub balance: i64,
}

impl Account {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            balance: 0,
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct LedgerEntry {
    pub tick: u64,
    pub debit_account: String,
    pub credit_account: String,
    pub amount: i64,
    pub description: String,
}

#[derive(Debug, Default)]
pub struct Ledger {
    accounts: HashMap<String, Account>,
    entries: Vec<LedgerEntry>,
    total_debits: i64,
    total_credits: i64,
}

impl Ledger {
    pub fn new() -> Self {
        Self::default()
    }

    /// Ensure an account exists, creating it with zero balance if absent.
    pub fn ensure_account(&mut self, name: &str) {
        self.accounts
            .entry(name.to_string())
            .or_insert_with(|| Account::new(name));
    }

    /// Post a double-entry using signed debit balances: debits increase balances
    /// and credits decrease them.
    pub fn post(
        &mut self,
        tick: u64,
        debit_account: &str,
        credit_account: &str,
        amount: i64,
        description: &str,
    ) -> Result<(), AccountingError> {
        self.post_batch(&[LedgerEntry {
            tick,
            debit_account: debit_account.to_string(),
            credit_account: credit_account.to_string(),
            amount,
            description: description.to_string(),
        }])
    }

    /// Validate postings as a group without changing the ledger.
    pub fn validate_batch(&self, postings: &[LedgerEntry]) -> Result<(), AccountingError> {
        self.calculate_batch(postings).map(|_| ())
    }

    /// Apply a group of double-entry postings atomically.
    pub fn post_batch(&mut self, postings: &[LedgerEntry]) -> Result<(), AccountingError> {
        let (balances, total_debits, total_credits) = self.calculate_batch(postings)?;
        for (name, balance) in balances {
            self.ensure_account(&name);
            self.accounts
                .get_mut(&name)
                .expect("account was ensured")
                .balance = balance;
        }
        self.total_debits = total_debits;
        self.total_credits = total_credits;
        self.entries.extend(postings.iter().cloned());
        Ok(())
    }

    fn calculate_batch(
        &self,
        postings: &[LedgerEntry],
    ) -> Result<(HashMap<String, i64>, i64, i64), AccountingError> {
        let mut balances = HashMap::with_capacity(postings.len() * 2);
        let mut total_debits = self.total_debits;
        let mut total_credits = self.total_credits;

        for posting in postings {
            if posting.amount <= 0 {
                return Err(AccountingError::InvalidAmount {
                    amount: posting.amount,
                });
            }
            if posting.debit_account == posting.credit_account {
                return Err(AccountingError::SameAccount {
                    name: posting.debit_account.clone(),
                });
            }

            let debit_balance = balances
                .get(&posting.debit_account)
                .copied()
                .or_else(|| self.balance(&posting.debit_account))
                .unwrap_or(0)
                .checked_add(posting.amount)
                .ok_or_else(|| AccountingError::BalanceOverflow {
                    name: posting.debit_account.clone(),
                })?;
            let credit_balance = balances
                .get(&posting.credit_account)
                .copied()
                .or_else(|| self.balance(&posting.credit_account))
                .unwrap_or(0)
                .checked_sub(posting.amount)
                .ok_or_else(|| AccountingError::BalanceOverflow {
                    name: posting.credit_account.clone(),
                })?;
            total_debits = total_debits
                .checked_add(posting.amount)
                .ok_or(AccountingError::TotalOverflow)?;
            total_credits = total_credits
                .checked_add(posting.amount)
                .ok_or(AccountingError::TotalOverflow)?;
            balances.insert(posting.debit_account.clone(), debit_balance);
            balances.insert(posting.credit_account.clone(), credit_balance);
        }

        Ok((balances, total_debits, total_credits))
    }

    /// Credit only one side — deliberately unbalanced. Callers must balance separately.
    pub fn raw_credit_only(&mut self, account: &str, amount: i64) -> Result<(), AccountingError> {
        if amount <= 0 {
            return Err(AccountingError::InvalidAmount { amount });
        }
        let balance = self
            .balance(account)
            .unwrap_or(0)
            .checked_sub(amount)
            .ok_or_else(|| AccountingError::BalanceOverflow {
                name: account.to_string(),
            })?;
        let total_credits = self
            .total_credits
            .checked_add(amount)
            .ok_or(AccountingError::TotalOverflow)?;
        self.ensure_account(account);
        self.accounts
            .get_mut(account)
            .expect("account was ensured")
            .balance = balance;
        self.total_credits = total_credits;
        Ok(())
    }

    /// Return the signed balance (debits positive, credits negative).
    pub fn balance(&self, account: &str) -> Option<i64> {
        self.accounts.get(account).map(|a| a.balance)
    }

    pub fn entries(&self) -> &[LedgerEntry] {
        &self.entries
    }

    /// Checks that sum of all debits == sum of all credits.
    pub fn check_invariant(&self) -> Result<(), AccountingError> {
        if self.total_debits == self.total_credits {
            Ok(())
        } else {
            Err(AccountingError::InvariantViolated {
                debits: self.total_debits,
                credits: self.total_credits,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invariant_holds_after_purchase() {
        let mut ledger = Ledger::new();
        // Purchase: debit INVENTORY, credit CASH
        ledger
            .post(1, INVENTORY, CASH, 5000, "purchase goods")
            .unwrap();
        assert!(ledger.check_invariant().is_ok());
        assert_eq!(ledger.balance(INVENTORY), Some(5000));
        assert_eq!(ledger.balance(CASH), Some(-5000));
    }

    #[test]
    fn invariant_holds_after_payroll() {
        let mut ledger = Ledger::new();
        // Payroll: debit EXPENSES_WAGES, credit CASH
        ledger
            .post(1, EXPENSES_WAGES, CASH, 10000, "payroll run")
            .unwrap();
        assert!(ledger.check_invariant().is_ok());
    }

    #[test]
    fn invariant_fails_on_unilateral_credit() {
        let mut ledger = Ledger::new();
        // Apply a credit without a matching debit
        ledger.raw_credit_only(CASH, 9999).unwrap();
        // total_credits = 9999, total_debits = 0 → invariant must fail
        assert!(ledger.check_invariant().is_err());
    }

    #[test]
    fn invalid_posting_does_not_change_ledger() {
        let mut ledger = Ledger::new();
        ledger
            .post(0, CASH, EQUITY, 100, "opening balance")
            .unwrap();
        let entries_before = ledger.entries().len();

        assert!(matches!(
            ledger.post(1, CASH, INVENTORY, 0, "zero amount"),
            Err(AccountingError::InvalidAmount { amount: 0 })
        ));
        assert_eq!(ledger.balance(CASH), Some(100));
        assert_eq!(ledger.balance(EQUITY), Some(-100));
        assert_eq!(ledger.entries().len(), entries_before);
        assert!(ledger.check_invariant().is_ok());
    }

    #[test]
    fn posting_overflow_does_not_partially_update_ledger() {
        let mut ledger = Ledger::new();
        ledger
            .post(0, CASH, EQUITY, i64::MAX, "opening balance")
            .unwrap();
        let entries_before = ledger.entries().len();

        assert!(matches!(
            ledger.post(1, CASH, INVENTORY, 1, "overflow"),
            Err(AccountingError::BalanceOverflow { .. })
        ));
        assert_eq!(ledger.balance(CASH), Some(i64::MAX));
        assert_eq!(ledger.balance(INVENTORY), None);
        assert_eq!(ledger.entries().len(), entries_before);
        assert!(ledger.check_invariant().is_ok());
    }

    #[test]
    fn invalid_batch_does_not_partially_update_ledger() {
        let mut ledger = Ledger::new();
        let postings = [
            LedgerEntry {
                tick: 1,
                debit_account: CASH.to_string(),
                credit_account: EQUITY.to_string(),
                amount: 100,
                description: "valid first posting".to_string(),
            },
            LedgerEntry {
                tick: 1,
                debit_account: INVENTORY.to_string(),
                credit_account: CASH.to_string(),
                amount: 0,
                description: "invalid second posting".to_string(),
            },
        ];

        assert!(matches!(
            ledger.post_batch(&postings),
            Err(AccountingError::InvalidAmount { amount: 0 })
        ));
        assert_eq!(ledger.balance(CASH), None);
        assert_eq!(ledger.entries().len(), 0);
        assert!(ledger.check_invariant().is_ok());
    }
}
