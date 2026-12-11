#!/usr/bin/env python3
"""Derive exact-match listed-to-listed links from public NSE order disclosures.

Only order/contract events that explicitly name a counterparty are considered.
Issuer/counterparty direction follows the disclosed event wording; company
matching is exact after normalizing punctuation and common legal suffixes.
No fuzzy or ticker-guess matching is performed.
"""

from __future__ import annotations

import argparse
import csv
import json
import re
from collections import Counter
from pathlib import Path


FIELDS = [
    "event_occurrence_date", "date_reported", "event_type", "announcement_type",
    "supplier_symbol", "supplier_name", "supplier_isin", "buyer_symbol",
    "buyer_name", "buyer_isin", "counterparty_as_disclosed",
    "contract_value_rupees", "contract_value_unit", "contract_value_normalization_basis", "execution_period",
    "execution_days", "monthly_execution_flow_rupees", "related_party",
    "ordinary_course", "direction_basis", "relationship_evidence",
    "source_xbrl_url", "source_ixbrl_url",
]

LEGAL_WORDS = re.compile(
    r"\b(?:M\s*/\s*S|MS|MESSRS|LIMITED|LTD|PRIVATE|PVT|PUBLIC|PLC|"
    r"CORPORATION|CORP|INCORPORATED|INC|COMPANY|CO|LLP|LLC|LP)\b"
)
EXECUTION_RE = re.compile(
    r"\b(\d+(?:\.\d+)?)\s*(days?|weeks?|months?|years?)\b", re.IGNORECASE
)
EXECUTION_RANGE_RE = re.compile(
    r"\b\d+(?:\.\d+)?\s*(?:to|[-–—])\s*\d+(?:\.\d+)?\s*(?:days?|weeks?|months?|years?)\b",
    re.IGNORECASE,
)


def normalize_name(value: str | None) -> str:
    text = (value or "").upper().replace("&", " AND ")
    text = re.sub(r"[^A-Z0-9]+", " ", text)
    text = LEGAL_WORDS.sub(" ", text)
    return " ".join(text.split())


def execution_days(value: str | None) -> float | None:
    text = value or ""
    if EXECUTION_RANGE_RE.search(text):
        return None
    match = EXECUTION_RE.search(text)
    if not match:
        return None
    number = float(match.group(1))
    unit = match.group(2).lower()
    factor = 1.0 if unit.startswith("day") else 7.0 if unit.startswith("week") else 30.4375 if unit.startswith("month") else 365.25
    days = number * factor
    return days if 0 < days <= 3650 else None


def symbol_of(company: dict[str, str]) -> str:
    return company.get("nse_symbol") or company.get("bse_symbol") or company.get("symbol", "")


def read_rows(path: Path) -> list[dict[str, str]]:
    with path.open(encoding="utf-8-sig", newline="") as stream:
        return list(csv.DictReader(stream))


def write_csv(path: Path, rows: list[dict[str, str]]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("w", encoding="utf-8", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=FIELDS, extrasaction="ignore")
        writer.writeheader()
        writer.writerows(rows)


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--universe", type=Path,
        default=Path("data/normalized/india-listed-securities-2026-12-10.csv"),
    )
    parser.add_argument(
        "--disclosures", type=Path,
        default=Path("data/normalized/nse-history/india-listed-structured-contract-disclosures.csv"),
    )
    parser.add_argument(
        "--out", type=Path,
        default=Path("data/normalized/india-listed-company-contract-network.csv"),
    )
    args = parser.parse_args()

    securities = read_rows(args.universe)
    aliases: dict[str, list[dict[str, str]]] = {}
    for company in securities:
        name = normalize_name(company.get("security_name"))
        # Avoid short generic labels becoming accidental legal-name matches.
        if len(name.replace(" ", "")) >= 5:
            aliases.setdefault(name, []).append(company)

    source_rows = read_rows(args.disclosures)
    output: list[dict[str, str]] = []
    counters: Counter[str] = Counter()
    ambiguous = 0
    for row in source_rows:
        event = row.get("event_type", "")
        event_lower = event.lower()
        if row.get("announcement_type", "").strip().lower() != "new":
            continue
        if "bagging/receiving" in event_lower:
            direction = "reporting_issuer_is_supplier"
            supplier = {
                "symbol": row.get("symbol", ""),
                "security_name": row.get("company_name", ""),
                "isin": row.get("isin", ""),
            }
            counterparty_role = "buyer"
        elif "awarding of order" in event_lower:
            direction = "reporting_issuer_is_buyer"
            supplier = None
            counterparty_role = "supplier"
        else:
            continue
        counters["new_order_disclosures"] += 1

        counterparties = aliases.get(normalize_name(row.get("counterparty")), [])
        if len(counterparties) != 1:
            if len(counterparties) > 1:
                ambiguous += 1
            else:
                counters["unmatched_counterparties"] += 1
            continue
        matched = counterparties[0]
        if not matched.get("isin") or matched["isin"] == row.get("isin"):
            counters["self_or_invalid_links"] += 1
            continue
        if direction == "reporting_issuer_is_supplier":
            buyer = matched
        else:
            buyer = {
                "isin": row.get("isin", ""),
                "nse_symbol": row.get("symbol", ""),
                "security_name": row.get("company_name", ""),
            }
            supplier = matched

        amount = row.get("contract_value_rupees", "")
        unit = row.get("contract_value_unit", "")
        try:
            amount_number = float(amount) if unit.upper() == "INR" else 0.0
        except (TypeError, ValueError):
            amount_number = 0.0
        days = execution_days(row.get("execution_period"))
        flow = amount_number * 30.4375 / days if amount_number > 0 and days else None
        related = row.get("related_party", "").strip().lower()
        evidence = "public_exchange_contract_disclosure_exact_counterparty_match"
        counters["exact_listed_relationships"] += 1
        if amount_number > 0:
            counters["relationships_with_inr_value"] += 1
        if flow is not None and related != "true":
            counters["relationships_with_value_and_duration_excluding_related_party"] += 1
        output.append({
            "event_occurrence_date": row.get("event_occurrence_date", ""),
            "date_reported": row.get("date_reported", ""),
            "event_type": event,
            "announcement_type": row.get("announcement_type", ""),
            "supplier_symbol": symbol_of(supplier),
            "supplier_name": supplier.get("security_name", ""),
            "supplier_isin": supplier.get("isin", ""),
            "buyer_symbol": symbol_of(buyer),
            "buyer_name": buyer.get("security_name", ""),
            "buyer_isin": buyer.get("isin", ""),
            "counterparty_as_disclosed": row.get("counterparty", ""),
            "contract_value_rupees": repr(amount_number) if amount_number > 0 else "",
            "contract_value_unit": unit,
            "contract_value_normalization_basis": row.get("contract_value_normalization_basis", ""),
            "execution_period": row.get("execution_period", ""),
            "execution_days": repr(days) if days is not None else "",
            "monthly_execution_flow_rupees": repr(flow) if flow is not None else "",
            "related_party": related,
            "ordinary_course": row.get("ordinary_course", ""),
            "direction_basis": direction + ("; counterparty_is_" + counterparty_role),
            "relationship_evidence": evidence,
            "source_xbrl_url": row.get("source_xbrl_url", ""),
            "source_ixbrl_url": row.get("source_ixbrl_url", ""),
        })

    output.sort(key=lambda row: (
        row["event_occurrence_date"], row["supplier_symbol"], row["buyer_symbol"], row["source_xbrl_url"]
    ))
    write_csv(args.out, output)
    summary = {
        "source_universe": str(args.universe),
        "source_disclosures": str(args.disclosures),
        "output": str(args.out),
        "listed_security_count": len(securities),
        "structured_disclosure_count": len(source_rows),
        "new_order_disclosure_count": counters["new_order_disclosures"],
        "exact_listed_relationship_count": len(output),
        "unique_issuer_count": len({row["supplier_isin"] for row in output} | {row["buyer_isin"] for row in output}),
        "relationship_count_by_event_type": dict(Counter(row["event_type"] for row in output)),
        "ambiguous_exact_name_matches": ambiguous,
        **counters,
        "matching_policy": "Exact normalized legal name only; ambiguous, missing, fuzzy, and short names are not linked.",
        "scope_note": "The graph contains only disclosed new order/contract counterparties that exactly match a current listed issuer. It is a sparse partial contract graph, not a full recurring supplier/customer register.",
    }
    summary_path = args.out.with_suffix(".manifest.json")
    summary_path.write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(summary, indent=2))


if __name__ == "__main__":
    main()
