#!/usr/bin/env python3
"""Fetch the latest available NSE integrated financial filing per listed symbol.

The source rows are returned by NSE's public Corporate Filings / Integrated
Filing page and point directly to exchange-hosted XBRL instance documents. The
script keeps source URL, filing date, period, audit flag, reporting scope, and
all mapped statement values with every normalized company record.

This imports current NSE-listed issuers only. It does not synthesize missing
values or claim coverage of BSE-only firms, non-filers, or MCA registered-access
datasets.
"""

from __future__ import annotations

import argparse
import csv
import datetime as dt
import json
import math
import re
import time
import xml.etree.ElementTree as ET
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path
from typing import Any

import requests


NSE_PAGE = "https://www.nseindia.com/companies-listing/corporate-integrated-filing"
NSE_API = "https://www.nseindia.in/api/integrated-filing-results"
USER_AGENT = "ERS-research-ingestion/0.1 (local economic simulation; contact: project owner)"
XBRLI_NS = "http://www.xbrl.org/2003/instance"
XBRLDI_NS = "http://xbrl.org/2006/xbrldi"
NS = {"x": XBRLI_NS, "d": XBRLDI_NS}

SUMMARY_FIELDS = [
    "symbol", "isin", "company_name", "listing_exchange", "nse_series",
    "report_period_start", "report_period_end", "report_period_days",
    "filing_created_at", "filing_scope", "audited_status", "revision_status",
    "filing_currency", "rounding_level", "source_filing_url", "source_xbrl_url",
    "numeric_fact_count", "revenue_rupees", "other_income_rupees", "total_income_rupees",
    "total_expenses_rupees", "profit_before_tax_rupees", "tax_expense_rupees",
    "net_profit_rupees", "employee_benefit_expense_rupees", "materials_consumed_rupees",
    "stock_purchases_rupees", "finance_costs_rupees", "depreciation_rupees",
    "total_assets_rupees", "current_assets_rupees", "total_liabilities_rupees",
    "equity_rupees", "current_borrowings_rupees", "noncurrent_borrowings_rupees",
    "cash_and_equivalents_rupees", "inventories_rupees", "trade_receivables_rupees",
    "trade_payables_rupees",
]
FACT_FIELDS = [
    "symbol", "isin", "context_id", "concept", "numeric_value", "unit",
    "period_start", "period_end", "instant", "dimensions_json", "source_xbrl_url",
]

CONCEPTS = {
    "revenue_rupees": ("RevenueFromOperations", "Revenue"),
    "other_income_rupees": ("OtherIncome",),
    "total_income_rupees": ("Income", "TotalIncome"),
    "total_expenses_rupees": ("Expenses", "TotalExpenses"),
    "profit_before_tax_rupees": ("ProfitBeforeTax",),
    "tax_expense_rupees": ("TaxExpense", "TotalTaxExpense"),
    "net_profit_rupees": ("ProfitLossForPeriod", "ProfitLossForPeriodFromContinuingOperations"),
    "employee_benefit_expense_rupees": ("EmployeeBenefitExpense",),
    "materials_consumed_rupees": ("CostOfMaterialsConsumed",),
    "stock_purchases_rupees": ("PurchasesOfStockInTrade",),
    "finance_costs_rupees": ("FinanceCosts",),
    "depreciation_rupees": ("DepreciationDepletionAndAmortisationExpense",),
    "total_assets_rupees": ("Assets", "TotalAssets"),
    "current_assets_rupees": ("CurrentAssets",),
    "total_liabilities_rupees": ("Liabilities", "TotalLiabilities"),
    "equity_rupees": ("Equity", "EquityAttributableToOwnersOfParent"),
    "current_borrowings_rupees": ("BorrowingsCurrent",),
    "noncurrent_borrowings_rupees": ("BorrowingsNoncurrent",),
    "cash_and_equivalents_rupees": ("CashAndCashEquivalents", "CashAndCashEquivalentsCashFlowStatement"),
    "inventories_rupees": ("Inventories",),
    "trade_receivables_rupees": ("TradeReceivablesCurrent", "TradeReceivables"),
    "trade_payables_rupees": ("TradePayablesCurrent", "TradePayables"),
}


def parse_exchange_date(value: str | None) -> dt.date | None:
    if not value:
        return None
    for pattern in ("%d-%b-%Y", "%d-%b-%Y %H:%M:%S", "%Y-%m-%d"):
        try:
            return dt.datetime.strptime(value.strip(), pattern).date()
        except ValueError:
            pass
    return None


def parse_exchange_datetime(value: str | None) -> dt.datetime:
    if not value:
        return dt.datetime.min
    try:
        return dt.datetime.strptime(value.strip(), "%d-%b-%Y %H:%M:%S")
    except ValueError:
        return dt.datetime.min


def request_json(session: requests.Session, url: str, params: dict[str, Any]) -> dict[str, Any]:
    last_error: Exception | None = None
    for attempt in range(6):
        try:
            response = session.get(url, params=params, timeout=(15, 45))
            response.raise_for_status()
            value = response.json()
            if not isinstance(value, dict) or not isinstance(value.get("data"), list):
                raise ValueError("NSE filing endpoint returned an unexpected payload")
            return value
        except Exception as error:  # requests, decode, and shape errors are retried
            last_error = error
            time.sleep(min(2**attempt, 20))
    raise RuntimeError(f"failed to retrieve NSE filing page: {last_error}")


def listing_symbols(path: Path) -> dict[str, dict[str, str]]:
    with path.open(encoding="utf-8-sig", newline="") as stream:
        rows = list(csv.DictReader(stream))
    symbols = {}
    for row in rows:
        symbol = (row.get("nse_symbol") or "").strip()
        if symbol:
            symbols[symbol] = {
                "isin": row.get("isin", ""),
                "company_name": row.get("security_name", ""),
                "nse_series": row.get("nse_series", ""),
            }
    return symbols


def fetch_filing_metadata(
    symbols: set[str], from_date: str, to_date: str, page_size: int = 100
) -> tuple[list[dict[str, Any]], dict[str, Any]]:
    session = requests.Session()
    headers = {"User-Agent": USER_AGENT, "Accept": "application/json"}
    session.headers.update(headers)
    page_response = session.get(NSE_PAGE, headers=headers, timeout=(15, 45))
    page_response.raise_for_status()
    referer = page_response.url

    params = {
        "index": "equities", "from_date": from_date, "to_date": to_date,
        "type": "Integrated Filing- Financials", "page": 1, "size": page_size,
    }
    session.headers["Referer"] = referer
    first = request_json(session, NSE_API, params)
    total_count = int(first.get("totalCount") or len(first["data"]))
    pages = max(1, math.ceil(total_count / page_size))
    records = list(first["data"])
    for page in range(2, pages + 1):
        params["page"] = page
        result = request_json(session, NSE_API, params)
        records.extend(result["data"])
        if page % 25 == 0 or page == pages:
            print(f"NSE filing metadata pages {page}/{pages}; rows collected={len(records)}", flush=True)
        time.sleep(0.08)

    filtered = [
        record for record in records
        if record.get("symbol") in symbols
        and record.get("type") == "Integrated Filing- Financials"
        and record.get("xbrl")
    ]
    # Prefer the most recent reporting period and a standalone filing where
    # available. That models the listed legal entity without knowingly adding
    # its consolidated subsidiaries a second time.
    latest_date: dict[str, dt.date] = {}
    for row in filtered:
        symbol = row["symbol"]
        period_end = parse_exchange_date(row.get("qe_Date"))
        if period_end and period_end > latest_date.get(symbol, dt.date.min):
            latest_date[symbol] = period_end
    latest_period = [
        row for row in filtered
        if parse_exchange_date(row.get("qe_Date")) == latest_date.get(row.get("symbol", ""))
    ]
    selected: dict[str, dict[str, Any]] = {}
    for row in latest_period:
        symbol = row["symbol"]
        current = selected.get(symbol)
        standalone = row.get("consolidated") == "Standalone"
        current_standalone = current and current.get("consolidated") == "Standalone"
        rank = (standalone, parse_exchange_datetime(row.get("creation_Date")))
        current_rank = (bool(current_standalone), parse_exchange_datetime(current.get("creation_Date"))) if current else None
        if current is None or rank > current_rank:
            selected[symbol] = row
    manifest = {
        "source_page": NSE_PAGE,
        "source_api": NSE_API,
        "from_date": from_date,
        "to_date": to_date,
        "query_result_count_reported": total_count,
        "query_pages_requested": pages,
        "query_rows_received": len(records),
        "in_universe_filing_rows": len(filtered),
        "symbols_with_selected_filing": len(selected),
        "listed_nse_symbols_without_selected_filing": sorted(symbols - set(selected)),
    }
    return list(selected.values()), manifest


def xml_fact_document(content: bytes) -> tuple[dict[str, Any], dict[str, list[tuple[dict[str, Any], float, str]]]]:
    root = ET.fromstring(content)
    contexts: dict[str, dict[str, Any]] = {}
    for element in root.findall(f"{{{XBRLI_NS}}}context"):
        period = element.find(f"{{{XBRLI_NS}}}period")
        if period is None:
            continue
        start = period.findtext(f"{{{XBRLI_NS}}}startDate")
        end = period.findtext(f"{{{XBRLI_NS}}}endDate")
        instant = period.findtext(f"{{{XBRLI_NS}}}instant")
        dimensions = []
        for member in element.findall(f".//{{{XBRLDI_NS}}}explicitMember"):
            dimensions.append((member.get("dimension", ""), (member.text or "").strip()))
        for member in element.findall(f".//{{{XBRLDI_NS}}}typedMember"):
            dimensions.append((member.get("dimension", ""), "typed"))
        contexts[element.get("id", "")] = {
            "id": element.get("id", ""),
            "start": start, "end": end, "instant": instant, "dimensions": dimensions,
        }

    units: dict[str, str] = {}
    for unit in root.findall(f"{{{XBRLI_NS}}}unit"):
        units[unit.get("id", "")] = " ".join(
            "".join(measure.itertext()).strip()
            for measure in unit.findall(f".//{{{XBRLI_NS}}}measure")
        )

    metadata: dict[str, Any] = {}
    numeric_facts: dict[str, list[tuple[dict[str, Any], float, str]]] = {}
    for element in list(root):
        name = element.tag.rsplit("}", 1)[-1]
        value = (element.text or "").strip()
        context = contexts.get(element.get("contextRef", ""), {})
        if value and not element.get("unitRef"):
            metadata.setdefault(name, value)
            continue
        if not value or element.get("{http://www.w3.org/2001/XMLSchema-instance}nil") == "true":
            continue
        try:
            number = float(value.replace(",", ""))
        except ValueError:
            continue
        if not math.isfinite(number):
            continue
        numeric_facts.setdefault(name, []).append((context, number, units.get(element.get("unitRef", ""), "")))
    return metadata, numeric_facts


def fact_for_period(
    facts: dict[str, list[tuple[dict[str, Any], float, str]]],
    concepts: tuple[str, ...],
    period_end: str,
    is_instant: bool,
) -> float | None:
    for concept in concepts:
        candidates = []
        for context, value, unit in facts.get(concept, []):
            if "INR" not in unit.upper() or context.get("dimensions"):
                continue
            if is_instant:
                if context.get("instant") == period_end:
                    candidates.append((0, value))
            elif context.get("end") == period_end and context.get("start"):
                start = parse_exchange_date(context.get("start"))
                end = parse_exchange_date(context.get("end"))
                if start and end:
                    candidates.append(((end - start).days, value))
        if candidates:
            # Prefer a quarter rather than year-to-date/cumulative facts; for
            # balance-sheet concepts prefer the undimensioned instant fact.
            return min(candidates, key=lambda item: item[0])[1]
    return None


def normalize_filing(
    row: dict[str, Any], symbol_record: dict[str, str], content: bytes
) -> dict[str, Any]:
    metadata, facts = xml_fact_document(content)
    period_end = parse_exchange_date(row.get("qe_Date"))
    if period_end is None:
        raise ValueError("NSE filing has an invalid reporting-period end date")
    period_end_iso = period_end.isoformat()
    duration_starts = []
    for fact_list in facts.values():
        for context, _, _ in fact_list:
            if context.get("end") == period_end_iso and context.get("start"):
                start = parse_exchange_date(context["start"])
                if start:
                    duration_starts.append(start)
    duration_start = max(duration_starts, default=None)
    duration_days = (period_end - duration_start).days if duration_start else None
    if duration_days is None or duration_days <= 0:
        raise ValueError("XBRL filing has no valid duration context for the reported period")

    summary = {field: "" for field in SUMMARY_FIELDS}
    summary.update({
        "symbol": row.get("symbol", ""),
        "isin": metadata.get("ISIN") or symbol_record.get("isin", ""),
        "company_name": metadata.get("NameOfTheCompany") or row.get("cmName") or symbol_record.get("company_name", ""),
        "listing_exchange": "NSE",
        "nse_series": symbol_record.get("nse_series", ""),
        "report_period_start": duration_start.isoformat(),
        "report_period_end": period_end_iso,
        "report_period_days": str(duration_days),
        "filing_created_at": row.get("creation_Date", ""),
        "filing_scope": row.get("consolidated", ""),
        "audited_status": row.get("audited", ""),
        "revision_status": row.get("type_Sub", ""),
        "filing_currency": metadata.get("DescriptionOfPresentationCurrency", ""),
        "rounding_level": metadata.get("LevelOfRounding", ""),
        "source_filing_url": row.get("ixbrl", ""),
        "source_xbrl_url": row.get("xbrl", ""),
        "numeric_fact_count": str(sum(len(entries) for entries in facts.values())),
    })
    for field, concepts in CONCEPTS.items():
        is_instant = field in {
            "total_assets_rupees", "current_assets_rupees", "total_liabilities_rupees",
            "equity_rupees", "current_borrowings_rupees", "noncurrent_borrowings_rupees",
            "cash_and_equivalents_rupees", "inventories_rupees", "trade_receivables_rupees",
            "trade_payables_rupees",
        }
        value = fact_for_period(facts, concepts, period_end_iso, is_instant)
        if value is not None:
            summary[field] = str(round(value))
    return summary


def normalized_all_facts(
    row: dict[str, Any], symbol_record: dict[str, str], content: bytes
) -> list[dict[str, str]]:
    metadata, facts = xml_fact_document(content)
    isin = metadata.get("ISIN") or symbol_record.get("isin", "")
    source_url = row.get("xbrl", "")
    rows = []
    for concept, values in facts.items():
        for context, value, unit in values:
            rows.append({
                "symbol": row.get("symbol", ""),
                "isin": isin,
                "context_id": context.get("id", ""),
                "concept": concept,
                "numeric_value": repr(value),
                "unit": unit,
                "period_start": context.get("start") or "",
                "period_end": context.get("end") or "",
                "instant": context.get("instant") or "",
                "dimensions_json": json.dumps(context.get("dimensions", []), separators=(",", ":")),
                "source_xbrl_url": source_url,
            })
    return rows


def fetch_xbrl_and_normalize(
    filing: dict[str, Any], symbols: dict[str, dict[str, str]]
) -> tuple[str, dict[str, Any] | None, list[dict[str, str]], str | None]:
    symbol = filing["symbol"]
    last_error: Exception | None = None
    for attempt in range(5):
        try:
            response = requests.get(
                filing["xbrl"],
                headers={"User-Agent": USER_AGENT, "Referer": NSE_PAGE},
                timeout=(20, 90),
            )
            response.raise_for_status()
            record = normalize_filing(filing, symbols[symbol], response.content)
            facts = normalized_all_facts(filing, symbols[symbol], response.content)
            return symbol, record, facts, None
        except Exception as error:
            last_error = error
            time.sleep(min(2**attempt, 16))
    return symbol, None, [], f"{type(last_error).__name__}: {last_error}"


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--universe", type=Path, required=True)
    parser.add_argument("--from-date", default="01-01-2025", help="NSE date filter DD-MM-YYYY")
    parser.add_argument("--to-date", default=dt.date.today().strftime("%d-%m-%Y"), help="NSE date filter DD-MM-YYYY")
    parser.add_argument("--out", type=Path, default=Path("data/normalized"))
    parser.add_argument("--workers", type=int, default=2)
    parser.add_argument("--max-companies", type=int, help="Optional small local smoke run")
    args = parser.parse_args()
    if not 1 <= args.workers <= 6:
        parser.error("--workers must be between 1 and 6")
    symbols = listing_symbols(args.universe)
    filings, manifest = fetch_filing_metadata(symbols.keys(), args.from_date, args.to_date)
    filings.sort(key=lambda row: row.get("symbol", ""))
    if args.max_companies:
        filings = filings[: args.max_companies]
    args.out.mkdir(parents=True, exist_ok=True)

    output_rows = []
    failures = []
    args.out.mkdir(parents=True, exist_ok=True)
    snapshot_day = dt.datetime.now(dt.timezone.utc).date().isoformat()
    facts_path = args.out / f"india-listed-company-xbrl-facts-{snapshot_day}.csv"
    facts_stream = facts_path.open("w", encoding="utf-8", newline="")
    facts_writer = csv.DictWriter(facts_stream, fieldnames=FACT_FIELDS)
    facts_writer.writeheader()
    fact_row_count = 0
    try:
        with ThreadPoolExecutor(max_workers=args.workers) as pool:
            futures = [pool.submit(fetch_xbrl_and_normalize, filing, symbols) for filing in filings]
            for index, future in enumerate(as_completed(futures), start=1):
                symbol, record, facts, error = future.result()
                if record:
                    output_rows.append(record)
                    facts_writer.writerows(facts)
                    fact_row_count += len(facts)
                else:
                    failures.append({"symbol": symbol, "error": error})
                if index % 100 == 0 or index == len(futures):
                    facts_stream.flush()
                    print(f"XBRL company records {index}/{len(futures)}; normalized={len(output_rows)}; facts={fact_row_count}; failures={len(failures)}", flush=True)
    finally:
        facts_stream.close()

    output_rows.sort(key=lambda row: row["symbol"])
    output_path = args.out / f"india-listed-company-financials-{snapshot_day}.csv"
    with output_path.open("w", encoding="utf-8", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=SUMMARY_FIELDS)
        writer.writeheader()
        writer.writerows(output_rows)

    manifest.update({
        "snapshot_date": snapshot_day,
        "listed_nse_symbols": len(symbols),
        "selected_financial_filings": len(filings),
        "normalized_company_rows": len(output_rows),
        "xbrl_parse_or_download_failures": failures,
        "financials_file": output_path.name,
        "all_numeric_xbrl_facts_file": facts_path.name,
        "all_numeric_xbrl_fact_rows": fact_row_count,
        "financial_field_units": "monetary values in INR; reported duration and balance-sheet instant retained",
        "financial_fact_policy": "missing taxonomy concepts stay blank; no missing filing or value is imputed as zero",
        "notes": [
            "NSE-only universe. BSE-only issuers are not covered by this filing query.",
            "Standalone filings are preferred at the latest period to reduce group/subsidiary double counting; consolidated is retained when standalone is unavailable.",
            "XBRL taxonomy concepts vary. The raw numeric fact count and source URL are retained; the listed normalized concepts are selected by exact element name and undimensioned period context.",
            "Company filings are company-reported accounting data, not independently audited in every row; audited status is retained as filed.",
            "NSE's Integrated Filing endpoint and XBRL documents are served from its official corporate filings pages.",
            "A second long-form file retains every numeric, undimensioned and dimensioned XBRL fact from each selected filing; the summary CSV is the explicit simulation feature map.",
        ],
    })
    (args.out / f"india-listed-company-financials-manifest-{snapshot_day}.json").write_text(
        json.dumps(manifest, indent=2) + "\n", encoding="utf-8"
    )
    print(json.dumps(manifest, indent=2))


if __name__ == "__main__":
    main()
