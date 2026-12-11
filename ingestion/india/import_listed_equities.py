#!/usr/bin/env python3
"""Normalize public NSE/BSE equity security masters and one day's UDiFF quotes.

This script is intentionally offline: download source files from the exchanges,
record them under data/raw, and then normalize reproducibly from those copies.
It does not infer company financial statements from market prices.
"""

from __future__ import annotations

import argparse
import csv
import datetime as dt
import io
import json
import re
import zipfile
from collections import Counter
from decimal import Decimal, InvalidOperation, ROUND_HALF_UP
from pathlib import Path


ISIN_RE = re.compile(r"^[A-Z]{2}[A-Z0-9]{9}[0-9]$")
SECURITY_FIELDS = [
    "isin", "security_name", "nse_symbol", "nse_series", "nse_listing_date",
    "nse_face_value_rupees", "bse_symbol", "bse_series", "bse_security_code",
    "listed_on_nse", "listed_on_bse", "as_of_date",
]
QUOTE_FIELDS = [
    "trade_date", "isin", "exchange", "symbol", "series", "open_paise",
    "high_paise", "low_paise", "close_paise", "previous_close_paise",
    "volume", "turnover_paise", "trade_count",
]


def read_csv_bytes(path: Path, member: str | None = None) -> list[dict[str, str]]:
    if path.suffix.lower() == ".zip":
        with zipfile.ZipFile(path) as archive:
            candidates = [name for name in archive.namelist() if name.lower().endswith(".csv")]
            if member:
                candidates = [name for name in candidates if Path(name).name.startswith(member)]
            if not candidates:
                raise ValueError(f"no CSV found in {path}")
            with archive.open(candidates[0]) as stream:
                text = io.TextIOWrapper(stream, encoding="utf-8-sig", newline="")
                return list(csv.DictReader(text))
    with path.open(encoding="utf-8-sig", newline="") as stream:
        return list(csv.DictReader(stream))


def normalized_isin(value: str | None) -> str:
    isin = (value or "").strip().upper()
    return isin if ISIN_RE.fullmatch(isin) else ""


def paise(value: str | None) -> int:
    if not value or not value.strip():
        return 0
    amount = Decimal(value.strip()) * 100
    return int(amount.quantize(Decimal("1"), rounding=ROUND_HALF_UP))


def count_value(value: str | None) -> int:
    if not value or not value.strip():
        return 0
    return int(Decimal(value.strip()).quantize(Decimal("1"), rounding=ROUND_HALF_UP))


def nse_securities(path: Path) -> dict[str, dict[str, str]]:
    rows = read_csv_bytes(path)
    result: dict[str, dict[str, str]] = {}
    for row in rows:
        isin = normalized_isin(row.get(" ISIN NUMBER", row.get("ISIN NUMBER")))
        if not isin:
            continue
        symbol = row.get("SYMBOL", "").strip()
        record = result.setdefault(isin, {"isin": isin, "security_name": ""})
        record.update({
            "security_name": record["security_name"] or row.get("NAME OF COMPANY", "").strip(),
            "nse_symbol": symbol,
            "nse_series": row.get(" SERIES", row.get("SERIES", "")).strip(),
            "nse_listing_date": row.get(" DATE OF LISTING", row.get("DATE OF LISTING", "")).strip(),
            "nse_face_value_rupees": row.get(" FACE VALUE", row.get("FACE VALUE", "")).strip(),
            "listed_on_nse": "true",
        })
    return result


def bse_securities(path: Path) -> dict[str, dict[str, str]]:
    rows = read_csv_bytes(path, "BSE_EQ_SCRIP_")
    result: dict[str, dict[str, str]] = {}
    for row in rows:
        if row.get("SctyTpFlg", "").strip() != "EQ":
            continue
        if row.get("Sts", "").strip() != "A" or row.get("DelFlg", "").strip() == "Y":
            continue
        isin = normalized_isin(row.get("ISIN"))
        if not isin:
            continue
        record = result.setdefault(isin, {"isin": isin, "security_name": ""})
        record.update({
            "security_name": record["security_name"] or row.get("FinInstrmNm", "").strip(),
            "bse_symbol": row.get("TckrSymb", "").strip(),
            "bse_series": row.get("SctySrs", "").strip(),
            "bse_security_code": row.get("FinInstrmId", "").strip(),
            "listed_on_bse": "true",
        })
    return result


def securities_table(nse_path: Path, bse_path: Path, as_of: str) -> list[dict[str, str]]:
    records = nse_securities(nse_path)
    for isin, bse_record in bse_securities(bse_path).items():
        record = records.setdefault(isin, {"isin": isin, "security_name": ""})
        for key, value in bse_record.items():
            if value and (not record.get(key) or key == "security_name"):
                record[key] = value
    result = []
    for record in records.values():
        record["listed_on_nse"] = record.get("listed_on_nse", "false")
        record["listed_on_bse"] = record.get("listed_on_bse", "false")
        record["as_of_date"] = as_of
        result.append({field: record.get(field, "") for field in SECURITY_FIELDS})
    return sorted(result, key=lambda row: row["isin"])


def exchange_quotes(
    path: Path,
    exchange: str,
    universe: dict[str, dict[str, str]],
) -> list[dict[str, str]]:
    rows = read_csv_bytes(path)
    result: list[dict[str, str]] = []
    for row in rows:
        if row.get("Sgmt", "").strip() != "CM" or row.get("FinInstrmTp", "").strip() != "STK":
            continue
        isin = normalized_isin(row.get("ISIN"))
        if not isin or isin not in universe:
            continue
        expected_series = universe[isin].get("nse_series" if exchange == "NSE" else "bse_series", "")
        if expected_series and row.get("SctySrs", "").strip() != expected_series:
            continue
        if not row.get("ClsPric", "").strip():
            continue
        result.append({
            "trade_date": row.get("TradDt", "").strip(),
            "isin": isin,
            "exchange": exchange,
            "symbol": row.get("TckrSymb", "").strip(),
            "series": row.get("SctySrs", "").strip(),
            "open_paise": str(paise(row.get("OpnPric"))),
            "high_paise": str(paise(row.get("HghPric"))),
            "low_paise": str(paise(row.get("LwPric"))),
            "close_paise": str(paise(row.get("ClsPric"))),
            "previous_close_paise": str(paise(row.get("PrvsClsgPric"))),
            "volume": str(count_value(row.get("TtlTradgVol"))),
            "turnover_paise": str(paise(row.get("TtlTrfVal"))),
            "trade_count": str(count_value(row.get("TtlNbOfTxsExctd"))),
        })
    return result


def write_csv(path: Path, fields: list[str], rows: list[dict[str, str]]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("w", encoding="utf-8", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=fields, extrasaction="ignore")
        writer.writeheader()
        writer.writerows(rows)


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--as-of", required=True, help="Exchange snapshot date YYYY-MM-DD")
    parser.add_argument("--nse-master", type=Path, required=True)
    parser.add_argument("--bse-master", type=Path, required=True)
    parser.add_argument("--nse-bhavcopy", type=Path, required=True)
    parser.add_argument("--bse-bhavcopy", type=Path, required=True)
    parser.add_argument("--out", type=Path, default=Path("data/normalized"))
    args = parser.parse_args()
    dt.date.fromisoformat(args.as_of)

    securities = securities_table(args.nse_master, args.bse_master, args.as_of)
    universe = {row["isin"]: row for row in securities}
    quotes = exchange_quotes(args.nse_bhavcopy, "NSE", universe)
    quotes += exchange_quotes(args.bse_bhavcopy, "BSE", universe)
    quote_keys = [(row["exchange"], row["trade_date"], row["isin"]) for row in quotes]
    duplicates = [key for key, count in Counter(quote_keys).items() if count > 1]
    if duplicates:
        raise ValueError(f"duplicate exchange/date/ISIN quotes: {duplicates[:5]}")

    write_csv(args.out / f"india-listed-securities-{args.as_of}.csv", SECURITY_FIELDS, securities)
    write_csv(args.out / f"india-listed-eod-quotes-{args.as_of}.csv", QUOTE_FIELDS, quotes)
    quoted_isins = {row["isin"] for row in quotes}
    manifest = {
        "as_of_date": args.as_of,
        "nse_source": "https://nsearchives.nseindia.com/content/equities/EQUITY_L.csv",
        "bse_source": "https://www.bseindia.com/downloads/Help/file/scrip.zip",
        "nse_bhavcopy_source_pattern": "https://nsearchives.nseindia.com/content/cm/BhavCopy_NSE_CM_0_0_0_YYYYMMDD_F_0000.csv.zip",
        "bse_bhavcopy_source_pattern": "https://www.bseindia.com/download/BhavCopy/Equity/BhavCopy_BSE_CM_0_0_0_YYYYMMDD_F_0000.csv",
        "security_records_by_exchange": {
            "NSE": sum(row["listed_on_nse"] == "true" for row in securities),
            "BSE": sum(row["listed_on_bse"] == "true" for row in securities),
            "unique_isins_union": len(securities),
        },
        "quote_records_by_exchange": dict(Counter(row["exchange"] for row in quotes)),
        "unique_isins_with_quote": len(quoted_isins),
        "listed_isins_without_quote_that_day": len(set(universe) - quoted_isins),
        "quote_coverage_percent": round(len(quoted_isins) / len(universe) * 100, 2) if universe else 0,
        "units": {"prices": "paise/share", "turnover": "paise", "volume": "shares"},
        "notes": [
            "Universe rows represent listed equity securities identified by ISIN; one issuer may have multiple share classes.",
            "Daily quotes are actual exchange UDiFF close, volume, turnover, and trade-count observations.",
            "No quote on the snapshot date is missing data, never a zero price or zero economic activity.",
            "These files do not contain company income statements, balance sheets, ownership links, or input-output relationships.",
        ],
    }
    (args.out / f"india-listed-market-manifest-{args.as_of}.json").write_text(
        json.dumps(manifest, indent=2) + "\n", encoding="utf-8"
    )
    print(json.dumps(manifest, indent=2))


if __name__ == "__main__":
    main()
