//! Typed ingestion for point-in-time listed-equity masters and exchange quotes.

use std::{collections::BTreeSet, path::Path};

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListedSecurityRecord {
    pub isin: String,
    pub security_name: String,
    pub nse_symbol: String,
    pub nse_series: String,
    pub nse_listing_date: String,
    pub nse_face_value_rupees: String,
    pub bse_symbol: String,
    pub bse_series: String,
    pub bse_security_code: String,
    pub listed_on_nse: bool,
    pub listed_on_bse: bool,
    pub as_of_date: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListedMarketQuote {
    pub trade_date: String,
    pub isin: String,
    pub exchange: String,
    pub symbol: String,
    pub series: String,
    pub open_paise: u64,
    pub high_paise: u64,
    pub low_paise: u64,
    pub close_paise: u64,
    pub previous_close_paise: u64,
    pub volume: u64,
    pub turnover_paise: u64,
    pub trade_count: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ListedMarketData {
    pub securities: Vec<ListedSecurityRecord>,
    pub quotes: Vec<ListedMarketQuote>,
}

#[derive(Debug, Error)]
pub enum ListedDataError {
    #[error("listed market CSV error: {0}")]
    Csv(#[from] csv::Error),
    #[error("listed market data I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("listed market data is invalid: {0}")]
    Invalid(String),
}

pub fn load_listed_market_data(
    universe_path: impl AsRef<Path>,
    quotes_path: impl AsRef<Path>,
) -> Result<ListedMarketData, ListedDataError> {
    let mut universe_reader = csv::Reader::from_path(universe_path)?;
    let mut securities = Vec::new();
    let mut isin_set = BTreeSet::new();
    for row in universe_reader.deserialize() {
        let security: ListedSecurityRecord = row?;
        if security.isin.trim().is_empty()
            || (!security.listed_on_nse && !security.listed_on_bse)
            || security.as_of_date.trim().is_empty()
        {
            return Err(ListedDataError::Invalid(format!(
                "invalid listed security record {}",
                security.isin
            )));
        }
        if !isin_set.insert(security.isin.clone()) {
            return Err(ListedDataError::Invalid(format!(
                "duplicate security ISIN {}",
                security.isin
            )));
        }
        securities.push(security);
    }
    if securities.is_empty() {
        return Err(ListedDataError::Invalid(
            "security universe is empty".into(),
        ));
    }

    let mut quote_reader = csv::Reader::from_path(quotes_path)?;
    let mut quotes = Vec::new();
    let mut keys = BTreeSet::new();
    for row in quote_reader.deserialize() {
        let quote: ListedMarketQuote = row?;
        if !isin_set.contains(&quote.isin) {
            return Err(ListedDataError::Invalid(format!(
                "quote {} absent from listed universe",
                quote.isin
            )));
        }
        if quote.trade_date.trim().is_empty()
            || quote.symbol.trim().is_empty()
            || !matches!(quote.exchange.as_str(), "NSE" | "BSE")
            || quote.close_paise == 0
            || quote.low_paise == 0
            || quote.high_paise < quote.low_paise
            || quote.high_paise < quote.close_paise
            || quote.low_paise > quote.close_paise
        {
            return Err(ListedDataError::Invalid(format!(
                "invalid EOD quote for {} on {}",
                quote.isin, quote.trade_date
            )));
        }
        let key = (
            quote.exchange.clone(),
            quote.trade_date.clone(),
            quote.isin.clone(),
        );
        if !keys.insert(key) {
            return Err(ListedDataError::Invalid(format!(
                "duplicate EOD quote for {} on {}",
                quote.isin, quote.trade_date
            )));
        }
        quotes.push(quote);
    }
    if quotes.is_empty() {
        return Err(ListedDataError::Invalid(
            "there are no listed-security quotes".into(),
        ));
    }
    quotes.sort_by(|a, b| {
        (&a.trade_date, &a.isin, &a.exchange).cmp(&(&b.trade_date, &b.isin, &b.exchange))
    });
    securities.sort_by(|a, b| a.isin.cmp(&b.isin));
    Ok(ListedMarketData { securities, quotes })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_real_market_schema_and_preserves_unquoted_listings() {
        let dir = std::env::temp_dir().join(format!("ers-listed-data-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let universe_path = dir.join("universe.csv");
        let quote_path = dir.join("quotes.csv");
        std::fs::write(
            &universe_path,
            "isin,security_name,nse_symbol,nse_series,nse_listing_date,nse_face_value_rupees,bse_symbol,bse_series,bse_security_code,listed_on_nse,listed_on_bse,as_of_date\n\
             INE000A01000,Alpha,AAA,EQ,01-JAN-2000,10,AAA,A,500001,true,true,2026-12-10\n\
             INE000B01000,Beta,,,,,BBB,B,500002,false,true,2026-12-10\n",
        ).unwrap();
        std::fs::write(
            &quote_path,
            "trade_date,isin,exchange,symbol,series,open_paise,high_paise,low_paise,close_paise,previous_close_paise,volume,turnover_paise,trade_count\n\
             2026-12-10,INE000A01000,NSE,AAA,EQ,9500,10500,9000,10000,9000,100,1000000,10\n",
        ).unwrap();
        let data = load_listed_market_data(&universe_path, &quote_path).unwrap();
        assert_eq!(data.securities.len(), 2);
        assert_eq!(data.quotes.len(), 1);
        assert_eq!(data.quotes[0].close_paise, 10_000);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rejects_duplicate_or_unmatched_quotes() {
        let dir = std::env::temp_dir().join(format!("ers-listed-invalid-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let universe_path = dir.join("universe.csv");
        let quote_path = dir.join("quotes.csv");
        std::fs::write(
            &universe_path,
            "isin,security_name,nse_symbol,nse_series,nse_listing_date,nse_face_value_rupees,bse_symbol,bse_series,bse_security_code,listed_on_nse,listed_on_bse,as_of_date\n\
             INE000A01000,Alpha,AAA,EQ,,,AAA,A,500001,true,true,2026-12-10\n",
        ).unwrap();
        std::fs::write(
            &quote_path,
            "trade_date,isin,exchange,symbol,series,open_paise,high_paise,low_paise,close_paise,previous_close_paise,volume,turnover_paise,trade_count\n\
             2026-12-10,INE000B01000,NSE,BBB,EQ,9500,10500,9000,10000,9000,100,1000000,10\n",
        ).unwrap();
        assert!(matches!(
            load_listed_market_data(&universe_path, &quote_path),
            Err(ListedDataError::Invalid(_))
        ));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
