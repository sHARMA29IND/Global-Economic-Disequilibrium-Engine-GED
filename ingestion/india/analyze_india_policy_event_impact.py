#!/usr/bin/env python3
"""Measure descriptive index reactions around observed RBI repo changes.

This is a small event study, not a causal estimate. Daily close-to-close
returns include other information and market moves on the same session.
"""

from __future__ import annotations

import argparse
import csv
import datetime as dt
import json
import math
import statistics
from collections import defaultdict
from pathlib import Path
from typing import Any


def read_csv(path: Path) -> list[dict[str, str]]:
    with path.open(encoding="utf-8-sig", newline="") as stream:
        return list(csv.DictReader(stream))


def write_csv(path: Path, rows: list[dict[str, Any]]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    columns = list(rows[0]) if rows else []
    with path.open("w", encoding="utf-8", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=columns)
        writer.writeheader()
        writer.writerows(rows)


def compound(returns: list[float]) -> float:
    wealth = 1.0
    for value in returns:
        wealth *= 1.0 + value / 100.0
    return (wealth - 1.0) * 100.0


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--index-daily", type=Path, required=True)
    parser.add_argument("--policy-events", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--summary-out", type=Path, required=True)
    args = parser.parse_args()

    values: dict[str, dict[dt.date, float]] = defaultdict(dict)
    for row in read_csv(args.index_daily):
        values[row["index_symbol"].strip().upper()][dt.date.fromisoformat(row["date"])] = float(row["close"])

    event_rows = []
    for event in read_csv(args.policy_events):
        event_day = dt.date.fromisoformat(event["date"])
        change_bps = int(event["change_bps"])
        if event_day < dt.date(2022, 12, 11):
            continue
        for symbol, levels in sorted(values.items()):
            dates = sorted(levels)
            if event_day not in levels:
                continue
            event_index = dates.index(event_day)
            if event_index < 1 or event_index + 2 >= len(dates):
                continue
            close_previous = levels[dates[event_index - 1]]
            close_event = levels[event_day]
            returns = [
                (levels[dates[position]] / levels[dates[position - 1]] - 1.0) * 100.0
                for position in range(event_index, event_index + 3)
            ]
            benchmark = values.get("NIFTY 50", {})
            abnormal_event = ""
            abnormal_3session = ""
            if symbol != "NIFTY 50" and all(day in benchmark for day in dates[event_index - 1:event_index + 3]):
                benchmark_returns = [
                    (benchmark[dates[position]] / benchmark[dates[position - 1]] - 1.0) * 100.0
                    for position in range(event_index, event_index + 3)
                ]
                abnormal_event = returns[0] - benchmark_returns[0]
                abnormal_3session = compound(returns) - compound(benchmark_returns)
            event_rows.append({
                "date": event_day.isoformat(),
                "index_symbol": symbol,
                "policy_category": "domestic_monetary_policy_rate_change",
                "repo_change_bps": change_bps,
                "repo_change_direction": "hike" if change_bps > 0 else "cut",
                "repo_rate_after_pct": event["new_rate_pct"],
                "source_record_id": event["source_record_id"],
                "source_url": event["source_url"],
                "announcement_time_ist": event["announcement_time_ist"],
                "event_session_return_percent": returns[0],
                "next_session_return_percent": returns[1],
                "three_session_compound_return_percent": compound(returns),
                "event_session_market_adjusted_return_percent_vs_nifty50": abnormal_event,
                "three_session_market_adjusted_return_percent_vs_nifty50": abnormal_3session,
                "event_window": f"{dates[event_index - 1].isoformat()} close to {dates[event_index + 2].isoformat()} close",
                "interpretation": "Descriptive close-to-close event-window association; not causal and not adjusted for policy expectations.",
            })

    write_csv(args.out, event_rows)
    grouped: dict[tuple[str, str], list[dict[str, Any]]] = defaultdict(list)
    for row in event_rows:
        grouped[(row["index_symbol"], row["repo_change_direction"])].append(row)
    summaries = []
    for (symbol, direction), group in sorted(grouped.items()):
        event_returns = [float(row["event_session_return_percent"]) for row in group]
        next_returns = [float(row["next_session_return_percent"]) for row in group]
        three_day = [float(row["three_session_compound_return_percent"]) for row in group]
        adjusted_event = [float(row["event_session_market_adjusted_return_percent_vs_nifty50"]) for row in group if row["event_session_market_adjusted_return_percent_vs_nifty50"] != ""]
        adjusted_three_day = [float(row["three_session_market_adjusted_return_percent_vs_nifty50"]) for row in group if row["three_session_market_adjusted_return_percent_vs_nifty50"] != ""]
        summaries.append({
            "index_symbol": symbol,
            "repo_change_direction": direction,
            "event_count": len(group),
            "mean_event_session_return_percent": statistics.mean(event_returns),
            "median_event_session_return_percent": statistics.median(event_returns),
            "mean_next_session_return_percent": statistics.mean(next_returns),
            "mean_three_session_compound_return_percent": statistics.mean(three_day),
            "mean_event_session_abnormal_return_percent_vs_nifty50": statistics.mean(adjusted_event) if adjusted_event else None,
            "mean_three_session_abnormal_return_percent_vs_nifty50": statistics.mean(adjusted_three_day) if adjusted_three_day else None,
            "small_sample_note": "Only observed repo-rate changes are included; no consensus-surprise series or broad news-category corpus is available.",
        })
    summary = {
        "category": "domestic_monetary_policy_rate_change",
        "period": ["2022-12-11", "2026-12-11"],
        "event_count": len({row["date"] for row in event_rows}),
        "index_event_rows": len(event_rows),
        "summary_by_index_and_direction": summaries,
        "method": "Announcement-session close-to-close return, next-session return, and three-session compound return. Sector/index reactions are adjusted by the NIFTY 50 return over the same window where possible.",
        "limits": [
            "This measures return co-movement around RBI rate-change dates, not causal impact.",
            "Announcement-session returns contain price movement before the announcement and may include other same-day news.",
            "Rate-change size is observed, not a policy surprise; market consensus expectations are not included.",
            "The seven observed rate-change events are too few to estimate stable event-category weights.",
        ],
    }
    args.summary_out.parent.mkdir(parents=True, exist_ok=True)
    args.summary_out.write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({"event_count": summary["event_count"], "index_event_rows": len(event_rows), "summary_path": str(args.summary_out)}, indent=2))


if __name__ == "__main__":
    main()
