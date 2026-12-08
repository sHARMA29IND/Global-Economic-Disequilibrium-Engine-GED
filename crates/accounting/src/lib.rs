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

#[derive(Debug, Error)]
pub enum AccountingError {
    #[error("Ledger invariant violated: total debits ({debits}) != total credits ({credits})")]
    InvariantViolated { debits: i64, credits: i64 },
    #[error("Account not found: {name}")]
    AccountNotFound { name: String },
    #[error("Insufficient funds in account {name}: balance {balance}, required {required}")]
    InsufficientFunds { name: String, balance: i64, required: i64 },
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Account {
    pub name: String,
    pub balance: i64,
}

impl Account {
    pub fn new(name: &str) -> Self {
        Self { name: name.to_string(), balance: 0 }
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
    pub fn new() -> Self { Self::default() }

    /// Ensure an account exists, creating it with zero balance if absent.
    pub fn ensure_account(&mut self, name: &str) {
        self.accounts.entry(name.to_string()).or_insert_with(|| Account::new(name));
    }

    /// Post a double-entry: debit one account, credit another.
    pub fn post(
        &mut self,
        tick: u64,
        debit_account: &str,
        credit_account: &str,
        amount: i64,
        description: &str,
    ) -> Result<(), AccountingError> {
        self.ensure_account(debit_account);
        self.ensure_account(credit_account);
        // Debit increases debit-normal accounts (assets, expenses)
        self.accounts.get_mut(debit_account).unwrap().balance += amount;
        // Credit increases credit-normal accounts (liabilities, equity, revenue)
        self.accounts.get_mut(credit_account).unwrap().balance += amount;
        self.total_debits += amount;
        self.total_credits += amount;
        self.entries.push(LedgerEntry {
            tick,
            debit_account: debit_account.to_string(),
            credit_account: credit_account.to_string(),
            amount,
            description: description.to_string(),
        });
        Ok(())
    }

    /// Credit only one side — deliberately unbalanced. Callers must balance separately.
    /// NOTE: Calling this without matching the other side will cause the invariant to fail.
    pub fn raw_credit_only(&mut self, account: &str, amount: i64) {
        self.ensure_account(account);
        self.accounts.get_mut(account).unwrap().balance += amount;
        self.total_credits += amount;
    }

    pub fn balance(&self, account: &str) -> Option<i64> {
        self.accounts.get(account).map(|a| a.balance)
    }

    pub fn entries(&self) -> &[LedgerEntry] { &self.entries }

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
        ledger.post(1, INVENTORY, CASH, 5000, "purchase goods").unwrap();
        assert!(ledger.check_invariant().is_ok());
    }

    #[test]
    fn invariant_holds_after_payroll() {
        let mut ledger = Ledger::new();
        // Payroll: debit EXPENSES_WAGES, credit CASH
        ledger.post(1, EXPENSES_WAGES, CASH, 10000, "payroll run").unwrap();
        assert!(ledger.check_invariant().is_ok());
    }

    #[test]
    fn invariant_fails_on_unilateral_credit() {
        let mut ledger = Ledger::new();
        // Apply a credit without a matching debit
        ledger.raw_credit_only(CASH, 9999);
        // total_credits = 9999, total_debits = 0 → invariant must fail
        assert!(ledger.check_invariant().is_err());
    }
}
