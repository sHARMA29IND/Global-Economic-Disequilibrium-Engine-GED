#!/usr/bin/env python3
"""Archive public NSE corporate announcements and structured order disclosures.

This is a resumable, monthly snapshot of the exchange's public filing feed.
It retains every returned JSON field and source attachment URL, and writes a
separate keyword/XBRL-indexed project and contract disclosure stream. Raw
attachments are not bulk-downloaded by this metadata stage.
"""

from __future__ import annotations

import argparse
import calendar
import datetime as dt
import gzip
import hashlib
import json
import time
from pathlib import Path
from typing import Any
from urllib.parse import urlencode

import requests


NSE_ANNOUNCEMENTS_PAGE = "https://www.nseindia.com/companies-listing/corporate-filings-announcements"
NSE_XBRL_PAGE = "https://www.nseindia.com/companies-listing/corporate-filings-announcements-xbrl"
NSE_ANNOUNCEMENTS_API = "https://www.nseindia.in/api/corporate-announcements"
NSE_XBRL_API = "https://www.nseindia.in/api/XBRL-announcements"
USER_AGENT = "ERS-public-filing-archive/0.1 (company research; local offline archive)"
PROJECT_CONTRACT_TERMS = (
    "order", "contract", "project", "work order", "letter of award", "letter of intent",
    "loa", "loi", "awarded", "bagged", "received", "concession", "epc", "turnkey",
    "construction", "commissioning", "capital expenditure", "capex", "project cost",
    "purchase order", "supply agreement", "award of", "contract value", "execution of",
)
MAX_RESPONSE_BYTES_WITHOUT_LENGTH = 256 * 1024 * 1024


def month_windows(start: dt.date, end: dt.date):
    year, month = start.year, start.month
    while (year, month) <= (end.year, end.month):
        first = dt.date(year, month, 1)
        last = dt.date(year, month, calendar.monthrange(year, month)[1])
        yield max(first, start), min(last, end)
        month += 1
        if month > 12:
            year += 1
            month = 1


def nse_date(value: dt.date) -> str:
    return value.strftime("%d-%m-%Y")


def make_session(page: str) -> requests.Session:
    session = requests.Session()
    session.headers.update({
        "User-Agent": USER_AGENT,
        "Accept": "application/json, text/plain, */*",
        "Accept-Language": "en-US,en;q=0.9",
        "Referer": page,
    })
    response = session.get(page, timeout=(15, 45))
    response.raise_for_status()
    session.headers["Referer"] = response.url
    return session


def request_json_bounded(
    session: requests.Session,
    url: str,
    params: dict[str, str],
    remaining_budget: int,
) -> tuple[list[dict[str, Any]] | None, int, str | None]:
    query_url = f"{url}?{urlencode(params)}"
    last_error: Exception | None = None
    for attempt in range(5):
        try:
            with session.get(url, params=params, stream=True, timeout=(15, 120)) as response:
                response.raise_for_status()
                length = response.headers.get("Content-Length")
                if length and int(length) > remaining_budget:
                    return None, 0, "source-size-budget"
                body = bytearray()
                for chunk in response.iter_content(chunk_size=1024 * 1024):
                    if not chunk:
                        continue
                    body.extend(chunk)
                    if len(body) > remaining_budget:
                        return None, len(body), "source-size-budget"
                records = json.loads(body)
                if not isinstance(records, list):
                    raise ValueError("NSE filing endpoint did not return a JSON list")
                if not all(isinstance(row, dict) for row in records):
                    raise ValueError("NSE filing list contains a non-object record")
                return records, len(body), None
        except Exception as error:
            last_error = error
            time.sleep(min(2**attempt, 16))
    return None, 0, f"{type(last_error).__name__}: {last_error} ({query_url})"


def keyword_matches(record: dict[str, Any]) -> list[str]:
    evidence = " ".join(
        str(record.get(key) or "")
        for key in ("desc", "attchmntText", "subject", "summary", "eventType", "eventDescription")
    ).lower()
    return [term for term in PROJECT_CONTRACT_TERMS if term in evidence]


def jsonl_gz_write(path: Path, rows: list[dict[str, Any]]) -> tuple[int, str]:
    path.parent.mkdir(parents=True, exist_ok=True)
    digest = hashlib.sha256()
    raw_count = 0
    with path.open("wb") as raw_stream:
        with gzip.GzipFile(fileobj=raw_stream, mode="wb", mtime=0, compresslevel=6) as stream:
            for row in rows:
                line = (json.dumps(row, ensure_ascii=False, separators=(",", ":")) + "\n").encode("utf-8")
                stream.write(line)
                digest.update(line)
                raw_count += len(line)
    return raw_count, digest.hexdigest()


def load_manifest(path: Path) -> dict[str, Any]:
    if path.exists():
        return json.loads(path.read_text(encoding="utf-8"))
    return {"jobs": {}, "source_bytes": 0}


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--from-date", default="01-01-2007", help="DD-MM-YYYY")
    parser.add_argument("--to-date", default=dt.datetime.now(dt.timezone.utc).date().strftime("%d-%m-%Y"), help="DD-MM-YYYY")
    parser.add_argument("--segments", default="equities,sme", help="comma-separated NSE indexes")
    parser.add_argument("--out", type=Path, default=Path("data/normalized/nse-history"))
    parser.add_argument(
        "--max-source-bytes", type=int, default=1_300_000_000,
        help="maximum uncompressed NSE response bytes fetched by this run/archive",
    )
    parser.add_argument("--delay-seconds", type=float, default=0.15)
    parser.add_argument("--include-structured-awards", action=argparse.BooleanOptionalAction, default=True)
    parser.add_argument("--only-first-months", type=int, help="small local smoke run")
    args = parser.parse_args()

    try:
        start = dt.datetime.strptime(args.from_date, "%d-%m-%Y").date()
        end = dt.datetime.strptime(args.to_date, "%d-%m-%Y").date()
    except ValueError as error:
        parser.error(str(error))
    if end < start or args.max_source_bytes <= 0 or args.delay_seconds < 0:
        parser.error("date range, source budget, or delay is invalid")
    segments = [item.strip() for item in args.segments.split(",") if item.strip()]
    if not segments or any(segment not in {"equities", "sme"} for segment in segments):
        parser.error("--segments supports equities and sme")

    args.out.mkdir(parents=True, exist_ok=True)
    manifest_path = args.out / "nse-company-history-manifest.json"
    manifest = load_manifest(manifest_path)
    jobs: dict[str, dict[str, Any]] = manifest.setdefault("jobs", {})
    source_bytes = int(manifest.get("source_bytes", 0))
    windows = list(month_windows(start, end))
    if args.only_first_months:
        windows = windows[:args.only_first_months]

    # NSE's structured award XBRL interface was introduced recently. Capture
    # it first so ordinary announcements cannot crowd it out of the budget.
    if args.include_structured_awards:
        award_start = max(start, dt.date(2024, 1, 1))
        for index in segments:
            award_windows = list(month_windows(award_start, end))
            if args.only_first_months:
                award_windows = award_windows[:args.only_first_months]
            session = make_session(NSE_XBRL_PAGE)
            for from_day, to_day in award_windows:
                for event_type in ("award", "para-b"):
                    job_id = f"award:{index}:{event_type}:{from_day:%Y-%m}"
                    if job_id in jobs and jobs[job_id].get("status") == "complete":
                        continue
                    remaining = args.max_source_bytes - source_bytes
                    params = {
                        "index": index,
                        "from_date": nse_date(from_day),
                        "to_date": nse_date(to_day),
                        "type": event_type,
                    }
                    rows, size, error = request_json_bounded(session, NSE_XBRL_API, params, remaining)
                    if error:
                        jobs[job_id] = {"status": "budget_stopped" if error == "source-size-budget" else "error", "error": error}
                        manifest["source_bytes"] = source_bytes
                        manifest["stopped_at_job"] = job_id
                        manifest_path.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
                        print(json.dumps({k: v for k, v in manifest.items() if k != "jobs"}, indent=2))
                        return
                    source_bytes += size
                    tagged_rows = []
                    for row in rows or []:
                        tagged_rows.append({
                            "source_endpoint": NSE_XBRL_API,
                            "source_query": params,
                            "source_query_url": f"{NSE_XBRL_API}?{urlencode(params)}",
                            "source_record": row,
                            "project_contract_keywords": keyword_matches(row),
                            "structured_award_event": True,
                        })
                    dest = args.out / "structured-awards" / f"{index}-{event_type}-{from_day:%Y-%m}.jsonl.gz"
                    raw_bytes, sha256 = jsonl_gz_write(dest, tagged_rows)
                    jobs[job_id] = {
                        "status": "complete", "index": index, "event_type": event_type,
                        "from_date": nse_date(from_day), "to_date": nse_date(to_day),
                        "record_count": len(rows or []), "source_bytes": size,
                        "normalized_bytes": raw_bytes, "stored_file": str(dest),
                        "sha256_uncompressed_jsonl": sha256,
                        "source_query_url": f"{NSE_XBRL_API}?{urlencode(params)}",
                    }
                    manifest["source_bytes"] = source_bytes
                    manifest_path.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
                    time.sleep(args.delay_seconds)
                    if jobs.get(job_id, {}).get("status") != "complete":
                        manifest["source_bytes"] = source_bytes
                        manifest["stopped_at_job"] = job_id
                        manifest_path.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
                        print(json.dumps(manifest, indent=2))
                        return

    for index in segments:
        session = make_session(NSE_ANNOUNCEMENTS_PAGE)
        for from_day, to_day in windows:
            job_id = f"announcement:{index}:{from_day:%Y-%m}"
            if job_id in jobs and jobs[job_id].get("status") == "complete":
                continue
            remaining = args.max_source_bytes - source_bytes
            params = {
                "index": index,
                "from_date": nse_date(from_day),
                "to_date": nse_date(to_day),
            }
            rows, size, error = request_json_bounded(session, NSE_ANNOUNCEMENTS_API, params, remaining)
            if error:
                jobs[job_id] = {"status": "budget_stopped" if error == "source-size-budget" else "error", "error": error}
                manifest["source_bytes"] = source_bytes
                manifest["stopped_at_job"] = job_id
                manifest_path.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
                print(json.dumps(manifest, indent=2))
                return

            base_rows = []
            contract_rows = []
            for row in rows or []:
                matched = keyword_matches(row)
                tagged = {
                    "source_endpoint": NSE_ANNOUNCEMENTS_API,
                    "source_query": params,
                    "source_query_url": f"{NSE_ANNOUNCEMENTS_API}?{urlencode(params)}",
                    "source_record": row,
                    "project_contract_keywords": matched,
                }
                base_rows.append(tagged)
                if matched:
                    contract_rows.append(tagged)

            month = from_day.strftime("%Y-%m")
            all_path = args.out / "announcements" / f"{index}-{month}.jsonl.gz"
            matched_path = args.out / "project-contract-matches" / f"{index}-{month}.jsonl.gz"
            normalized_bytes, digest = jsonl_gz_write(all_path, base_rows)
            match_bytes, match_digest = jsonl_gz_write(matched_path, contract_rows)
            source_bytes += size
            jobs[job_id] = {
                "status": "complete", "index": index,
                "from_date": nse_date(from_day), "to_date": nse_date(to_day),
                "record_count": len(base_rows), "keyword_match_count": len(contract_rows),
                "source_bytes": size, "normalized_jsonl_bytes": normalized_bytes,
                "project_contract_jsonl_bytes": match_bytes,
                "stored_file": str(all_path), "project_contract_file": str(matched_path),
                "sha256_uncompressed_jsonl": digest,
                "sha256_project_contract_jsonl": match_digest,
                "source_query_url": f"{NSE_ANNOUNCEMENTS_API}?{urlencode(params)}",
            }
            manifest["source_bytes"] = source_bytes
            manifest["completed_jobs"] = sum(row.get("status") == "complete" for row in jobs.values())
            manifest_path.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
            print(
                f"{job_id}: filings={len(base_rows)}, project/contract text matches={len(contract_rows)}, "
                f"response={size / 1024:.1f} KiB, budget used={source_bytes / 1_000_000:.1f} MB",
                flush=True,
            )
            time.sleep(args.delay_seconds)

    manifest["source_bytes"] = source_bytes
    manifest["requested_from_date"] = args.from_date
    manifest["requested_to_date"] = args.to_date
    manifest["completed_jobs"] = sum(row.get("status") == "complete" for row in jobs.values())
    manifest["project_contract_match_count"] = sum(
        int(row.get("keyword_match_count", 0)) for row in jobs.values()
    )
    manifest["source_policy_note"] = (
        "NSE's published data-sharing policy classifies voluminous corporate data above 2 GB as chargeable. "
        "This archive enforces the caller's byte cap and does not fetch announcement attachments."
    )
    manifest_path.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({k: v for k, v in manifest.items() if k != "jobs"}, indent=2))


if __name__ == "__main__":
    main()
