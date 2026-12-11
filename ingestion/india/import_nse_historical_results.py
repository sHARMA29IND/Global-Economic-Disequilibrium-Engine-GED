#!/usr/bin/env python3
"""Archive historical NSE company results and extract their reported values.

The official NSE financial-results API returns quarterly/annual result rows
and links to the exchange's XBRL or legacy HTML statement. This importer keeps
the API metadata, downloads linked statements within a caller-set byte budget,
and writes source-linked long-form facts. It covers symbols in the supplied
current NSE universe; historical delisted issuers require a dated security
master and are reported as a separate coverage gap.
"""

from __future__ import annotations

import argparse
import csv
import datetime as dt
import gzip
import hashlib
import json
import os
import re
import sys
import threading
import time
import xml.etree.ElementTree as ET
from concurrent.futures import ThreadPoolExecutor, as_completed
from html.parser import HTMLParser
from pathlib import Path
from typing import Any
from urllib.parse import urlparse

import requests

sys.path.insert(0, str(Path(__file__).resolve().parent))
from import_nse_company_financials import xml_fact_document


PAGE = "https://www.nseindia.com/companies-listing/corporate-filings-financial-results"
API = "https://www.nseindia.in/api/corporates-financial-results"
UA = "ERS-public-filing-archive/0.1 (local economic simulation; NSE public filings)"
MIN_YEAR = 2007
MAX_DOC_BYTES = 32 * 1024 * 1024
NUMBER_RE = re.compile(r"^[+-]?(?:\d[\d,]*\.?\d*|\.\d+)$")
THREAD_LOCAL = threading.local()


def load_symbols(path: Path) -> dict[str, dict[str, str]]:
    with path.open(encoding="utf-8-sig", newline="") as handle:
        output = {}
        for row in csv.DictReader(handle):
            symbol = (row.get("nse_symbol") or "").strip()
            if symbol:
                output[symbol] = {
                    "isin": row.get("isin", ""),
                    "company_name": row.get("security_name", ""),
                }
    return output


def make_session() -> requests.Session:
    last_error: Exception | None = None
    for attempt in range(5):
        session = requests.Session()
        session.headers.update({
            "User-Agent": UA,
            "Accept": "application/json, text/html, application/xml, */*",
            "Accept-Language": "en-US,en;q=0.9",
            "Referer": PAGE,
        })
        try:
            response = session.get(PAGE, timeout=(15, 90))
            response.raise_for_status()
            session.headers["Referer"] = response.url
            return session
        except Exception as error:
            last_error = error
            session.close()
            time.sleep(min(2**attempt, 20))
    raise RuntimeError(f"failed to open NSE company-result page: {last_error}")


def worker_session() -> requests.Session:
    session = getattr(THREAD_LOCAL, "session", None)
    if session is None:
        session = make_session()
        THREAD_LOCAL.session = session
    return session


def date_of(value: Any) -> dt.date | None:
    if not value:
        return None
    for pattern in ("%d-%b-%Y", "%d-%m-%Y", "%Y-%m-%d"):
        try:
            return dt.datetime.strptime(str(value).strip(), pattern).date()
        except ValueError:
            pass
    return None


def json_gz(path: Path, value: Any) -> tuple[int, str]:
    path.parent.mkdir(parents=True, exist_ok=True)
    raw = (json.dumps(value, ensure_ascii=False, separators=(",", ":")) + "\n").encode("utf-8")
    digest = hashlib.sha256(raw).hexdigest()
    with path.open("wb") as target:
        with gzip.GzipFile(fileobj=target, mode="wb", mtime=0, compresslevel=6) as stream:
            stream.write(raw)
    return len(raw), digest


def write_manifest(path: Path, value: dict[str, Any]) -> None:
    """Replace the status file atomically so readers never see a partial JSON."""
    temporary = path.with_name(path.name + ".tmp")
    with temporary.open("w", encoding="utf-8") as stream:
        json.dump(value, stream, indent=2)
        stream.write("\n")
        stream.flush()
        os.fsync(stream.fileno())
    os.replace(temporary, path)


def request_results(session: requests.Session, symbol: str, period: str) -> tuple[list[dict[str, Any]], int]:
    last_error: Exception | None = None
    for attempt in range(5):
        try:
            response = session.get(
                API,
                params={"index": "equities", "symbol": symbol, "period": period},
                timeout=(15, 90),
            )
            response.raise_for_status()
            data = response.json()
            if not isinstance(data, list) or any(not isinstance(row, dict) for row in data):
                raise ValueError("unexpected NSE financial-results payload")
            return data, len(response.content)
        except Exception as error:
            last_error = error
            time.sleep(min(2**attempt, 16))
    raise RuntimeError(f"NSE history query failed for {symbol}/{period}: {last_error}")


def fetch_symbol_history(symbol: str, identity: dict[str, str], from_year: int, to_year: int, delay: float) -> tuple[str, list[dict[str, Any]], int, str | None]:
    bundle: list[dict[str, Any]] = []
    source_bytes = 0
    try:
        session = worker_session()
        for period in ("Quarterly", "Annual"):
            rows, size = request_results(session, symbol, period)
            source_bytes += size
            for row in rows:
                period_end = date_of(row.get("toDate"))
                if period_end and from_year <= period_end.year <= to_year:
                    row.setdefault("symbol", symbol)
                    row.setdefault("isin", identity.get("isin", ""))
                    row.setdefault("companyName", identity.get("company_name", ""))
                    bundle.append(row)
            time.sleep(delay)
        return symbol, bundle, source_bytes, None
    except Exception as error:
        return symbol, bundle, source_bytes, f"{type(error).__name__}: {error}"


class StatementTableParser(HTMLParser):
    """Select the legacy statement table with Description/Amount columns."""

    def __init__(self) -> None:
        super().__init__(convert_charrefs=True)
        self.table_depth = 0
        self.candidate_depth: int | None = None
        self.candidate_rows: list[list[str]] = []
        self.row: list[str] | None = None
        self.cell: list[str] | None = None
        self.rows: list[list[str]] = []
        self.unit = ""

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        attrs_map = dict(attrs)
        if tag.lower() == "table":
            self.table_depth += 1
            classes = (attrs_map.get("class") or "").lower().split()
            if "table-bordered" in classes:
                self.candidate_depth = self.table_depth
                self.candidate_rows = []
        elif self.candidate_depth == self.table_depth and tag.lower() == "tr":
            self.row = []
        elif self.candidate_depth == self.table_depth and tag.lower() in {"td", "th"} and self.row is not None:
            self.cell = []

    def handle_endtag(self, tag: str) -> None:
        lower = tag.lower()
        if self.candidate_depth == self.table_depth and lower in {"td", "th"} and self.cell is not None:
            value = " ".join("".join(self.cell).split())
            if self.row is not None:
                self.row.append(value)
            self.cell = None
        elif self.candidate_depth == self.table_depth and lower == "tr" and self.row is not None:
            if len(self.row) >= 2:
                self.candidate_rows.append(self.row)
            self.row = None
        elif lower == "table":
            if self.candidate_depth == self.table_depth:
                header = next(
                    (
                        row for row in self.candidate_rows
                        if row[0].strip().lower() == "description"
                        and "amount" in row[1].strip().lower()
                    ),
                    None,
                )
                if header is not None:
                    self.rows = self.candidate_rows
                    self.unit = header[1].strip()
                self.candidate_depth = None
                self.candidate_rows = []
            self.table_depth = max(0, self.table_depth - 1)

    def handle_data(self, data: str) -> None:
        if self.cell is not None:
            self.cell.append(data)


def numeric(raw: str) -> float | None:
    raw = raw.strip().replace("−", "-")
    if not NUMBER_RE.fullmatch(raw):
        return None
    try:
        return float(raw.replace(",", ""))
    except ValueError:
        return None


def html_facts(content: bytes, filing: dict[str, Any]) -> list[dict[str, Any]]:
    parser = StatementTableParser()
    parser.feed(content.decode("utf-8", errors="replace"))
    filed_end = date_of(filing.get("toDate"))
    filed_start = date_of(filing.get("fromDate"))
    facts = []
    for row in parser.rows:
        if row[0].strip().lower() == "description":
            continue
        label, raw_value = row[0].strip(), row[1].strip()
        if not label:
            continue
        value = numeric(raw_value)
        facts.append({
            "symbol": filing.get("symbol", ""),
            "isin": filing.get("isin", ""),
            "company_name": filing.get("companyName", ""),
            "period": filing.get("period", ""),
            "financial_year": filing.get("financialYear", ""),
            "period_start": filing.get("fromDate", ""),
            "period_end": filed_end.isoformat() if filed_end else filing.get("toDate", ""),
            "filing_period_end": filed_end.isoformat() if filed_end else filing.get("toDate", ""),
            "filing_period_start": filed_start.isoformat() if filed_start else filing.get("fromDate", ""),
            "filing_date": filing.get("filingDate", ""),
            "audited": filing.get("audited", ""),
            "scope": filing.get("consolidated", ""),
            "cumulative": filing.get("cumulative", ""),
            "row_label": label,
            "reported_value": raw_value,
            "numeric_value": value,
            "reported_unit": parser.unit,
            "source_url": filing.get("_source_url", ""),
            "sequence_number": filing.get("seqNumber", ""),
        })
    return facts


def xbrl_facts(content: bytes, filing: dict[str, Any]) -> list[dict[str, Any]]:
    _, facts_by_concept = xml_fact_document(content)
    filed_end = date_of(filing.get("toDate"))
    filed_start = date_of(filing.get("fromDate"))
    output = []
    for concept, entries in facts_by_concept.items():
        for context, value, unit in entries:
            output.append({
                "symbol": filing.get("symbol", ""),
                "isin": filing.get("isin", ""),
                "company_name": filing.get("companyName", ""),
                "period": filing.get("period", ""),
                "financial_year": filing.get("financialYear", ""),
                "period_start": context.get("start") or "",
                "period_end": context.get("end") or context.get("instant") or filing.get("toDate", ""),
                "filing_period_end": filed_end.isoformat() if filed_end else filing.get("toDate", ""),
                "filing_period_start": filed_start.isoformat() if filed_start else filing.get("fromDate", ""),
                "filing_date": filing.get("filingDate", ""),
                "audited": filing.get("audited", ""),
                "scope": filing.get("consolidated", ""),
                "cumulative": filing.get("cumulative", ""),
                "row_label": concept,
                "reported_value": repr(value),
                "numeric_value": value,
                "reported_unit": unit,
                "context_id": context.get("id", ""),
                "dimensions_json": json.dumps(context.get("dimensions", []), separators=(",", ":")),
                "source_url": filing.get("_source_url", ""),
                "sequence_number": filing.get("seqNumber", ""),
            })
    return output


class SourceByteBudget:
    def __init__(self, maximum: int, used: int) -> None:
        self.maximum = maximum
        self.used = used
        self.reserved = 0
        self.lock = threading.Lock()

    def reserve(self, content_length: int | None) -> int | None:
        with self.lock:
            remaining = self.maximum - self.used - self.reserved
            if remaining <= 0:
                return None
            allowance = content_length if content_length is not None else min(MAX_DOC_BYTES, remaining - 64 * 1024)
            if allowance <= 0 or allowance > remaining or allowance > MAX_DOC_BYTES:
                return None
            self.reserved += allowance
            return allowance

    def finish(self, reservation: int, actual: int) -> None:
        with self.lock:
            self.reserved -= reservation
            self.used += actual


def bounded_get(session: requests.Session, url: str, budget: SourceByteBudget) -> tuple[bytes | None, str | None, int]:
    last_error = None
    for attempt in range(5):
        reservation: int | None = None
        wire_body = bytearray()
        try:
            with session.get(url, stream=True, timeout=(15, 90)) as response:
                if response.status_code in {403, 404, 410}:
                    return None, f"HTTP {response.status_code}", 0
                response.raise_for_status()
                length = response.headers.get("Content-Length")
                declared = int(length) if length and length.isdigit() else None
                if declared == 0:
                    return None, "empty-document", 0
                if declared is not None and declared > MAX_DOC_BYTES:
                    return None, "document-too-large", 0
                reservation = budget.reserve(declared)
                if reservation is None:
                    return None, "source-size-budget", 0
                for chunk in response.raw.stream(64 * 1024, decode_content=False):
                    if chunk:
                        wire_body.extend(chunk)
                        if len(wire_body) > reservation:
                            budget.finish(reservation, reservation)
                            reservation = None
                            return None, "source-size-budget", 0
                # requests transparently decompresses gzip content. The policy
                # cap is on bytes served, so count the compressed transfer but
                # return decoded content for parsers and readable local files.
                transferred_size = declared if declared is not None else len(wire_body)
                budget.finish(reservation, transferred_size)
                reservation = None
                body = gzip.decompress(wire_body) if response.headers.get("Content-Encoding", "").lower() == "gzip" else wire_body
                if not body:
                    return None, "empty-document", transferred_size
                return bytes(body), None, transferred_size
        except Exception as error:
            if reservation is not None:
                budget.finish(reservation, len(wire_body))
            last_error = error
            time.sleep(min(2**attempt, 16))
    return None, f"{type(last_error).__name__}: {last_error}", 0


def write_fact_file(path: Path, rows: list[dict[str, Any]]) -> tuple[int, str]:
    path.parent.mkdir(parents=True, exist_ok=True)
    digest = hashlib.sha256()
    raw_size = 0
    with path.open("wb") as target:
        with gzip.GzipFile(fileobj=target, mode="wb", mtime=0, compresslevel=6) as stream:
            for row in rows:
                line = (json.dumps(row, ensure_ascii=False, separators=(",", ":")) + "\n").encode()
                stream.write(line)
                digest.update(line)
                raw_size += len(line)
    return raw_size, digest.hexdigest()


def download_and_parse(filing: dict[str, Any], destination: Path, budget: SourceByteBudget) -> tuple[str, dict[str, Any]]:
    url = filing["_source_url"]
    destination.parent.mkdir(parents=True, exist_ok=True)
    if destination.exists() and destination.stat().st_size:
        content = destination.read_bytes()
        source_size = 0
    else:
        try:
            session = worker_session()
        except Exception as error:
            return url, {"status": "error", "error": f"{type(error).__name__}: {error}",
                         "symbol": filing.get("symbol"), "period": filing.get("toDate")}
        content, error, source_size = bounded_get(session, url, budget)
        if error:
            return url, {"status": "budget_stopped" if error == "source-size-budget" else "error", "error": error,
                         "symbol": filing.get("symbol"), "period": filing.get("toDate")}
        destination.write_bytes(content or b"")
    try:
        facts = xbrl_facts(content or b"", filing) if filing["_doc_kind"] == "xbrl" else html_facts(content or b"", filing)
        fact_path = destination.with_suffix(destination.suffix + ".facts.jsonl.gz")
        fact_bytes, digest = write_fact_file(fact_path, facts)
        return url, {
            "status": "complete", "symbol": filing.get("symbol"), "period": filing.get("toDate"),
            "fact_schema_version": 2,
            "document_kind": filing["_doc_kind"], "source_bytes": source_size,
            "stored_file": str(destination), "fact_rows": len(facts),
            "normalized_fact_file": str(fact_path), "normalized_fact_bytes": fact_bytes,
            "sha256_uncompressed_jsonl": digest,
        }
    except Exception as error:
        return url, {"status": "parse_error", "symbol": filing.get("symbol"), "period": filing.get("toDate"),
                     "stored_file": str(destination), "source_bytes": source_size,
                     "error": f"{type(error).__name__}: {error}"}


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--universe", type=Path, required=True)
    parser.add_argument("--from-year", type=int, default=MIN_YEAR)
    parser.add_argument("--to-year", type=int, default=dt.date.today().year)
    parser.add_argument("--out", type=Path, default=Path("data/normalized/nse-history"))
    parser.add_argument("--max-source-bytes", type=int, default=1_000_000_000)
    parser.add_argument("--max-symbols", type=int, help="optional small smoke run")
    parser.add_argument("--workers", type=int, default=4)
    parser.add_argument("--delay-seconds", type=float, default=0.06)
    args = parser.parse_args()
    if args.from_year < 2000 or args.to_year < args.from_year or args.max_source_bytes <= 0 or not 1 <= args.workers <= 8:
        parser.error("invalid year range or source byte budget")

    args.out.mkdir(parents=True, exist_ok=True)
    manifest_path = args.out / "nse-historical-results-manifest.json"
    manifest = json.loads(manifest_path.read_text()) if manifest_path.exists() else {"metadata_jobs": {}, "document_jobs": {}, "source_bytes": 0}
    metadata_jobs: dict[str, Any] = manifest.setdefault("metadata_jobs", {})
    document_jobs: dict[str, Any] = manifest.setdefault("document_jobs", {})
    source_bytes = int(manifest.get("source_bytes", 0))
    symbols = load_symbols(args.universe)
    if args.max_symbols:
        symbols = dict(list(symbols.items())[:args.max_symbols])
    # The API query is per symbol and reports the full available period history.
    pending_symbols = [
        (symbol, identity) for symbol, identity in symbols.items()
        if metadata_jobs.get(symbol, {}).get("status") != "complete"
        or not (args.out / "result-metadata" / f"{symbol}.json.gz").exists()
    ]
    completed_meta = len(symbols) - len(pending_symbols)
    with ThreadPoolExecutor(max_workers=args.workers) as pool:
        futures = {
            pool.submit(fetch_symbol_history, symbol, identity, args.from_year, args.to_year, args.delay_seconds): symbol
            for symbol, identity in pending_symbols
        }
        for index, future in enumerate(as_completed(futures), start=1):
            symbol, bundle, query_sizes, error = future.result()
            source_bytes += query_sizes
            meta_path = args.out / "result-metadata" / f"{symbol}.json.gz"
            if error:
                metadata_jobs[symbol] = {"status": "error", "source_api_bytes": query_sizes, "error": error}
            else:
                _, digest = json_gz(meta_path, bundle)
                metadata_jobs[symbol] = {
                    "status": "complete", "source_api_bytes": query_sizes,
                    "compressed_metadata_bytes": meta_path.stat().st_size,
                    "row_count": len(bundle), "sha256_uncompressed_json": digest,
                    "metadata_file": str(meta_path),
                }
            completed_meta += 1
            manifest["source_bytes"] = source_bytes
            if index % 50 == 0 or index == len(futures):
                write_manifest(manifest_path, manifest)
                row_count = sum(x.get("row_count", 0) for x in metadata_jobs.values())
                print(f"metadata {completed_meta}/{len(symbols)} issuers; rows={row_count}; source={source_bytes/1e6:.1f} MB", flush=True)
            if source_bytes >= args.max_source_bytes:
                for task in futures:
                    task.cancel()
                manifest["stopped_at"] = "metadata-source-budget"
                write_manifest(manifest_path, manifest)
                print(json.dumps({k: v for k, v in manifest.items() if k not in {"metadata_jobs", "document_jobs"}}, indent=2))
                return

    # Interleave issuers chronologically so a byte cap leaves broad early-year
    # coverage rather than completing only the first symbols alphabetically.
    filings: list[dict[str, Any]] = []
    for symbol in symbols:
        meta_path = args.out / "result-metadata" / f"{symbol}.json.gz"
        if not meta_path.exists():
            continue
        with gzip.open(meta_path, "rt", encoding="utf-8") as stream:
            for row in json.load(stream):
                links = row.get("xbrl")
                if not links or str(links).strip().endswith("/-"):
                    links = row.get("resultDetailedDataLink")
                if not links or str(links).strip() in {"-", "None"}:
                    continue
                if not str(links).startswith("http"):
                    links = "https://nsearchives.nseindia.in" + str(links)
                if urlparse(str(links)).netloc not in {"nsearchives.nseindia.in", "www.nseindia.in"}:
                    continue
                row["_source_url"] = str(links)
                row["_doc_kind"] = "xbrl" if ".xml" in str(links).lower() else "html"
                filings.append(row)
    filings.sort(key=lambda row: (date_of(row.get("toDate")) or dt.date.max, row.get("symbol", ""), row.get("seqNumber", "")))
    manifest["financial_result_rows"] = len(filings)
    unique: dict[str, dict[str, Any]] = {}
    for row in filings:
        unique.setdefault(row["_source_url"], row)
    filings = list(unique.values())
    manifest["unique_statement_documents"] = len(filings)
    failures = manifest.setdefault("document_failures", [])
    pending_documents: list[tuple[dict[str, Any], Path]] = []
    for number, filing in enumerate(filings, start=1):
        url = filing["_source_url"]
        prior_job = document_jobs.get(url, {})
        if prior_job.get("status") == "complete" and prior_job.get("fact_schema_version") == 2:
            continue
        if (
            prior_job.get("status") == "error"
            and str(prior_job.get("error", "")).startswith(("HTTP 403", "HTTP 404", "HTTP 410", "empty-document"))
        ):
            continue
        relative = Path("statements") / str(filing.get("symbol", "UNKNOWN")) / (
            re.sub(r"[^A-Za-z0-9_.-]", "_", str(filing.get("seqNumber") or number))
            + (".xml" if filing["_doc_kind"] == "xbrl" else ".html")
        )
        destination = args.out / relative
        pending_documents.append((filing, destination))

    budget = SourceByteBudget(args.max_source_bytes, source_bytes)
    done_docs = sum(
        x.get("status") == "complete" and x.get("fact_schema_version") == 2
        for x in document_jobs.values()
    )
    budget_stopped = False
    batch_size = max(args.workers * 8, 32)
    for offset in range(0, len(pending_documents), batch_size):
        batch = pending_documents[offset:offset + batch_size]
        batch_budget_stopped = False
        with ThreadPoolExecutor(max_workers=args.workers) as pool:
            futures = {
                pool.submit(download_and_parse, filing, destination, budget): filing
                for filing, destination in batch
            }
            for future in as_completed(futures):
                url, job = future.result()
                document_jobs[url] = job
                if job.get("status") == "complete":
                    done_docs += 1
                elif job.get("status") == "budget_stopped":
                    batch_budget_stopped = True
                    manifest["stopped_at"] = {
                        "phase": "statement-download", "url": url,
                        "date": job.get("period"),
                    }
                elif job.get("status") in {"error", "parse_error"}:
                    failures.append({"url": url, "symbol": job.get("symbol"), "toDate": job.get("period"), "error": job.get("error")})
                if done_docs % 100 == 0:
                    manifest["source_bytes"] = budget.used
                    write_manifest(manifest_path, manifest)
                    print(f"documents complete={done_docs}/{len(filings)}; source={budget.used/1e6:.1f} MB", flush=True)
        source_bytes = budget.used
        manifest["source_bytes"] = source_bytes
        write_manifest(manifest_path, manifest)
        if batch_budget_stopped or source_bytes >= args.max_source_bytes:
            budget_stopped = True
            break

    manifest["source_bytes"] = source_bytes
    manifest["requested_from_year"] = args.from_year
    manifest["requested_to_year"] = args.to_year
    manifest["current_nse_symbols_requested"] = len(symbols)
    manifest["metadata_symbols_complete"] = sum(x.get("status") == "complete" for x in metadata_jobs.values())
    manifest["documents_complete"] = sum(x.get("status") == "complete" for x in document_jobs.values())
    manifest["normalized_fact_rows"] = sum(int(x.get("fact_rows", 0)) for x in document_jobs.values())
    manifest["byte_budget_exhausted"] = budget_stopped
    if not budget_stopped:
        manifest.pop("stopped_at", None)
    manifest["coverage_notes"] = [
        "Current NSE symbols only; delisted issuers and BSE-only issuers are not enumerated by the supplied current security master.",
        "NSE API result rows are retained even when a linked statement is missing or the exchange no longer serves it.",
        "Quarterly and annual filings, standalone and consolidated scopes, and revisions may overlap; use the metadata fields when modeling.",
        "Legacy HTML values retain the exchange-reported label, raw number, and reported unit. XBRL values retain concept, unit, dates, dimensions, and context.",
    ]
    write_manifest(manifest_path, manifest)
    print(json.dumps({k: v for k, v in manifest.items() if k not in {"metadata_jobs", "document_jobs", "document_failures"}}, indent=2))


if __name__ == "__main__":
    main()
