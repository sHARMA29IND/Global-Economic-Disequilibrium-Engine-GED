#!/usr/bin/env python3
"""Build a source-linked NSE industry label snapshot from archived disclosures."""

from __future__ import annotations

import argparse
import csv
import datetime as dt
import gzip
import json
from collections import Counter
from pathlib import Path


FIELDS = [
    "symbol", "isin", "company_name", "industry_label", "classification_date",
    "source_announcement_description", "source_announcement_query_url",
]


def parse_date(record: dict[str, object]) -> tuple[dt.datetime, str]:
    for key, pattern in (
        ("an_dt", "%d-%b-%Y %H:%M:%S"),
        ("dt", "%d-%b-%Y %H:%M:%S"),
        ("sort_date", "%Y-%m-%d %H:%M:%S"),
    ):
        value = str(record.get(key) or "").strip()
        if not value:
            continue
        try:
            parsed = dt.datetime.strptime(value, pattern)
            return parsed, parsed.date().isoformat()
        except ValueError:
            pass
    return dt.datetime.min, ""


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--universe", type=Path,
        default=Path("data/normalized/india-listed-securities-2026-12-10.csv"),
    )
    parser.add_argument(
        "--announcement-dir", type=Path,
        default=Path("data/normalized/nse-history/announcements"),
    )
    parser.add_argument(
        "--out", type=Path,
        default=Path("data/normalized/india-listed-company-industry-classifications.csv"),
    )
    args = parser.parse_args()

    with args.universe.open(encoding="utf-8-sig", newline="") as stream:
        symbols = {
            row["nse_symbol"]: {
                "isin": row["isin"],
                "company_name": row["security_name"],
            }
            for row in csv.DictReader(stream)
            if row.get("nse_symbol", "").strip()
        }

    latest: dict[str, tuple[dt.datetime, dict[str, str]]] = {}
    file_count = 0
    record_count = 0
    for path in sorted(args.announcement_dir.glob("equities-*.jsonl.gz")):
        file_count += 1
        try:
            with gzip.open(path, "rt", encoding="utf-8") as stream:
                for line in stream:
                    try:
                        envelope = json.loads(line)
                    except json.JSONDecodeError:
                        continue
                    record = envelope.get("source_record") or {}
                    symbol = str(record.get("symbol") or "").strip()
                    if symbol not in symbols:
                        continue
                    label = str(record.get("smIndustry") or "").strip()
                    if not label or label == "-":
                        continue
                    record_count += 1
                    date_value, date_label = parse_date(record)
                    prior = latest.get(symbol)
                    if prior and prior[0] >= date_value:
                        continue
                    identity = symbols[symbol]
                    latest[symbol] = (date_value, {
                        "symbol": symbol,
                        "isin": identity["isin"],
                        "company_name": str(record.get("sm_name") or identity["company_name"]),
                        "industry_label": label,
                        "classification_date": date_label,
                        "source_announcement_description": str(record.get("desc") or ""),
                        "source_announcement_query_url": str(envelope.get("source_query_url") or ""),
                    })
        except OSError:
            continue

    rows = [value[1] for value in latest.values()]
    rows.sort(key=lambda row: row["symbol"])
    args.out.parent.mkdir(parents=True, exist_ok=True)
    with args.out.open("w", encoding="utf-8", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=FIELDS)
        writer.writeheader()
        writer.writerows(rows)

    manifest = {
        "source_universe": str(args.universe),
        "source_announcement_archive": str(args.announcement_dir),
        "output": str(args.out),
        "current_nse_symbol_count": len(symbols),
        "announcement_files_scanned": file_count,
        "matched_announcement_rows_with_exchange_industry": record_count,
        "classified_current_nse_symbols": len(rows),
        "coverage_percent": round(len(rows) / len(symbols) * 100.0, 2) if symbols else 0.0,
        "industry_label_count": len({row["industry_label"] for row in rows}),
        "industry_labels": dict(Counter(row["industry_label"] for row in rows)),
        "classification_date_range": [
            min((row["classification_date"] for row in rows if row["classification_date"]), default=""),
            max((row["classification_date"] for row in rows if row["classification_date"]), default=""),
        ],
        "scope_note": "Industry labels are directly observed NSE announcement metadata, joined by current NSE symbol. This archive does not map NSE labels to MoSPI Supply and Use Table industries.",
    }
    args.out.with_suffix(".manifest.json").write_text(
        json.dumps(manifest, indent=2) + "\n", encoding="utf-8"
    )
    print(json.dumps(manifest, indent=2))


if __name__ == "__main__":
    main()
