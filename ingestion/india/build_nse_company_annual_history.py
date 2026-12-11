#!/usr/bin/env python3
"""Build an annual, source-linked company P&L panel from NSE history facts."""

from __future__ import annotations

import argparse
import csv
import datetime as dt
import gzip
import json
import re
from pathlib import Path
from typing import Any
from urllib.parse import urlparse


FIELDS = [
    "symbol", "isin", "company_name", "financial_year", "period_end",
    "filing_date", "audited_status", "filing_scope", "revenue_rupees",
    "total_expenses_rupees", "profit_before_tax_rupees",
    "revenue_yoy_change_percent", "source_statement_url", "sequence_number",
]
CONCEPTS = {
    "revenue_rupees": {"revenuefromoperations", "revenue"},
    "total_expenses_rupees": {"expenses", "totalexpenses"},
    "profit_before_tax_rupees": {"profitbeforetax"},
}


def number(value: Any) -> float | None:
    if value is None or value == "":
        return None
    try:
        result = float(str(value).replace(",", ""))
        return result if result == result and abs(result) != float("inf") else None
    except (ValueError, TypeError):
        return None


def report_year(financial_year: str, period_end: str) -> int | None:
    matches = re.findall(r"(?:19|20)\d{2}", financial_year or "")
    if matches:
        return int(matches[-1])
    try:
        end = dt.date.fromisoformat(period_end[:10])
        return end.year if end.month >= 4 else end.year - 1
    except ValueError:
        return None


def source_url(row: dict[str, Any]) -> str | None:
    value = row.get("xbrl")
    if not value or str(value).strip().endswith("/-"):
        value = row.get("resultDetailedDataLink")
    if not value or str(value).strip() in {"-", "None"}:
        return None
    value = str(value)
    if not value.startswith("http"):
        value = "https://nsearchives.nseindia.in" + value
    return value if urlparse(value).netloc in {"nsearchives.nseindia.in", "www.nseindia.in"} else None


def load_source_metadata(root: Path) -> dict[str, dict[str, Any]]:
    output: dict[str, dict[str, Any]] = {}
    for path in (root / "result-metadata").glob("*.json.gz"):
        try:
            with gzip.open(path, "rt", encoding="utf-8") as stream:
                for row in json.load(stream):
                    url = source_url(row)
                    if url:
                        output[url] = row
        except (OSError, json.JSONDecodeError):
            continue
    return output


def inr_multiplier(unit: str) -> float | None:
    text = (unit or "").lower()
    if "inr" in text or "rupee" in text or "rs." in text or "rs " in text:
        if "lakh" in text:
            return 100_000.0
        if "crore" in text:
            return 10_000_000.0
        return 1.0
    return None


def html_metric(label: str) -> str | None:
    text = re.sub(r"[^a-z0-9]+", " ", (label or "").lower()).strip()
    if "net sales income from operations" in text or "revenue from operations" in text:
        return "revenue_rupees"
    if text == "total income":
        return "revenue_rupees"
    if text.startswith("total expenditure") or text.startswith("total expenses"):
        return "total_expenses_rupees"
    if "ordinary activities before tax" in text or "profit before tax" in text:
        return "profit_before_tax_rupees"
    return None


def metric_from_document(path: Path, source_metadata: dict[str, dict[str, Any]]) -> dict[str, Any] | None:
    facts: list[dict[str, Any]] = []
    try:
        with gzip.open(path, "rt", encoding="utf-8") as stream:
            for line in stream:
                facts.append(json.loads(line))
    except (OSError, json.JSONDecodeError):
        return None
    if not facts:
        return None
    first = facts[0]
    if (first.get("period") or "").lower() != "annual":
        return None
    meta = source_metadata.get(str(first.get("source_url") or ""), {})
    filing_end = str(meta.get("toDate") or first.get("filing_period_end") or first.get("period_end") or "")
    try:
        period_end = dt.datetime.strptime(filing_end, "%d-%b-%Y").date().isoformat()
    except ValueError:
        period_end = filing_end[:10]
    if not period_end:
        return None
    values: dict[str, tuple[float, int]] = {}
    xbrl = any("context_id" in row for row in facts)
    for row in facts:
        if xbrl:
            unit = str(row.get("reported_unit") or "")
            if "inr" not in unit.lower() and "rupee" not in unit.lower():
                continue
            if row.get("dimensions_json") not in {None, "", "[]"}:
                continue
            start = str(row.get("period_start") or "")
            end = str(row.get("period_end") or "")
            try:
                if not start or not end or end[:10] != period_end[:10] or (dt.date.fromisoformat(end[:10]) - dt.date.fromisoformat(start[:10])).days not in range(300, 401):
                    continue
            except ValueError:
                continue
            concept = re.sub(r"[^a-z0-9]", "", str(row.get("row_label") or "").lower())
            candidates = [field for field, names in CONCEPTS.items() if concept in names]
            multiplier = 1.0
        else:
            field = html_metric(str(row.get("row_label") or ""))
            candidates = [field] if field else []
            multiplier = inr_multiplier(str(row.get("reported_unit") or "")) or 0.0
        if not candidates or multiplier == 0.0:
            continue
        raw_value = number(row.get("numeric_value"))
        if raw_value is None and not xbrl:
            raw_value = number(row.get("reported_value"))
        if raw_value is None:
            continue
        for field in candidates:
            current = values.get(field)
            value = raw_value * multiplier
            # Keep the first fact in the preferred context; duplicate XBRL
            # contexts can encode the same statement concept more than once.
            if current is None:
                values[field] = (value, 1)
    if not values:
        return None
    result = {
        "symbol": first.get("symbol", ""),
        "isin": first.get("isin", ""),
        "company_name": first.get("company_name", ""),
        "financial_year": first.get("financial_year") or meta.get("financialYear", ""),
        "period_end": period_end,
        "filing_date": first.get("filing_date") or meta.get("filingDate", ""),
        "audited_status": first.get("audited") or meta.get("audited", ""),
        "filing_scope": first.get("scope") or meta.get("consolidated", ""),
        "source_statement_url": first.get("source_url", ""),
        "sequence_number": first.get("sequence_number") or meta.get("seqNumber", ""),
    }
    for field in CONCEPTS:
        result[field] = values[field][0] if field in values else None
    return result


def rank(row: dict[str, Any]) -> tuple[int, int, str, str]:
    audited = str(row.get("audited_status", "")).lower().startswith("audit")
    standalone = str(row.get("filing_scope", "")).lower() in {"standalone", "non-consolidated"}
    return int(audited), int(standalone), str(row.get("filing_date", "")), str(row.get("sequence_number", ""))


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--history-dir", type=Path, default=Path("data/normalized/nse-history/statements"))
    parser.add_argument("--out", type=Path, default=Path("data/normalized/india-listed-company-annual-history.csv"))
    parser.add_argument("--from-year", type=int, default=2007)
    parser.add_argument("--to-year", type=int, default=dt.date.today().year)
    args = parser.parse_args()
    source_metadata = load_source_metadata(args.history_dir.parent)
    selected: dict[tuple[str, str], dict[str, Any]] = {}
    files = list(args.history_dir.glob("**/*.facts.jsonl.gz"))
    for index, path in enumerate(files, start=1):
        row = metric_from_document(path, source_metadata)
        if row is None:
            continue
        year = report_year(row["financial_year"], row["period_end"])
        if year is None or not args.from_year <= year <= args.to_year:
            continue
        row["_fiscal_year"] = year
        key = (row["symbol"], row["period_end"])
        if key not in selected or rank(row) > rank(selected[key]):
            selected[key] = row
        if index % 5000 == 0:
            print(f"read {index}/{len(files)} statement fact files; annual company-periods={len(selected)}", flush=True)

    rows = sorted(selected.values(), key=lambda row: (row["symbol"], row["_fiscal_year"], row["period_end"]))
    previous_by_symbol: dict[str, dict[str, Any]] = {}
    for row in rows:
        previous = previous_by_symbol.get(row["symbol"])
        old_revenue = previous.get("revenue_rupees") if previous else None
        revenue = row.get("revenue_rupees")
        row["revenue_yoy_change_percent"] = (
            (revenue / old_revenue - 1.0) * 100.0
            if revenue is not None and old_revenue not in {None, 0.0}
            and row["_fiscal_year"] - previous["_fiscal_year"] == 1
            else None
        )
        previous_by_symbol[row["symbol"]] = row

    args.out.parent.mkdir(parents=True, exist_ok=True)
    with args.out.open("w", encoding="utf-8", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=FIELDS, extrasaction="ignore")
        writer.writeheader()
        writer.writerows(rows)
    print(json.dumps({
        "output": str(args.out), "source_fact_files": len(files),
        "company_year_rows": len(rows), "companies": len({row['symbol'] for row in rows}),
        "period_start": min((row["period_end"] for row in rows), default=None),
        "period_end": max((row["period_end"] for row in rows), default=None),
        "notes": "Annual results only; latest audited statement preferred, then standalone. Source statements retain all scopes and revisions.",
    }, indent=2))


if __name__ == "__main__":
    main()
