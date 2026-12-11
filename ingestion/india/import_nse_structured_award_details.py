#!/usr/bin/env python3
"""Download and normalize NSE structured order/contract XBRL disclosures."""

from __future__ import annotations

import argparse
import csv
import datetime as dt
import gzip
import hashlib
import json
import re
import time
import xml.etree.ElementTree as ET
from pathlib import Path
from typing import Any
from urllib.parse import urlparse

import requests


PAGE = "https://www.nseindia.com/companies-listing/corporate-filings-announcements-xbrl"
UA = "ERS-public-filing-archive/0.1 (local economic simulation; NSE structured public disclosures)"
MAX_DOCUMENT_BYTES = 16 * 1024 * 1024
SUMMARY_FIELDS = [
    "symbol", "company_name", "isin", "event_type", "announcement_type",
    "event_occurrence_date", "date_reported", "date_awarded", "counterparty",
    "counterparty_is_listed_entity", "counterparty_listed_entity_group_name",
    "counterparty_listed_entity_group_isin", "counterparty_listed_entity_group_symbol",
    "counterparty_country", "domestic_or_international", "ordinary_course",
    "contract_value_reported", "contract_value_unit", "contract_value_rupees_reported",
    "contract_value_rupees", "contract_value_normalization_basis",
    "nature_of_contract", "execution_period", "broad_consideration",
    "related_party", "source_xbrl_url", "source_ixbrl_url", "source_archive_file",
]


def load_manifest(path: Path) -> dict[str, Any]:
    return json.loads(path.read_text()) if path.exists() else {"jobs": {}, "source_bytes": 0}


def nse_session() -> requests.Session:
    session = requests.Session()
    session.headers.update({
        "User-Agent": UA, "Accept": "application/xml, text/plain, */*",
        "Accept-Language": "en-US,en;q=0.9", "Referer": PAGE,
    })
    last_error = None
    for attempt in range(5):
        try:
            response = session.get(PAGE, timeout=(15, 90))
            response.raise_for_status()
            session.headers["Referer"] = response.url
            return session
        except Exception as error:
            last_error = error
            time.sleep(min(2**attempt, 16))
    raise RuntimeError(f"could not open the NSE structured-announcement page: {last_error}")


def load_candidates(root: Path) -> dict[str, dict[str, Any]]:
    output: dict[str, dict[str, Any]] = {}
    for path in (root / "structured-awards").glob("*.jsonl.gz"):
        try:
            with gzip.open(path, "rt", encoding="utf-8") as stream:
                for line in stream:
                    wrapper = json.loads(line)
                    record = wrapper.get("source_record") or {}
                    url = str(record.get("xbrl") or "")
                    if urlparse(url).netloc != "nsearchives.nseindia.in" or not url.lower().endswith(".xml"):
                        continue
                    output.setdefault(url, {"record": record, "archive_file": str(path)})
        except (OSError, json.JSONDecodeError):
            continue
    return output


def download(session: requests.Session, url: str, remaining: int) -> tuple[bytes | None, int, str | None]:
    if remaining <= 0:
        return None, 0, "source-size-budget"
    last_error = None
    for attempt in range(5):
        try:
            with session.get(url, stream=True, timeout=(15, 90)) as response:
                if response.status_code in {403, 404, 410}:
                    return None, 0, f"HTTP {response.status_code}"
                response.raise_for_status()
                length = response.headers.get("Content-Length")
                declared = int(length) if length and length.isdigit() else None
                if declared == 0:
                    return None, 0, "empty-document"
                if declared and (declared > remaining or declared > MAX_DOCUMENT_BYTES):
                    return None, 0, "source-size-budget" if declared > remaining else "document-too-large"
                wire = bytearray()
                for chunk in response.raw.stream(64 * 1024, decode_content=False):
                    if chunk:
                        wire.extend(chunk)
                        if len(wire) > remaining or len(wire) > MAX_DOCUMENT_BYTES:
                            return None, min(len(wire), remaining), "source-size-budget"
                source_size = declared if declared is not None else len(wire)
                if not wire:
                    return None, source_size, "empty-document"
                content = gzip.decompress(wire) if response.headers.get("Content-Encoding", "").lower() == "gzip" else bytes(wire)
                if not content.strip():
                    return None, source_size, "empty-document"
                return content, source_size, None
        except Exception as error:
            last_error = error
            time.sleep(min(2**attempt, 16))
    return None, 0, f"{type(last_error).__name__}: {last_error}"


def facts_from_xml(content: bytes) -> list[dict[str, Any]]:
    root = ET.fromstring(content)
    facts = []
    for element in list(root):
        text = " ".join("".join(element.itertext()).split())
        if not text:
            continue
        facts.append({
            "concept": element.tag.rsplit("}", 1)[-1],
            "value": text,
            "context_id": element.get("contextRef", ""),
            "unit": element.get("unitRef", ""),
            "decimals": element.get("decimals", ""),
        })
    return facts


def last_value(facts: list[dict[str, Any]], concept: str) -> str:
    return next((str(row["value"]) for row in reversed(facts) if row["concept"] == concept), "")


RUPEE_AMOUNT_RE = re.compile(
    r"(?:₹|\bINR\b|\bRs\.?)\s*\(?\s*"
    r"(\d[\d,]*(?:\.\d+)?)\s*\)?\s*"
    r"(crores?|cr\.?\b|lakhs?|lacs?|lakh\b|millions?|mn\b|billions?|bn\b)?",
    re.IGNORECASE,
)


def rupee_amount_candidates(text: str) -> list[tuple[float, float, int]]:
    """Return (rupees, unscaled number, scale) for explicit INR/Rs/₹ mentions."""
    output = []
    for match in RUPEE_AMOUNT_RE.finditer(text or ""):
        try:
            number = float(match.group(1).replace(",", ""))
        except ValueError:
            continue
        unit = (match.group(2) or "").lower().rstrip(".")
        scale = 1
        if unit.startswith("crore") or unit == "cr":
            scale = 10_000_000
        elif unit.startswith(("lakh", "lac")):
            scale = 100_000
        elif unit.startswith("million") or unit == "mn":
            scale = 1_000_000
        elif unit.startswith("billion") or unit == "bn":
            scale = 1_000_000_000
        amount = number * scale
        if 0 < amount < 1.0e16:
            output.append((amount, number, scale))
    return output


def normalized_contract_amount(
    text: str, reported_rupees: float | None
) -> tuple[float | None, str]:
    candidates = rupee_amount_candidates(text)
    if not candidates:
        return None, (
            "raw_xbrl_value_preserved_scale_not_explicit_in_broad_consideration"
            if reported_rupees is not None
            else "no_explicit_rupee_amount_in_broad_consideration"
        )

    if reported_rupees is not None and reported_rupees > 0:
        matches = [
            amount for amount, _, _ in candidates
            if abs(amount - reported_rupees) <= max(1.0, reported_rupees * 0.03)
        ]
        if len(matches) == 1:
            return matches[0], "broad_consideration_amount_reconciles_to_xbrl_rupees"
        if len(matches) > 1:
            return None, "multiple_broad_amounts_reconcile_to_xbrl_value"

        scale_adjusted = [
            amount for amount, _, _ in candidates
            if abs(reported_rupees / amount - 10_000_000.0) < 10_000.0
        ]
        if len(scale_adjusted) == 1:
            return scale_adjusted[0], "broad_consideration_reconciles_after_xbrl_scale_error"

        # A common filing typo appends "crores" to a number already expressed
        # in rupees. If the XBRL fact equals that bare number, the two sources
        # conflict by exactly the crore multiplier, so do not choose either.
        if any(
            scale > 1 and abs(number - reported_rupees) <= max(1.0, reported_rupees * 0.0001)
            for _, number, scale in candidates
        ):
            return None, "narrative_scale_conflicts_with_xbrl_value"
        return None, "narrative_amount_does_not_reconcile_to_xbrl_value"

    if len(candidates) == 1:
        return candidates[0][0], "explicit_broad_consideration_rupee_amount_without_xbrl_amount"
    return None, "multiple_broad_amounts_without_unambiguous_total"


def summary(record: dict[str, Any], facts: list[dict[str, Any]], source_url: str, archive_file: str) -> dict[str, Any]:
    amount = last_value(facts, "AmountOfTheOrdersOrContracts")
    amount_unit = next((row["unit"] for row in reversed(facts) if row["concept"] == "AmountOfTheOrdersOrContracts"), "")
    reported_amount_rupees = None
    try:
        parsed = float(amount.replace(",", ""))
        if amount_unit.upper() == "INR":
            reported_amount_rupees = parsed
    except ValueError:
        pass
    broad = (
        last_value(facts, "BroadConsiderationForTheOrdersOrContracts")
        or last_value(facts, "BroadCommercialConsiderationOrSizeOfTheOrdersOrContracts")
    )
    normalized_amount_rupees, normalization_basis = normalized_contract_amount(
        broad, reported_amount_rupees
    )
    return {
        "symbol": last_value(facts, "NSESymbol") or record.get("symbol", ""),
        "company_name": last_value(facts, "NameOfTheCompany") or record.get("companyName", ""),
        "isin": last_value(facts, "ISIN"),
        "event_type": last_value(facts, "TypeOfEvent") or record.get("eventType", ""),
        "announcement_type": last_value(facts, "TypeOfAnnouncement") or record.get("typeOfAnn", ""),
        "event_occurrence_date": last_value(facts, "DateOfOccurrenceOfEvent"),
        "date_reported": last_value(facts, "DateOfReport") or record.get("broadcastDateTime", ""),
        "date_awarded": (
            last_value(facts, "DateOfBaggingOrReceivingOfOrdersOrContracts")
            or last_value(facts, "DateOfAwardOfOrdersOrContracts")
        ),
        "counterparty": (
            last_value(facts, "NameOfTheEntityAwardingTheOrdersOrContracts")
            or last_value(facts, "NameOfTheEntityToWhichOrdersOrContractsIsAwarded")
        ),
        "counterparty_is_listed_entity": last_value(facts, "WhetherTheCounterpartyIsIndianListedEntity"),
        "counterparty_listed_entity_group_name": last_value(facts, "NameOfTheListedEntityOfCounterpartyGroup"),
        "counterparty_listed_entity_group_isin": last_value(facts, "ISINOfTheListedEntityOfCounterpartyGroup"),
        "counterparty_listed_entity_group_symbol": last_value(facts, "NSESymbolOfTheListedEntityOfCounterpartyGroup"),
        "counterparty_country": last_value(facts, "NameOfTheCountryInWhichCounterpartyIsExists"),
        "domestic_or_international": last_value(facts, "WhetherOrdersOrContractsIsAwardedByDomesticOrInternationalEntity"),
        "ordinary_course": last_value(facts, "WhetherTheOrdersOrContractsIsOrdinaryCourseOfBusiness"),
        "contract_value_reported": amount,
        "contract_value_unit": amount_unit,
        "contract_value_rupees_reported": reported_amount_rupees,
        "contract_value_rupees": normalized_amount_rupees,
        "contract_value_normalization_basis": normalization_basis,
        "nature_of_contract": (
            last_value(facts, "NatureOfOrdersOrContracts")
            or last_value(facts, "SignificantTermsAndConditionsOfOrdersOrContractsIsAwarded")
        ),
        "execution_period": (
            last_value(facts, "TimePeriodByWhichTheOrdersOrContractsIsToBeExecuted")
            or last_value(facts, "TimePeriodToWhichOrdersOrContractsIsAssociated")
        ),
        "broad_consideration": broad,
        "related_party": last_value(facts, "WhetherTheAgreementWouldFallWithinRelatedPartyTransactions"),
        "source_xbrl_url": source_url,
        "source_ixbrl_url": record.get("ixbrl", ""),
        "source_archive_file": archive_file,
        "all_reported_facts": facts,
        "taxonomy_fact_count": len(facts),
    }


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--root", type=Path, default=Path("data/normalized/nse-history"))
    parser.add_argument("--max-total-source-bytes", type=int, default=800_000_000)
    parser.add_argument("--delay-seconds", type=float, default=0.05)
    args = parser.parse_args()
    root = args.root
    manifest_path = root / "nse-company-history-manifest.json"
    manifest = load_manifest(manifest_path)
    award_jobs = manifest.setdefault("award_documents", {})
    source_bytes = int(manifest.get("source_bytes", 0))
    candidates = load_candidates(root)
    session = nse_session()
    summaries: list[dict[str, Any]] = []
    failures = manifest.setdefault("award_document_failures", [])
    for number, (url, meta) in enumerate(candidates.items(), start=1):
        job = award_jobs.get(url, {})
        if job.get("status") in {"complete", "parse_error"} or (
            job.get("status") == "error"
            and str(job.get("error", "")).startswith(("HTTP 403", "HTTP 404", "HTTP 410", "empty-document"))
        ):
            continue
        remaining = args.max_total_source_bytes - source_bytes
        content, size, error = download(session, url, remaining)
        source_bytes += size
        if error:
            award_jobs[url] = {"status": "budget_stopped" if error == "source-size-budget" else "error", "error": error}
            manifest["source_bytes"] = source_bytes
            manifest_path.write_text(json.dumps(manifest, indent=2) + "\n")
            if error == "source-size-budget":
                manifest["stopped_at_award_document"] = url
                break
            failures.append({"url": url, "error": error})
            continue
        try:
            record_facts = facts_from_xml(content or b"")
        except Exception as parse_error:
            award_jobs[url] = {
                "status": "parse_error", "error": f"{type(parse_error).__name__}: {parse_error}",
                "source_bytes": size,
            }
            failures.append({"url": url, "error": award_jobs[url]["error"]})
            manifest["source_bytes"] = source_bytes
            if number % 100 == 0:
                manifest_path.write_text(json.dumps(manifest, indent=2) + "\n")
            continue
        event = summary(meta["record"], record_facts, url, meta["archive_file"])
        path = Path("structured-awards") / "details" / f"{event['symbol'] or 'UNKNOWN'}-{meta['record'].get('appId','event')}-{hashlib.sha1(url.encode()).hexdigest()[:10]}.jsonl.gz"
        destination = root / path
        destination.parent.mkdir(parents=True, exist_ok=True)
        raw = (json.dumps(event, ensure_ascii=False, separators=(",", ":")) + "\n").encode("utf-8")
        with destination.open("wb") as target:
            with gzip.GzipFile(fileobj=target, mode="wb", mtime=0, compresslevel=6) as stream:
                stream.write(raw)
        summaries.append(event)
        award_jobs[url] = {
            "status": "complete", "symbol": event["symbol"],
            "event_type": event["event_type"], "source_bytes": size,
            "stored_file": str(path), "taxonomy_fact_count": len(record_facts),
            "contract_value_unit": event["contract_value_unit"],
            "contract_value_rupees": event["contract_value_rupees"],
        }
        manifest["source_bytes"] = source_bytes
        if number % 100 == 0:
            manifest_path.write_text(json.dumps(manifest, indent=2) + "\n")
            print(f"structured events {number}/{len(candidates)}; complete={sum(x.get('status') == 'complete' for x in award_jobs.values())}; source={source_bytes/1e6:.1f} MB", flush=True)
        time.sleep(args.delay_seconds)

    # On resume include already-fetched records in the normalized CSV.
    summaries = []
    for job in award_jobs.values():
        if job.get("status") != "complete":
            continue
        path = root / job["stored_file"]
        try:
            with gzip.open(path, "rt", encoding="utf-8") as stream:
                cached = json.loads(stream.readline())
            facts = cached.get("all_reported_facts")
            if isinstance(facts, list):
                cached = summary(
                    cached,
                    facts,
                    cached.get("source_xbrl_url", ""),
                    cached.get("source_archive_file", job["stored_file"]),
                )
                cached["all_reported_facts"] = facts
                cached["taxonomy_fact_count"] = len(facts)
                raw = (json.dumps(cached, ensure_ascii=False, separators=(",", ":")) + "\n").encode("utf-8")
                with path.open("wb") as target:
                    with gzip.GzipFile(fileobj=target, mode="wb", mtime=0, compresslevel=6) as stream:
                        stream.write(raw)
                manifest_job = award_jobs.get(cached.get("source_xbrl_url", ""))
                if manifest_job is not None:
                    manifest_job["contract_value_reported"] = cached["contract_value_reported"]
                    manifest_job["contract_value_rupees_reported"] = cached["contract_value_rupees_reported"]
                    manifest_job["contract_value_rupees"] = cached["contract_value_rupees"]
                    manifest_job["contract_value_normalization_basis"] = cached["contract_value_normalization_basis"]
            summaries.append(cached)
        except (OSError, json.JSONDecodeError):
            continue
    csv_path = root / "india-listed-structured-contract-disclosures.csv"
    with csv_path.open("w", encoding="utf-8", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=SUMMARY_FIELDS, extrasaction="ignore")
        writer.writeheader()
        for event in summaries:
            writer.writerow(event)
    manifest["source_bytes"] = source_bytes
    manifest["structured_award_candidate_count"] = len(candidates)
    manifest["structured_award_documents_complete"] = sum(x.get("status") == "complete" for x in award_jobs.values())
    manifest["structured_award_disclosures_csv"] = str(csv_path)
    manifest["source_bytes_limit"] = args.max_total_source_bytes
    manifest_path.write_text(json.dumps(manifest, indent=2) + "\n")
    print(json.dumps({k: v for k, v in manifest.items() if k not in {"jobs", "award_documents", "document_failures", "award_document_failures"}}, indent=2))


if __name__ == "__main__":
    main()
