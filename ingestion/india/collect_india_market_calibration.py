#!/usr/bin/env python3
"""Collect a bounded, source-linked four-year India market calibration panel.

Exchange inputs are the public NSE Indices and BSE history pages. Daily global
market inputs are FRED graph CSV downloads. RBI repo changes are transcribed
from its published rate table and linked MPC releases. This is a research
snapshot; it deliberately does not bulk-download chargeable security archives
or retain raw global news corpora. See docs/india-market-calibration.md.
"""

from __future__ import annotations

import argparse
import csv
import datetime as dt
import email.utils
import html
import http.cookiejar
import io
import json
import math
import posixpath
import re
import subprocess
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
import zipfile
from bisect import bisect_right
from xml.etree import ElementTree
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path
from typing import Any


START = dt.date(2022, 12, 11)
END = dt.date(2026, 12, 11)
FRED_DOWNLOAD_START = (START.replace(day=1) - dt.timedelta(days=62)).replace(day=1)
CAP_BYTES = 10_000_000_000
DATASET_NAME = "india-market-calibration-2022-12-11_2026-12-11"
NIFTY_PAGE = "https://www.niftyindices.com/reports/historical-data"
NIFTY_API = "https://www.niftyindices.com/BackPage/"
BSE_PAGE = "https://www.bseindia.com/indices/IndexArchiveData.html"
BSE_API = "https://api.bseindia.com/BseIndiaAPI/api/ProduceCSVForDate/w"
FRED_BASE = "https://fred.stlouisfed.org/graph/fredgraph.csv"
WORLD_BANK_COMMODITY_PAGE = "https://www.worldbank.org/en/research/commodity-markets"
RBI_RATE_HISTORY = "https://www.rbi.org.in/ScriptS/PublicationsView.aspx?id=23865"

# Point-in-time release history is used for policy rates, which do not have a
# FRED real-time vintage problem. The 2026 changes are supplemented from the
# individual official RBI resolutions because the latest Table 40 snapshot
# ends in 2025. The earlier events are also cross-checkable against Table 40.
REPO_CHANGES = [
    {"date": "2022-12-07", "new_rate_pct": 6.25, "change_bps": 35, "source_url": RBI_RATE_HISTORY, "source_record_id": "RBI_TABLE40_REPO_2022-12-07"},
    {"date": "2023-02-08", "new_rate_pct": 6.50, "change_bps": 25, "source_url": RBI_RATE_HISTORY, "source_record_id": "RBI_TABLE40_REPO_2023-02-08"},
    {"date": "2025-02-07", "new_rate_pct": 6.25, "change_bps": -25, "source_url": RBI_RATE_HISTORY, "source_record_id": "RBI_TABLE40_REPO_2025-02-07"},
    {"date": "2025-04-09", "new_rate_pct": 6.00, "change_bps": -25, "source_url": RBI_RATE_HISTORY, "source_record_id": "RBI_TABLE40_REPO_2025-04-09"},
    {"date": "2025-06-06", "new_rate_pct": 5.50, "change_bps": -50, "source_url": RBI_RATE_HISTORY, "source_record_id": "RBI_TABLE40_REPO_2025-06-06"},
    {"date": "2025-12-05", "new_rate_pct": 5.25, "change_bps": -25, "source_url": RBI_RATE_HISTORY, "source_record_id": "RBI_TABLE40_REPO_2025-12-05"},
    {"date": "2026-10-07", "new_rate_pct": 5.50, "change_bps": 25, "source_url": "https://www.rbi.org.in/Scripts/BS_PressReleaseDisplay.aspx?prid=63839", "source_record_id": "RBI_MPC_REPO_2026-10-07"},
    {"date": "2026-12-04", "new_rate_pct": 6.00, "change_bps": 50, "source_url": "https://www.rbi.org.in/Scripts/BS_PressReleaseDisplay.aspx?prid=64116", "source_record_id": "RBI_MPC_REPO_2026-12-04"},
]

NIFTY_INDEXES = [
    "NIFTY 50",
    "NIFTY BANK",
    "NIFTY FINANCIAL SERVICES",
    "NIFTY IT",
    "NIFTY AUTO",
    "NIFTY FMCG",
    "NIFTY PHARMA",
    "NIFTY METAL",
    "NIFTY 500",
    "NIFTY MIDCAP 150",
    "NIFTY SMALLCAP 250",
]

# FRED market and macro series. The Indian 10-year yield and CPI series are
# downloaded for reference only because this keyless CSV route does not supply
# point-in-time vintages and release timestamps.
FRED_SERIES = [
    "SP500",
    "VIXCLS",
    "DGS10",
    "DGS2",
    "DCOILBRENTEU",
    "DCOILWTICO",
    "DEXINUS",
    "DTWEXBGS",
    "BAMLH0A0HYM2",
    "INDIRLTLT01STM",
    "INDCPALTT01IXNBM",
    "NBINBIS",
    "NIKKEI225",
    "NASDAQCOM",
]

# The weekly high-yield spread is retained in raw form but excluded from the
# fit because its history leaves too many sessions without a complete value.
FRED_LAG_DAYS = {"BAMLH0A0HYM2": 7}

FRED_FEATURES = {
    "SP500": ("global.sp500_return_pct", "percent_return", "return_pct"),
    "NASDAQCOM": ("global.nasdaq_composite_return_pct", "percent_return", "return_pct"),
    "NIKKEI225": ("global.nikkei_return_pct", "percent_return", "return_pct_same_session"),
    "VIXCLS": ("global.vix_level", "index_points", "level"),
    "DGS10": ("global.us10y_change_bps", "basis_points", "change_bps"),
    "DGS2": ("global.us2y_change_bps", "basis_points", "change_bps"),
    "DCOILBRENTEU": ("global.brent_return_pct", "percent_return", "return_pct"),
    "DCOILWTICO": ("global.wti_return_pct", "percent_return", "return_pct"),
    "DEXINUS": ("macro.inr_per_usd_return_pct", "percent_return", "return_pct"),
    "DTWEXBGS": ("global.usd_broad_return_pct", "percent_return", "return_pct"),
}
FRED_MONTHLY_FEATURES = {
    "NBINBIS": "macro.inr_neer_return_pct",
}

# Monthly World Bank Pink Sheet values. Daily Indian commodity futures are
# available from MCX under its data-feed terms; the public workbook provides a
# compact, long-history cross-commodity panel suitable for lagged macro inputs.
WORLD_BANK_PRICE_COLUMNS = {
    "C": ("Crude oil, Brent", "usd_per_barrel"),
    "E": ("Crude oil, WTI", "usd_per_barrel"),
    "F": ("Coal, Australian", "usd_per_metric_ton"),
    "I": ("Natural gas, Europe", "usd_per_mmbtu"),
    "W": ("Palm oil", "usd_per_metric_ton"),
    "AK": ("Wheat, US SRW", "usd_per_metric_ton"),
    "BK": ("Aluminum", "usd_per_metric_ton"),
    "BL": ("Iron ore, cfr spot", "usd_per_dmtu"),
    "BM": ("Copper", "usd_per_metric_ton"),
    "BP": ("Nickel", "usd_per_metric_ton"),
    "BR": ("Gold", "usd_per_troy_oz"),
    "BS": ("Platinum", "usd_per_troy_oz"),
    "BT": ("Silver", "usd_per_troy_oz"),
}
WORLD_BANK_INDEX_COLUMNS = {
    "B": ("Total Index", "index_2010_100"),
    "C": ("Energy", "index_2010_100"),
    "D": ("Non-energy", "index_2010_100"),
    "E": ("Agriculture", "index_2010_100"),
    "G": ("Food", "index_2010_100"),
    "O": ("Metals & Minerals", "index_2010_100"),
    "P": ("Base Metals ex Iron Ore", "index_2010_100"),
    "Q": ("Precious Metals", "index_2010_100"),
}
WORLD_BANK_FITTED_SERIES = {
    "Gold": "commodity.gold_usd_return_pct",
    "Energy": "commodity.world_bank_energy_index_return_pct",
    "Metals & Minerals": "commodity.world_bank_metals_minerals_index_return_pct",
    "Agriculture": "commodity.world_bank_agriculture_index_return_pct",
}


class BudgetExceeded(RuntimeError):
    pass


def total_file_bytes(root: Path) -> int:
    if not root.exists():
        return 0
    return sum(path.stat().st_size for path in root.rglob("*") if path.is_file())


def write_capped(root: Path, path: Path, body: bytes) -> None:
    existing_size = path.stat().st_size if path.exists() else 0
    projected = total_file_bytes(root) - existing_size + len(body)
    if projected > CAP_BYTES:
        raise BudgetExceeded(f"retaining {len(body)} bytes would exceed the {CAP_BYTES:,}-byte dataset cap")
    path.parent.mkdir(parents=True, exist_ok=True)
    temporary = path.with_suffix(path.suffix + ".part")
    temporary.write_bytes(body)
    temporary.replace(path)


def request_bytes(url: str, data: bytes | None = None, headers: dict[str, str] | None = None, timeout: int = 60) -> bytes:
    request_headers = {"User-Agent": "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/130.0.0.0 Safari/537.36"}
    request_headers.update(headers or {})
    request = urllib.request.Request(url, data=data, headers=request_headers)
    with urllib.request.urlopen(request, timeout=timeout) as response:
        chunks: list[bytes] = []
        byte_count = 0
        while True:
            chunk = response.read(1024 * 1024)
            if not chunk:
                break
            byte_count += len(chunk)
            if byte_count > CAP_BYTES:
                raise BudgetExceeded(f"source response is over the {CAP_BYTES:,}-byte per-dataset limit")
            chunks.append(chunk)
        return b"".join(chunks)


def curl_bytes(url: str, timeout: int = 90) -> bytes:
    """Use curl for FRED: urllib's TLS connection stalls on this host."""
    result = subprocess.run(
        ["curl", "--fail", "--silent", "--show-error", "--location", "--max-time", str(timeout), url],
        check=False,
        capture_output=True,
        timeout=timeout + 5,
    )
    if result.returncode:
        detail = result.stderr.decode("utf-8", "replace").strip()
        raise RuntimeError(f"curl exited {result.returncode}: {detail}")
    if len(result.stdout) > CAP_BYTES:
        raise BudgetExceeded(f"source response is over the {CAP_BYTES:,}-byte per-dataset limit")
    return result.stdout


def session_opener() -> urllib.request.OpenerDirector:
    cookies = http.cookiejar.CookieJar()
    return urllib.request.build_opener(urllib.request.HTTPCookieProcessor(cookies))


def request_with_opener(
    opener: urllib.request.OpenerDirector,
    url: str,
    data: bytes | None = None,
    headers: dict[str, str] | None = None,
    timeout: int = 60,
) -> bytes:
    request_headers = {"User-Agent": "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/130.0 Safari/537.36"}
    request_headers.update(headers or {})
    request = urllib.request.Request(url, data=data, headers=request_headers)
    with opener.open(request, timeout=timeout) as response:
        return response.read(CAP_BYTES + 1)


def get_nifty_data(opener: urllib.request.OpenerDirector, index: str, endpoint: str) -> bytes:
    information = "{'name':'" + index + "','startDate':'11-Dec-2022','endDate':'11-Dec-2026','indexName':'" + index + "'}"
    body = json.dumps({"cinfo": information}).encode("utf-8")
    return request_with_opener(
        opener,
        NIFTY_API + endpoint,
        data=body,
        headers={
            "Content-Type": "application/json; charset=utf-8",
            "X-Requested-With": "XMLHttpRequest",
            "Origin": "https://www.niftyindices.com",
            "Referer": NIFTY_PAGE,
        },
    )


def date_from_nifty(raw: str) -> dt.date:
    return dt.datetime.strptime(raw.strip(), "%d %b %Y").date()


def parse_nifty_price(rows: list[dict[str, str]], symbol: str, endpoint: str) -> list[dict[str, str]]:
    output = []
    for row in rows:
        day = date_from_nifty(row["HistoricalDate"])
        if START <= day <= END:
            output.append({
                "date": day.isoformat(),
                "index_symbol": symbol,
                "open": row.get("OPEN", ""),
                "high": row.get("HIGH", ""),
                "low": row.get("LOW", ""),
                "close": row.get("CLOSE", ""),
                "source_record_id": f"NIFTYINDICES:{symbol}:{day.isoformat()}",
                "source_url": NIFTY_PAGE,
            })
    return output


def parse_nifty_tri(rows: list[dict[str, str]], symbol: str) -> list[dict[str, str]]:
    output = []
    for row in rows:
        day = date_from_nifty(row["Date"])
        value = row.get("TotalReturnsIndex", "").strip()
        if START <= day <= END and value not in ("", "-"):
            output.append({
                "date": day.isoformat(),
                "index_symbol": symbol,
                "total_return_close": value,
                "source_record_id": f"NIFTYINDICES_TRI:{symbol}:{day.isoformat()}",
                "source_url": NIFTY_PAGE,
            })
    return output


def bse_data() -> bytes:
    opener = session_opener()
    request_with_opener(
        opener,
        BSE_PAGE,
        headers={"Accept": "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8"},
        timeout=35,
    )
    url = BSE_API + "?" + urllib.parse.urlencode({
        "strIndex": "SENSEX",
        "dtFromDate": "11/12/2022",
        "dtToDate": "11/12/2026",
        "period": "D",
    })
    return request_with_opener(
        opener,
        url,
        headers={
            "Accept": "application/json, text/plain, */*",
            "Referer": BSE_PAGE,
            "Origin": "https://www.bseindia.com",
        },
    )


def parse_bse_csv(raw: bytes) -> list[dict[str, str]]:
    text = raw.decode("utf-8-sig")
    reader = csv.DictReader(text.splitlines())
    output = []
    for row in reader:
        day = dt.datetime.strptime(row["Date"].strip(), "%d-%B-%Y").date()
        if START <= day <= END:
            output.append({
                "date": day.isoformat(),
                "index_symbol": "SENSEX",
                "open": row.get("Open", ""),
                "high": row.get("High", ""),
                "low": row.get("Low", ""),
                "close": row.get("Close", ""),
                "source_record_id": f"BSE:SENSEX:{day.isoformat()}",
                "source_url": BSE_PAGE,
            })
    return output


def fred_url(series_id: str) -> str:
    return FRED_BASE + "?" + urllib.parse.urlencode({
        "id": series_id,
        "cosd": FRED_DOWNLOAD_START.isoformat(),
        "coed": END.isoformat(),
    })


def parse_fred(raw: bytes, series_id: str) -> list[tuple[dt.date, float]]:
    rows = csv.DictReader(raw.decode("utf-8-sig").splitlines())
    values = []
    for row in rows:
        value = row.get(series_id, "").strip()
        if not value or value in (".", "NA", "N/A"):
            continue
        try:
            number = float(value)
        except ValueError:
            continue
        if math.isfinite(number):
            day = dt.date.fromisoformat(row["observation_date"][:10])
            values.append((day, number))
    return values


def excel_column(cell_reference: str) -> str:
    return re.match(r"[A-Z]+", cell_reference).group(0)


def parse_world_bank_workbook(raw: bytes) -> tuple[dict[str, list[tuple[dt.date, float]]], str]:
    """Read the small, public Pink Sheet workbook without third-party packages."""
    namespace = {"m": "http://schemas.openxmlformats.org/spreadsheetml/2006/main",
                 "r": "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
                 "pr": "http://schemas.openxmlformats.org/package/2006/relationships"}
    with zipfile.ZipFile(io.BytesIO(raw)) as workbook:
        shared: list[str] = []
        if "xl/sharedStrings.xml" in workbook.namelist():
            strings_root = ElementTree.fromstring(workbook.read("xl/sharedStrings.xml"))
            shared = [
                "".join(text.text or "" for text in item.findall(".//m:t", namespace))
                for item in strings_root.findall("m:si", namespace)
            ]

        relationships_root = ElementTree.fromstring(workbook.read("xl/_rels/workbook.xml.rels"))
        relationships = {
            relation.attrib["Id"]: posixpath.normpath(
                "xl/" + relation.attrib["Target"].lstrip("/")
                if not relation.attrib["Target"].startswith("/" )
                else relation.attrib["Target"].lstrip("/")
            )
            for relation in relationships_root.findall("pr:Relationship", namespace)
        }
        workbook_root = ElementTree.fromstring(workbook.read("xl/workbook.xml"))
        sheet_paths = {
            sheet.attrib["name"]: relationships[sheet.attrib[f"{{{namespace['r']}}}id"]]
            for sheet in workbook_root.findall("m:sheets/m:sheet", namespace)
        }

        def rows_for(sheet_name: str) -> list[dict[str, str]]:
            sheet_root = ElementTree.fromstring(workbook.read(sheet_paths[sheet_name]))
            result = []
            for row in sheet_root.findall(".//m:sheetData/m:row", namespace):
                values: dict[str, str] = {}
                for cell in row.findall("m:c", namespace):
                    value_node = cell.find("m:v", namespace)
                    value = ""
                    if value_node is not None and value_node.text is not None:
                        value = value_node.text
                        if cell.attrib.get("t") == "s":
                            value = shared[int(value)]
                    elif cell.attrib.get("t") == "inlineStr":
                        value = "".join(node.text or "" for node in cell.findall(".//m:t", namespace))
                    values[excel_column(cell.attrib["r"])] = value
                result.append(values)
            return result

        price_rows = rows_for("Monthly Prices")
        index_rows = rows_for("Monthly Indices")

    updated_label = next(
        (row.get("A", "") for row in price_rows[:5] if row.get("A", "").startswith("Updated on ")),
        "",
    )
    series: dict[str, list[tuple[dt.date, float]]] = {}

    def collect(rows: list[dict[str, str]], columns: dict[str, tuple[str, str]], first_data_row: int) -> None:
        for column, (name, _unit) in columns.items():
            values: list[tuple[dt.date, float]] = []
            for row in rows[first_data_row - 1:]:
                period = row.get("A", "")
                match = re.fullmatch(r"(\d{4})M(\d{2})", period)
                raw_value = row.get(column, "").strip()
                if not match or not raw_value or raw_value in ("…", "..."):
                    continue
                try:
                    value = float(raw_value)
                except ValueError:
                    continue
                if math.isfinite(value):
                    values.append((dt.date(int(match.group(1)), int(match.group(2)), 1), value))
            series[name] = values

    collect(price_rows, WORLD_BANK_PRICE_COLUMNS, 7)
    collect(index_rows, WORLD_BANK_INDEX_COLUMNS, 10)
    return series, updated_label


def discover_world_bank_workbook_url() -> str:
    page = curl_bytes(WORLD_BANK_COMMODITY_PAGE, timeout=60).decode("utf-8", "replace")
    matches = re.findall(
        r"https://thedocs\.worldbank\.org/en/doc/[^\"\s]+/related/CMO-Historical-Data-Monthly\.xlsx",
        page,
    )
    if not matches:
        raise RuntimeError("could not find the current monthly Pink Sheet workbook link on the World Bank page")
    return matches[-1].replace("&amp;", "&")


def collect_world_bank_commodities(
    output: Path,
) -> tuple[dict[str, list[tuple[dt.date, float]]], str, str, str | None]:
    try:
        workbook_url = discover_world_bank_workbook_url()
        raw_path = output / "raw" / "world-bank" / "CMO-Historical-Data-Monthly.xlsx"
        raw = curl_bytes(workbook_url, timeout=90)
        if not raw.startswith(b"PK\x03\x04"):
            raise RuntimeError(f"unexpected monthly workbook response: {raw[:80]!r}")
        write_capped(output, raw_path, raw)
        series, updated_label = parse_world_bank_workbook(raw)
        return series, workbook_url, updated_label, None
    except Exception as error:
        return {}, "", "", f"{type(error).__name__}: {error}"


def world_bank_monthly_returns(
    values: list[tuple[dt.date, float]],
) -> list[tuple[dt.date, dt.date, float]]:
    """Return (source month, conservative availability date, percent change)."""
    returns = []
    for (previous_month, previous_value), (source_month, value) in zip(values, values[1:]):
        month_gap = (source_month.year - previous_month.year) * 12 + source_month.month - previous_month.month
        if month_gap != 1 or previous_value == 0:
            continue
        # The monthly workbook is typically released early the following month.
        # Wait an additional month to avoid assuming an exact historic release day.
        availability_month = source_month.month + 2
        availability_year = source_month.year + (availability_month - 1) // 12
        availability_month = (availability_month - 1) % 12 + 1
        available_on = dt.date(availability_year, availability_month, 1)
        returns.append((source_month, available_on, (value / previous_value - 1.0) * 100.0))
    return returns


def collect_fred(output: Path) -> tuple[dict[str, list[tuple[dt.date, float]]], dict[str, str]]:
    output_rows: dict[str, list[tuple[dt.date, float]]] = {}
    errors: dict[str, str] = {}
    def load_one(series: str) -> tuple[str, bytes | None, str | None]:
        try:
            raw_path = output / "raw" / "fred" / f"{series}.csv"
            raw = raw_path.read_bytes() if raw_path.exists() else b""
            if raw.startswith(b"observation_date,"):
                cached_rows = csv.DictReader(raw.decode("utf-8-sig").splitlines())
                first = next(cached_rows, None)
                if first and dt.date.fromisoformat(first["observation_date"][:10]) <= FRED_DOWNLOAD_START:
                    return series, raw, None
            raw = curl_bytes(fred_url(series), timeout=90)
            if not raw.startswith(b"observation_date,"):
                return series, None, f"unexpected FRED response: {raw[:80]!r}"
            return series, raw, None
        except Exception as error:
            return series, None, f"{type(error).__name__}: {error}"

    with ThreadPoolExecutor(max_workers=3) as executor:
        futures = [executor.submit(load_one, series) for series in FRED_SERIES]
        for future in as_completed(futures):
            series, raw, error = future.result()
            if error:
                errors[series] = error
                continue
            assert raw is not None
            write_capped(output, output / "raw" / "fred" / f"{series}.csv", raw)
            output_rows[series] = parse_fred(raw, series)
    return output_rows, errors


def write_csv(path: Path, columns: list[str], rows: list[dict[str, Any]], root: Path) -> None:
    import io

    buffer = io.StringIO(newline="")
    writer = csv.DictWriter(buffer, fieldnames=columns, extrasaction="ignore")
    writer.writeheader()
    writer.writerows(rows)
    write_capped(root, path, buffer.getvalue().encode("utf-8"))


def last_before(
    series: list[tuple[dt.date, float]], day: dt.date, lag_days: int = 0, include_day: bool = False
) -> tuple[int, tuple[dt.date, float]] | None:
    # Histories are sorted once, so a straightforward binary search is used.
    source_date_exclusive = day - dt.timedelta(days=lag_days)
    low, high = 0, len(series)
    while low < high:
        mid = (low + high) // 2
        if series[mid][0] < source_date_exclusive or (include_day and series[mid][0] == source_date_exclusive):
            low = mid + 1
        else:
            high = mid
    if low == 0:
        return None
    index = low - 1
    return index, series[index]


def fred_value(series_id: str, values: list[tuple[dt.date, float]], day: dt.date) -> float | None:
    kind = FRED_FEATURES[series_id][2]
    found = last_before(
        values,
        day,
        FRED_LAG_DAYS.get(series_id, 0),
        include_day=(kind == "return_pct_same_session"),
    )
    if found is None:
        return None
    index, (_source_day, value) = found
    if kind == "level":
        return value
    if index == 0:
        return None
    previous = values[index - 1][1]
    if kind in ("return_pct", "return_pct_same_session"):
        return ((value / previous) - 1.0) * 100.0 if previous else None
    if kind == "change_bps":
        return (value - previous) * 100.0
    return None


def fred_record_id(series_id: str, values: list[tuple[dt.date, float]], day: dt.date) -> str:
    kind = FRED_FEATURES[series_id][2]
    found = last_before(
        values,
        day,
        FRED_LAG_DAYS.get(series_id, 0),
        include_day=(kind == "return_pct_same_session"),
    )
    if found is None:
        return ""
    index, (source_day, _value) = found
    if kind == "level" or index == 0:
        return f"FRED:{series_id}:{source_day.isoformat()}"
    previous_day = values[index - 1][0]
    return f"FRED:{series_id}:{previous_day.isoformat()}:{source_day.isoformat()}"


def build_repo_features(sessions: list[dt.date]) -> dict[dt.date, dict[str, Any]]:
    changes = sorted(REPO_CHANGES, key=lambda row: row["date"])
    result: dict[dt.date, dict[str, Any]] = {}
    first_day = sessions[0] if sessions else END
    eligible = [row for row in changes if dt.date.fromisoformat(row["date"]) <= first_day]
    current: dict[str, Any] | None = eligible[-1] if eligible else None
    change_by_day = {dt.date.fromisoformat(row["date"]): row for row in changes}
    for day in sessions:
        event = change_by_day.get(day)
        if event:
            current = event
        if current is None:
            continue
        change_bps = int(event["change_bps"]) if event else 0
        availability = dt.datetime.combine(
            dt.date.fromisoformat(current["date"]), dt.time(4, 30), tzinfo=dt.timezone.utc
        ).isoformat()
        event_source = event or current
        result[day] = {
            "rate": float(current["new_rate_pct"]),
            "change_bps": change_bps,
            "rate_source_id": current["source_record_id"],
            "rate_source_url": current["source_url"],
            "change_source_id": event_source["source_record_id"] if event else f"RBI_REPO_STATE_NO_CHANGE:{current['date']}:{day.isoformat()}",
            "change_source_url": event_source["source_url"],
            "availability": availability,
        }
    return result


def build_feature_rows(
    index_rows: list[dict[str, str]],
    fred_data: dict[str, list[tuple[dt.date, float]]],
    world_bank_data: dict[str, list[tuple[dt.date, float]]],
    world_bank_url: str,
) -> list[dict[str, str]]:
    neer_returns = world_bank_monthly_returns(fred_data.get("NBINBIS", []))
    neer_availability = [item[1] for item in neer_returns]
    commodity_returns = {
        name: world_bank_monthly_returns(world_bank_data.get(name, []))
        for name in WORLD_BANK_FITTED_SERIES
    }
    commodity_availability = {
        name: [item[1] for item in values]
        for name, values in commodity_returns.items()
    }
    sessions_by_index: dict[str, list[dt.date]] = {}
    for row in index_rows:
        sessions_by_index.setdefault(row["index_symbol"], []).append(dt.date.fromisoformat(row["date"]))
    rows: list[dict[str, str]] = []
    for symbol, sessions_raw in sorted(sessions_by_index.items()):
        sessions = sorted(set(sessions_raw))
        repo = build_repo_features(sessions)
        for day in sessions:
            # FRED dates are prior to this Indian session. The daily U.S. close
            # and previous-observation changes are therefore known by the next
            # Indian open. Timestamp marks the conservative availability bound.
            for series_id, (feature_name, unit, _kind) in FRED_FEATURES.items():
                series = fred_data.get(series_id, [])
                value = fred_value(series_id, series, day)
                if value is None:
                    continue
                source_id = fred_record_id(series_id, series, day)
                if series_id == "NIKKEI225":
                    source_date = last_before(series, day, include_day=True)[1][0]
                    availability = dt.datetime.combine(source_date, dt.time(6, 30), tzinfo=dt.timezone.utc).isoformat()
                else:
                    availability = dt.datetime.combine(day, dt.time(3, 45), tzinfo=dt.timezone.utc).isoformat()
                rows.append({
                    "date": day.isoformat(),
                    "index_symbol": symbol,
                    "feature_name": feature_name,
                    "feature_unit": unit,
                    "feature_value": format(value, ".12g"),
                    "observed_at_utc": availability,
                    "vintage_timestamp_utc": availability,
                    "source_record_id": source_id,
                    "source_url": f"https://fred.stlouisfed.org/series/{series_id}",
                })
            # The World Bank prices are monthly nominal USD averages. Use only
            # the latest source month with a conservative two-calendar-month
            # availability delay; do not project the current month backwards.
            for series_name, feature_name in WORLD_BANK_FITTED_SERIES.items():
                returns = commodity_returns[series_name]
                position = bisect_right(commodity_availability[series_name], day) - 1
                if position < 0:
                    continue
                source_month, available_on, value = returns[position]
                availability = dt.datetime.combine(available_on, dt.time(0, 0), tzinfo=dt.timezone.utc).isoformat()
                rows.append({
                    "date": day.isoformat(),
                    "index_symbol": symbol,
                    "feature_name": feature_name,
                    "feature_unit": "percent_return_monthly",
                    "feature_value": format(value, ".12g"),
                    "observed_at_utc": availability,
                    "vintage_timestamp_utc": availability,
                    "source_record_id": f"WORLD_BANK_PINK_SHEET:{series_name}:{source_month.isoformat()}",
                    "source_url": world_bank_url,
                })
            neer_position = bisect_right(neer_availability, day) - 1
            if neer_position >= 0:
                source_month, available_on, value = neer_returns[neer_position]
                availability = dt.datetime.combine(available_on, dt.time(0, 0), tzinfo=dt.timezone.utc).isoformat()
                rows.append({
                    "date": day.isoformat(),
                    "index_symbol": symbol,
                    "feature_name": FRED_MONTHLY_FEATURES["NBINBIS"],
                    "feature_unit": "percent_return_monthly",
                    "feature_value": format(value, ".12g"),
                    "observed_at_utc": availability,
                    "vintage_timestamp_utc": availability,
                    "source_record_id": f"FRED:NBINBIS:{source_month.isoformat()}",
                    "source_url": "https://fred.stlouisfed.org/series/NBINBIS",
                })
            policy = repo.get(day)
            if policy:
                rows.append({
                    "date": day.isoformat(),
                    "index_symbol": symbol,
                    "feature_name": "macro.india.repo_rate_pct",
                    "feature_unit": "percent_rate",
                    "feature_value": format(policy["rate"], ".12g"),
                    "observed_at_utc": policy["availability"],
                    "vintage_timestamp_utc": policy["availability"],
                    "source_record_id": policy["rate_source_id"],
                    "source_url": policy["rate_source_url"],
                })
                rows.append({
                    "date": day.isoformat(),
                    "index_symbol": symbol,
                    "feature_name": "macro.india.repo_change_bps",
                    "feature_unit": "basis_points",
                    "feature_value": format(policy["change_bps"], ".12g"),
                    "observed_at_utc": policy["availability"],
                    "vintage_timestamp_utc": policy["availability"],
                    "source_record_id": policy["change_source_id"],
                    "source_url": policy["change_source_url"],
                })
    return rows


def prepare_repo_event_rows() -> list[dict[str, Any]]:
    rows = []
    for event in REPO_CHANGES:
        rows.append({
            **event,
            "category": "domestic_monetary_policy",
            "event_type": "repo_rate_change",
            "announcement_time_ist": f"{event['date']} 10:00:00+05:30",
            "surprise_bps": "",
            "interpretation": "Observed policy-rate change; no licensed/public consensus expectation supplied, so this is not a policy surprise.",
        })
    return rows


def try_collect_gdelt(output: Path) -> dict[str, Any]:
    """Probe category volume timelines only when GDELT serves the public API.

    The current server egress received HTTP 429 during the initial probe. When
    this option is enabled, the collector retries one category first and stops
    on a rate-limit response rather than hammering the endpoint.
    """
    taxonomy = {
        "monetary_policy": "India AND (RBI OR \"repo rate\" OR \"monetary policy\")",
        "inflation_prices": "India AND (CPI OR inflation OR prices)",
        "fiscal_policy": "India AND (budget OR tax OR \"fiscal policy\")",
        "growth_data": "India AND (GDP OR growth OR employment OR unemployment)",
        "corporate_earnings": "India AND (earnings OR \"quarterly results\" OR profits)",
        "contracts_projects": "India AND (contract OR \"order win\" OR \"project award\")",
        "geopolitics_trade": "India AND (war OR conflict OR sanctions OR tariffs)",
        "energy_commodities": "India AND (crude OR oil OR energy OR commodity)",
        "financial_stress": "India AND (bank OR default OR liquidity OR crisis)",
        "global_risk": "(Federal Reserve OR Fed OR \"global recession\" OR tariffs)",
    }
    status: dict[str, Any] = {
        "source": "GDELT DOC 2.0 TimelineVolRaw",
        "source_url": "https://api.gdeltproject.org/api/v2/doc/doc",
        "period": [START.isoformat(), END.isoformat()],
        "taxonomy": taxonomy,
        "article_level_records": False,
        "status": "not_attempted",
    }
    output_path = output / "raw" / "news" / "gdelt_timeline.json"
    rows: list[dict[str, Any]] = []
    try:
        for category, query in taxonomy.items():
            request_url = "https://api.gdeltproject.org/api/v2/doc/doc?" + urllib.parse.urlencode({
                "query": query,
                "mode": "TimelineVolRaw",
                "format": "json",
                "startdatetime": "20221211000000",
                "enddatetime": "20261211235959",
            })
            raw = request_bytes(request_url, timeout=45)
            decoded = json.loads(raw)
            write_capped(output, output_path, json.dumps(decoded, separators=(",", ":")).encode())
            rows.append({"category": category, "query": query, "timeline": decoded})
            time.sleep(2.0)
        status["status"] = "collected_volume_only"
        write_capped(output, output_path, json.dumps(rows, separators=(",", ":")).encode())
    except urllib.error.HTTPError as error:
        status.update({"status": f"http_{error.code}", "error": str(error)})
    except Exception as error:
        status.update({"status": "failed", "error": f"{type(error).__name__}: {error}"})
    return status


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--out-dir", type=Path, default=Path("data") / DATASET_NAME)
    parser.add_argument("--include-news", action="store_true", help="Try bounded historical GDELT category volume timeline queries")
    args = parser.parse_args()
    output: Path = args.out_dir
    output.mkdir(parents=True, exist_ok=True)
    if total_file_bytes(output) > CAP_BYTES:
        raise BudgetExceeded("existing output data already exceeds the 10 GB cap")

    collected_index_rows: list[dict[str, str]] = []
    collected_tri_rows: list[dict[str, str]] = []
    index_coverage: dict[str, Any] = {}

    nifty_opener = session_opener()
    needs_nifty_session = any(
        not (output / "raw" / "nifty" / f"{re.sub(r'[^A-Za-z0-9]+', '_', index).strip('_').lower()}.{kind}.json").exists()
        for index in NIFTY_INDEXES
        for kind in ("price", "tri")
    )
    if needs_nifty_session:
        request_with_opener(nifty_opener, NIFTY_PAGE, timeout=35)
    for position, index in enumerate(NIFTY_INDEXES):
        slug = re.sub(r"[^A-Za-z0-9]+", "_", index).strip("_").lower()
        for endpoint, kind in (("getHistoricaldatatabletoString", "price"), ("getTotalReturnIndexString", "tri")):
            try:
                raw_path = output / "raw" / "nifty" / f"{slug}.{kind}.json"
                raw = raw_path.read_bytes() if raw_path.exists() else get_nifty_data(nifty_opener, index, endpoint)
                write_capped(output, raw_path, raw)
                decoded = json.loads(raw)
                if isinstance(decoded, dict) and isinstance(decoded.get("d"), str):
                    decoded = json.loads(decoded["d"])
                if not isinstance(decoded, list):
                    raise ValueError(f"unexpected NIFTY response for {index}/{kind}")
                if kind == "price":
                    values = parse_nifty_price(decoded, slug.upper().replace("_", " "), NIFTY_PAGE)
                    collected_index_rows.extend(values)
                else:
                    values = parse_nifty_tri(decoded, slug.upper().replace("_", " "))
                    collected_tri_rows.extend(values)
                index_coverage[f"{index}:{kind}"] = {"status": "collected", "row_count": len(values), "source": NIFTY_PAGE}
            except Exception as error:
                index_coverage[f"{index}:{kind}"] = {"status": "failed", "error": f"{type(error).__name__}: {error}"}

    try:
        bse_path = output / "raw" / "bse" / "sensex.csv"
        raw_bse = bse_path.read_bytes() if bse_path.exists() else bse_data()
        write_capped(output, bse_path, raw_bse)
        values = parse_bse_csv(raw_bse)
        collected_index_rows.extend(values)
        index_coverage["SENSEX:price"] = {"status": "collected", "row_count": len(values), "source": BSE_PAGE}
    except Exception as error:
        index_coverage["SENSEX:price"] = {"status": "failed", "error": f"{type(error).__name__}: {error}"}

    # De-duplicate and sort before assembling a common panel.
    collected_index_rows = sorted(
        { (row["index_symbol"], row["date"]): row for row in collected_index_rows }.values(),
        key=lambda row: (row["index_symbol"], row["date"]),
    )
    collected_tri_rows = sorted(
        { (row["index_symbol"], row["date"]): row for row in collected_tri_rows }.values(),
        key=lambda row: (row["index_symbol"], row["date"]),
    )
    write_csv(
        output / "index_daily.csv",
        ["date", "index_symbol", "open", "high", "low", "close", "source_record_id", "source_url"],
        collected_index_rows,
        output,
    )
    write_csv(
        output / "index_total_return_daily.csv",
        ["date", "index_symbol", "total_return_close", "source_record_id", "source_url"],
        collected_tri_rows,
        output,
    )

    fred_data, fred_errors = collect_fred(output)
    world_bank_data, world_bank_url, world_bank_updated, world_bank_error = collect_world_bank_commodities(output)
    world_bank_raw_rows: list[dict[str, str]] = []
    for column, (name, unit) in WORLD_BANK_PRICE_COLUMNS.items():
        for month, value in world_bank_data.get(name, []):
            world_bank_raw_rows.append({
                "observation_month": month.isoformat(),
                "series_name": name,
                "series_type": "price",
                "value": format(value, ".12g"),
                "unit": unit,
                "source_record_id": f"WORLD_BANK_PINK_SHEET:{name}:{month.isoformat()}",
                "source_url": world_bank_url,
            })
    for column, (name, unit) in WORLD_BANK_INDEX_COLUMNS.items():
        for month, value in world_bank_data.get(name, []):
            world_bank_raw_rows.append({
                "observation_month": month.isoformat(),
                "series_name": name,
                "series_type": "index",
                "value": format(value, ".12g"),
                "unit": unit,
                "source_record_id": f"WORLD_BANK_PINK_SHEET:{name}:{month.isoformat()}",
                "source_url": world_bank_url,
            })
    write_csv(
        output / "world_bank_commodity_monthly.csv",
        ["observation_month", "series_name", "series_type", "value", "unit", "source_record_id", "source_url"],
        sorted(world_bank_raw_rows, key=lambda row: (row["series_name"], row["observation_month"])),
        output,
    )
    feature_rows = build_feature_rows(collected_index_rows, fred_data, world_bank_data, world_bank_url)
    write_csv(
        output / "india_market_features.csv",
        ["date", "index_symbol", "feature_name", "feature_unit", "feature_value", "observed_at_utc", "vintage_timestamp_utc", "source_record_id", "source_url"],
        feature_rows,
        output,
    )
    write_csv(
        output / "rbi_repo_rate_changes.csv",
        ["date", "new_rate_pct", "change_bps", "source_url", "source_record_id", "category", "event_type", "announcement_time_ist", "surprise_bps", "interpretation"],
        prepare_repo_event_rows(),
        output,
    )

    news_status = {
        "status": "not_collected",
        "reason": "Initial GDELT historical timeline request from this server returned HTTP 429; no news-derived weights are fitted. Retry with --include-news after the source allows requests.",
        "article_level_news": "not collected",
        "source_url": "https://api.gdeltproject.org/api/v2/doc/doc",
    }
    if args.include_news:
        news_status = try_collect_gdelt(output)
        write_capped(output, output / "raw" / "news" / "gdelt_status.json", json.dumps(news_status, indent=2).encode())

    fetched_at = dt.datetime.now(dt.timezone.utc).isoformat()
    manifest = {
        "dataset": DATASET_NAME,
        "period_requested": [START.isoformat(), END.isoformat()],
        "retrieved_at_utc": fetched_at,
        "retained_storage_cap_bytes": CAP_BYTES,
        "fred_download_start": FRED_DOWNLOAD_START.isoformat(),
        "retained_bytes": total_file_bytes(output),
        "index_source_coverage": index_coverage,
        "index_price_row_count": len(collected_index_rows),
        "index_total_return_row_count": len(collected_tri_rows),
        "fred_series_coverage": {
            series: {"row_count": len(values), "source_url": fred_url(series)}
            for series, values in fred_data.items()
        },
        "fred_series_errors": fred_errors,
        "world_bank_commodity_source": {
            "page_url": WORLD_BANK_COMMODITY_PAGE,
            "workbook_url": world_bank_url,
            "workbook_updated_label": world_bank_updated,
            "monthly_rows": len(world_bank_raw_rows),
            "series_coverage": {
                name: {"row_count": len(values)} for name, values in world_bank_data.items()
            },
            "error": world_bank_error,
            "fit_alignment": "Monthly returns become eligible from the first day two calendar months after the source month.",
            "fitted_series": sorted(WORLD_BANK_FITTED_SERIES),
        },
        "news_coverage": news_status,
        "calibration_features": sorted({row["feature_name"] for row in feature_rows}),
        "market_feature_alignment": "Daily FRED factors use the latest observation date strictly before the Indian session, available by 09:15 IST; Nikkei return uses the source-date Tokyo close at 15:30 JST (06:30 UTC), which is before the Indian close at 15:30 IST (10:00 UTC). Monthly World Bank commodity and BIS broad INR effective-exchange-rate returns are delayed by two calendar months before use.",
        "fitted_fred_series": sorted(set(FRED_FEATURES) | set(FRED_MONTHLY_FEATURES)),
        "fitted_monthly_fred_series": sorted(FRED_MONTHLY_FEATURES),
        "reference_only_fred_series": sorted(set(FRED_SERIES) - set(FRED_FEATURES) - set(FRED_MONTHLY_FEATURES)),
        "fitted_world_bank_commodity_series": sorted(WORLD_BANK_FITTED_SERIES),
        "currency_factor_interpretation": {
            "macro.inr_per_usd_return_pct": "Positive values mean USD/INR rose and the rupee weakened against the US dollar.",
            "macro.inr_neer_return_pct": "Positive values mean the BIS broad effective-exchange-rate index for India rose, indicating rupee appreciation against its trade-weighted currency basket.",
            "global.usd_broad_return_pct": "Positive values mean the broad trade-weighted US dollar strengthened.",
        },
        "news_weights_fitted": False,
        "rbi_policy_source": RBI_RATE_HISTORY,
        "source_and_vintage_limits": [
            "Exchange OHLC history is from the exchange/index publisher pages. Constituent weights and individual security histories are not included.",
            "FRED market data is lagged to a prior source date except the Nikkei close, which is aligned on the same Indian date because Tokyo closes before the India close. The weekly high-yield spread is retained raw but excluded from the fit because it leaves substantial daily coverage gaps. The FRED graph CSV does not expose historical vintages. The monthly India 10-year yield and India CPI index are retained as references and excluded from the model pending point-in-time vintages and release timestamps.",
            "World Bank commodity history is published as monthly nominal USD averages/indexes. The retained workbook is a current release without a full historical vintage archive, so commodity features are delayed by two calendar months and remain exploratory; they are not Indian futures prices.",
            "The currency feature panel already contains USD/INR and broad trade-weighted USD changes. USD/INR return is positive when the rupee weakens; the broad dollar return is positive when the USD strengthens.",
            "The BIS broad India effective-exchange-rate series is monthly and comes from a current-vintage FRED CSV without a complete historical vintage archive. It is delayed by two calendar months and remains an exploratory currency-strength proxy.",
            "RBI repo levels and changes are official policy data. The 2026 changes supplement the published Table 40 using their dated official MPC releases.",
            "News coverage is incomplete. A 429 response blocked the historical GDELT API request; news-factor coefficients must not be set from the exchange data alone.",
            "This local research panel is not licensed for redistribution. Do not push raw exchange data to a public repository.",
        ],
    }
    manifest_path = output / "manifest.json"
    write_capped(output, manifest_path, (json.dumps(manifest, indent=2) + "\n").encode())
    manifest["retained_bytes"] = total_file_bytes(output)
    write_capped(output, manifest_path, (json.dumps(manifest, indent=2) + "\n").encode())
    print(json.dumps({
        "dataset_dir": str(output),
        "retained_bytes": total_file_bytes(output),
        "cap_bytes": CAP_BYTES,
        "index_rows": len(collected_index_rows),
        "tri_rows": len(collected_tri_rows),
        "feature_rows": len(feature_rows),
        "index_coverage": index_coverage,
        "fred_series_errors": fred_errors,
        "world_bank_commodity_error": world_bank_error,
        "news_status": news_status,
    }, indent=2))


if __name__ == "__main__":
    try:
        main()
    except BudgetExceeded as error:
        print(f"DATA CAP ERROR: {error}", file=sys.stderr)
        raise SystemExit(2)
