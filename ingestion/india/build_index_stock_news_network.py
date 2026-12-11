#!/usr/bin/env python3
"""Build a dated index/stock contribution and news event-study network.

This consumes normalized, source-linked daily market data and an entity-resolved
article table. It does not acquire exchange data or claim that news caused a
price move. See docs/india-index-news-attribution-network.md for input fields.
"""

from __future__ import annotations

import argparse
import csv
import datetime as dt
import json
import math
from collections import defaultdict
from pathlib import Path
from statistics import mean
from typing import Any
from zoneinfo import ZoneInfo


IST = ZoneInfo("Asia/Kolkata")
ROLLING_BETA_SESSIONS = 60
MIN_BETA_OBSERVATIONS = 20
EVENT_WINDOW_SESSIONS = 3

INDEX_EDGE_FIELDS = [
    "date", "index_symbol", "isin", "symbol", "weight_percent",
    "index_open", "index_high", "index_low", "index_close", "index_total_return_close",
    "index_volume", "index_turnover", "index_price_basis",
    "stock_open", "stock_high", "stock_low", "stock_close", "stock_adjusted_close",
    "stock_total_return_close", "stock_volume", "stock_turnover", "stock_trade_count",
    "prior_stock_session_date", "stock_return_percent", "weighted_contribution_percentage_points",
    "index_return_percent", "constituent_coverage_weight_percent",
    "index_return_residual_percentage_points", "benchmark_ex_stock_return_percent",
    "rolling_beta", "abnormal_return_percent", "price_basis",
    "index_source_record_id", "index_source_url",
    "constituent_source_record_id", "constituent_source_url",
    "stock_source_record_id", "stock_source_url",
]
NEWS_STOCK_FIELDS = [
    "article_id", "published_at_utc", "event_session_date", "event_window_end_date",
    "event_window_session_dates", "title", "url",
    "source_domain", "language", "symbol", "isin", "index_symbol",
    "entity_match_method", "entity_match_evidence", "topic", "sentiment_score",
    "index_price_basis",
    "event_window_sessions_requested", "event_window_sessions_observed",
    "abnormal_return_sessions_observed", "stock_first_session_return_percent",
    "index_first_session_return_percent", "cumulative_abnormal_return_first_session_percentage_points",
    "stock_cumulative_return_3_sessions_percent", "index_cumulative_return_3_sessions_percent",
    "cumulative_abnormal_return_3_sessions_percentage_points",
    "causal_status", "source_record_id",
]
NEWS_INDEX_FIELDS = [
    "article_id", "published_at_utc", "event_session_date", "event_window_end_date",
    "event_window_session_dates", "title", "url",
    "source_domain", "language", "index_symbol", "entity_match_method",
    "entity_match_evidence", "topic", "sentiment_score",
    "index_price_basis",
    "event_window_sessions_requested", "event_window_sessions_observed",
    "index_first_session_return_percent", "index_cumulative_return_3_sessions_percent",
    "causal_status", "source_record_id",
]
INDEX_FACTOR_FIELDS = [
    "date", "index_symbol", "factor_symbol", "index_price_basis", "index_return_percent",
    "factor_change", "factor_change_unit", "factor_observation_timestamp_utc",
    "factor_alignment_method", "rolling_beta_index_percent_per_factor_unit",
    "rolling_correlation", "rolling_observations", "causal_status",
    "index_source_record_id", "index_source_url", "factor_source_record_id",
    "factor_source_url",
]


def read_rows(path: Path) -> list[dict[str, str]]:
    with path.open(encoding="utf-8-sig", newline="") as stream:
        return list(csv.DictReader(stream))


def write_rows(path: Path, fields: list[str], rows: list[dict[str, Any]]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    temporary = path.with_name(path.name + ".tmp")
    with temporary.open("w", encoding="utf-8", newline="") as stream:
        writer = csv.DictWriter(stream, fieldnames=fields, extrasaction="ignore")
        writer.writeheader()
        writer.writerows(rows)
    temporary.replace(path)


def as_date(value: str) -> dt.date:
    return dt.date.fromisoformat(value[:10])


def number(row: dict[str, str], *fields: str) -> float | None:
    for field in fields:
        value = row.get(field, "").strip()
        if not value:
            continue
        try:
            parsed = float(value.replace(",", ""))
        except ValueError as error:
            raise ValueError(f"invalid {field} value {value!r}") from error
        if not math.isfinite(parsed):
            raise ValueError(f"non-finite {field} value")
        return parsed
    return None


def article_time(value: str) -> dt.datetime | None:
    if not value.strip():
        return None
    text = value.strip().replace("Z", "+00:00")
    try:
        parsed = dt.datetime.fromisoformat(text)
    except ValueError:
        return None
    if parsed.tzinfo is None:
        return None
    return parsed.astimezone(dt.timezone.utc)


def parse_list(value: str) -> list[str]:
    text = (value or "").strip()
    if not text:
        return []
    try:
        parsed = json.loads(text)
        if isinstance(parsed, list):
            return [str(item).strip() for item in parsed if str(item).strip()]
    except json.JSONDecodeError:
        pass
    return [item.strip() for item in text.replace(";", "|").split("|") if item.strip()]


def rolling_beta(pairs: list[tuple[float, float]]) -> float | None:
    if len(pairs) < MIN_BETA_OBSERVATIONS:
        return None
    stock = [pair[0] for pair in pairs[-ROLLING_BETA_SESSIONS:]]
    benchmark = [pair[1] for pair in pairs[-ROLLING_BETA_SESSIONS:]]
    benchmark_mean = mean(benchmark)
    stock_mean = mean(stock)
    variance = sum((value - benchmark_mean) ** 2 for value in benchmark)
    if variance <= 1e-15:
        return None
    covariance = sum((x - stock_mean) * (y - benchmark_mean) for x, y in zip(stock, benchmark))
    return covariance / variance


def rolling_correlation(pairs: list[tuple[float, float]]) -> float | None:
    if len(pairs) < MIN_BETA_OBSERVATIONS:
        return None
    left = [pair[0] for pair in pairs[-ROLLING_BETA_SESSIONS:]]
    right = [pair[1] for pair in pairs[-ROLLING_BETA_SESSIONS:]]
    left_mean = mean(left)
    right_mean = mean(right)
    left_variance = sum((value - left_mean) ** 2 for value in left)
    right_variance = sum((value - right_mean) ** 2 for value in right)
    if left_variance <= 1e-15 or right_variance <= 1e-15:
        return None
    covariance = sum((x - left_mean) * (y - right_mean) for x, y in zip(left, right))
    return covariance / math.sqrt(left_variance * right_variance)


def event_session(published: dt.datetime, sessions: list[dt.date]) -> dt.date | None:
    local = published.astimezone(IST)
    cutoff = dt.time(15, 30)
    eligible_date = local.date() if local.timetz().replace(tzinfo=None) < cutoff else local.date() + dt.timedelta(days=1)
    return next((session for session in sessions if session >= eligible_date), None)


def compounded_percent(values: list[float | None]) -> float | None:
    selected = [value for value in values if value is not None]
    if not selected:
        return None
    cumulative = 1.0
    for value in selected:
        cumulative *= 1.0 + value / 100.0
    return (cumulative - 1.0) * 100.0


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--index-daily", type=Path, required=True)
    parser.add_argument("--constituents", type=Path, required=True)
    parser.add_argument("--stock-daily", type=Path, required=True)
    parser.add_argument("--news", type=Path, required=True)
    parser.add_argument(
        "--market-factors",
        type=Path,
        help="Optional aligned global-factor CSV; factor observations must predate the India close.",
    )
    parser.add_argument("--out", type=Path, default=Path("data/normalized/index-news-network"))
    args = parser.parse_args()

    index_rows = read_rows(args.index_daily)
    constituent_rows = read_rows(args.constituents)
    stock_rows = read_rows(args.stock_daily)
    news_rows = read_rows(args.news)
    factor_rows = read_rows(args.market_factors) if args.market_factors else []

    index_close: dict[tuple[dt.date, str], tuple[float, str, dict[str, str], str]] = {}
    sessions_by_index: dict[str, list[dt.date]] = defaultdict(list)
    for row in index_rows:
        day = as_date(row["date"])
        symbol = row["index_symbol"].strip().upper()
        total_return_value = number(row, "total_return_close")
        value = total_return_value if total_return_value is not None else number(row, "close")
        if value is None or value <= 0:
            continue
        key = (day, symbol)
        if key in index_close:
            raise ValueError(f"duplicate index/date row: {key}")
        index_close[key] = (
            value,
            row.get("source_url", ""),
            row,
            "total_return_index" if total_return_value is not None else "price_index",
        )
        sessions_by_index[symbol].append(day)
    for symbol in sessions_by_index:
        sessions_by_index[symbol] = sorted(set(sessions_by_index[symbol]))

    market_factors: dict[tuple[dt.date, str], dict[str, str]] = {}
    for row in factor_rows:
        day = as_date(row["date"])
        factor_symbol = row["factor_symbol"].strip().upper()
        if not factor_symbol:
            raise ValueError(f"missing factor_symbol: {row}")
        change = number(row, "factor_change")
        observed_at = article_time(row.get("observation_timestamp_utc", ""))
        alignment_method = row.get("alignment_method", "").strip()
        if change is None or observed_at is None or not alignment_method:
            raise ValueError(f"market factor row needs change, timezone-aware observation timestamp, and alignment method: {row}")
        india_close_utc = dt.datetime.combine(day, dt.time(15, 30), tzinfo=IST).astimezone(dt.timezone.utc)
        if observed_at > india_close_utc:
            raise ValueError(f"factor observation occurs after the India close on {day}: {row}")
        key = (day, factor_symbol)
        if key in market_factors:
            raise ValueError(f"duplicate factor/date row: {key}")
        market_factors[key] = row

    index_returns: dict[tuple[dt.date, str], float] = {}
    for symbol, sessions in sessions_by_index.items():
        previous: float | None = None
        for day in sessions:
            close = index_close[(day, symbol)][0]
            if previous is not None:
                index_returns[(day, symbol)] = close / previous - 1.0
            previous = close

    constituents: dict[tuple[dt.date, str], dict[str, dict[str, Any]]] = defaultdict(dict)
    symbol_isins: dict[str, set[str]] = defaultdict(set)
    for row in constituent_rows:
        day = as_date(row["date"])
        index_symbol = row["index_symbol"].strip().upper()
        isin = row["isin"].strip().upper()
        symbol = row.get("symbol", "").strip().upper()
        weight = number(row, "weight_percent")
        if not index_symbol or not isin or weight is None or not 0.0 < weight <= 100.0:
            raise ValueError(f"invalid constituent weight row: {row}")
        key = (day, index_symbol)
        if isin in constituents[key]:
            raise ValueError(f"duplicate index/date/ISIN constituent: {key}/{isin}")
        constituents[key][isin] = {
            "symbol": symbol,
            "weight_percent": weight,
            "source_record_id": row.get("source_record_id", ""),
            "source_url": row.get("source_url", ""),
        }
        if symbol:
            symbol_isins[symbol].add(isin)

    stock_prices: dict[tuple[dt.date, str], tuple[float, str, dict[str, str]]] = {}
    for row in stock_rows:
        day = as_date(row["date"])
        isin = row["isin"].strip().upper()
        candidates = (("total_return_close", "total_return"), ("adjusted_close", "adjusted"), ("close", "unadjusted"))
        price = None
        basis = ""
        for field, label in candidates:
            price = number(row, field)
            if price is not None:
                basis = label
                break
        if price is None or price <= 0:
            continue
        key = (day, isin)
        if key in stock_prices:
            raise ValueError(f"duplicate stock/date/ISIN quote: {key}")
        stock_prices[key] = (price, basis, row)
    stock_prices_by_date: dict[dt.date, dict[str, tuple[float, str, dict[str, str]]]] = defaultdict(dict)
    for (day, isin), quote in stock_prices.items():
        stock_prices_by_date[day][isin] = quote

    stock_returns: dict[tuple[dt.date, str, str], tuple[float, str, str, str, dt.date]] = {}
    for index_symbol, sessions in sessions_by_index.items():
        for previous_day, day in zip(sessions, sessions[1:]):
            for isin, current in stock_prices_by_date.get(day, {}).items():
                previous = stock_prices.get((previous_day, isin))
                if previous is None:
                    continue
                current_price, basis, current_row = current
                previous_price, previous_basis, _ = previous
                if basis != previous_basis:
                    continue
                stock_returns[(day, index_symbol, isin)] = (
                    current_price / previous_price - 1.0,
                    basis,
                    current_row.get("source_record_id", ""),
                    current_row.get("source_url", ""),
                    previous_day,
                )

    preliminary: list[dict[str, Any]] = []
    rows_by_index_day: dict[tuple[dt.date, str], list[dict[str, Any]]] = defaultdict(list)
    rolling_pairs: dict[tuple[str, str], list[tuple[float, float]]] = defaultdict(list)
    for index_symbol, sessions in sessions_by_index.items():
        for day in sessions:
            index_ret = index_returns.get((day, index_symbol))
            day_constituents = constituents.get((day, index_symbol), {})
            if index_ret is None or not day_constituents:
                continue
            coverage_weight = 0.0
            for isin, member in day_constituents.items():
                stock = stock_returns.get((day, index_symbol, isin))
                if stock is None:
                    continue
                stock_ret, price_basis, stock_source_id, stock_source, previous_stock_day = stock
                index_record = index_close[(day, index_symbol)][2]
                stock_record = stock_prices[(day, isin)][2]
                weight = member["weight_percent"]
                weight_fraction = weight / 100.0
                contribution_pp = weight * stock_ret
                benchmark_ex_stock = (
                    (index_ret - weight_fraction * stock_ret) / (1.0 - weight_fraction)
                    if weight_fraction < 0.999999 else None
                )
                pairs = rolling_pairs[(index_symbol, isin)]
                beta = rolling_beta(pairs)
                abnormal = (stock_ret - beta * benchmark_ex_stock) * 100.0 if beta is not None and benchmark_ex_stock is not None else None
                edge = {
                    "date": day.isoformat(),
                    "index_symbol": index_symbol,
                    "isin": isin,
                    "symbol": member["symbol"],
                    "weight_percent": weight,
                    "index_open": number(index_record, "open"),
                    "index_high": number(index_record, "high"),
                    "index_low": number(index_record, "low"),
                    "index_close": number(index_record, "close"),
                    "index_total_return_close": number(index_record, "total_return_close"),
                    "index_volume": number(index_record, "volume"),
                    "index_turnover": number(index_record, "turnover"),
                    "index_price_basis": index_close[(day, index_symbol)][3],
                    "stock_open": number(stock_record, "open"),
                    "stock_high": number(stock_record, "high"),
                    "stock_low": number(stock_record, "low"),
                    "stock_close": number(stock_record, "close"),
                    "stock_adjusted_close": number(stock_record, "adjusted_close"),
                    "stock_total_return_close": number(stock_record, "total_return_close"),
                    "stock_volume": number(stock_record, "volume"),
                    "stock_turnover": number(stock_record, "turnover"),
                    "stock_trade_count": number(stock_record, "trade_count"),
                    "prior_stock_session_date": previous_stock_day.isoformat(),
                    "stock_return_percent": stock_ret * 100.0,
                    "weighted_contribution_percentage_points": contribution_pp,
                    "index_return_percent": index_ret * 100.0,
                    "constituent_coverage_weight_percent": None,
                    "index_return_residual_percentage_points": None,
                    "benchmark_ex_stock_return_percent": benchmark_ex_stock * 100.0 if benchmark_ex_stock is not None else None,
                    "rolling_beta": beta,
                    "abnormal_return_percent": abnormal,
                    "price_basis": price_basis,
                    "index_source_record_id": index_close[(day, index_symbol)][2].get("source_record_id", ""),
                    "index_source_url": index_close[(day, index_symbol)][1],
                    "constituent_source_record_id": member["source_record_id"],
                    "constituent_source_url": member["source_url"],
                    "stock_source_record_id": stock_source_id,
                    "stock_source_url": stock_source,
                }
                preliminary.append(edge)
                rows_by_index_day[(day, index_symbol)].append(edge)
                coverage_weight += weight
                if benchmark_ex_stock is not None:
                    pairs.append((stock_ret, benchmark_ex_stock))
                    del pairs[:-ROLLING_BETA_SESSIONS]

            group = rows_by_index_day[(day, index_symbol)]
            contribution_total = sum(float(row["weighted_contribution_percentage_points"]) for row in group)
            residual = index_ret * 100.0 - contribution_total
            for edge in group:
                edge["constituent_coverage_weight_percent"] = coverage_weight
                edge["index_return_residual_percentage_points"] = residual

    index_factor_edges: list[dict[str, Any]] = []
    factor_pairs: dict[tuple[str, str], list[tuple[float, float]]] = defaultdict(list)
    for index_symbol, sessions in sessions_by_index.items():
        for day in sessions:
            index_ret = index_returns.get((day, index_symbol))
            if index_ret is None:
                continue
            for (factor_day, factor_symbol), row in market_factors.items():
                if factor_day != day:
                    continue
                factor_change = number(row, "factor_change")
                if factor_change is None:
                    continue
                pairs = factor_pairs[(index_symbol, factor_symbol)]
                beta = rolling_beta(pairs)
                correlation = rolling_correlation(pairs)
                index_factor_edges.append({
                    "date": day.isoformat(),
                    "index_symbol": index_symbol,
                    "index_price_basis": index_close[(day, index_symbol)][3],
                    "factor_symbol": factor_symbol,
                    "index_return_percent": index_ret * 100.0,
                    "factor_change": factor_change,
                    "factor_change_unit": row.get("change_unit", ""),
                    "factor_observation_timestamp_utc": article_time(row["observation_timestamp_utc"]).isoformat(),
                    "factor_alignment_method": row.get("alignment_method", ""),
                    "rolling_beta_index_percent_per_factor_unit": beta,
                    "rolling_correlation": correlation,
                    "rolling_observations": len(pairs[-ROLLING_BETA_SESSIONS:]),
                    "causal_status": "historical association only",
                    "index_source_record_id": index_close[(day, index_symbol)][2].get("source_record_id", ""),
                    "index_source_url": index_close[(day, index_symbol)][1],
                    "factor_source_record_id": row.get("source_record_id", ""),
                    "factor_source_url": row.get("source_url", ""),
                })
                pairs.append((index_ret * 100.0, factor_change))
                del pairs[:-ROLLING_BETA_SESSIONS]

    edge_by_index_isin_day = {
        (as_date(row["date"]), row["index_symbol"], row["isin"]): row
        for row in preliminary
    }
    news_stock_edges: list[dict[str, Any]] = []
    news_index_edges: list[dict[str, Any]] = []
    seen_urls: set[str] = set()
    article_count = 0
    unmatched_article_count = 0
    index_symbols = set(sessions_by_index)

    def reaction_dates(index_symbol: str, published: dt.datetime) -> tuple[dt.date | None, list[dt.date]]:
        sessions = sessions_by_index[index_symbol]
        event_day = event_session(published, sessions)
        if event_day is None:
            return None, []
        position = sessions.index(event_day)
        return event_day, sessions[position:position + EVENT_WINDOW_SESSIONS]

    for row in news_rows:
        url = row.get("url", "").strip()
        if not url or url in seen_urls:
            continue
        seen_urls.add(url)
        article_count += 1
        published = article_time(row.get("published_at_utc", ""))
        if published is None:
            unmatched_article_count += 1
            continue
        title = row.get("title", "")
        article_id = row.get("article_id", "") or url
        matched_symbols = {item.upper() for item in parse_list(row.get("matched_symbols", ""))}
        matched_indexes = {item.upper() for item in parse_list(row.get("matched_indexes", ""))}
        common = {
            "article_id": article_id,
            "published_at_utc": published.isoformat(),
            "title": title,
            "url": url,
            "source_domain": row.get("source_domain", ""),
            "language": row.get("language", ""),
            "entity_match_method": row.get("entity_match_method", ""),
            "entity_match_evidence": row.get("entity_match_evidence", ""),
            "topic": row.get("topic", ""),
            "sentiment_score": number(row, "sentiment_score"),
            "source_record_id": row.get("source_record_id", ""),
        }
        linked = False
        for index_symbol in sorted(matched_indexes & index_symbols):
            event_day, window = reaction_dates(index_symbol, published)
            if event_day is None:
                continue
            returns = [index_returns.get((day, index_symbol)) for day in window]
            news_index_edges.append({
                **common,
                "event_session_date": event_day.isoformat(),
                "event_window_end_date": window[-1].isoformat(),
                "event_window_session_dates": json.dumps([day.isoformat() for day in window]),
                "index_symbol": index_symbol,
                "index_price_basis": index_close[(event_day, index_symbol)][3],
                "event_window_sessions_requested": len(returns),
                "event_window_sessions_observed": sum(value is not None for value in returns),
                "index_first_session_return_percent": returns[0] * 100.0 if returns[0] is not None else None,
                "index_cumulative_return_3_sessions_percent": compounded_percent([value * 100.0 if value is not None else None for value in returns]),
                "causal_status": "event-study association only",
            })
            linked = True

        for symbol in sorted(matched_symbols):
            for isin in sorted(symbol_isins.get(symbol, set())):
                for index_symbol in sorted(index_symbols):
                    event_day, window = reaction_dates(index_symbol, published)
                    if event_day is None:
                        continue
                    edge_event = edge_by_index_isin_day.get((event_day, index_symbol, isin))
                    if edge_event is None:
                        continue
                    stock_window = [edge_by_index_isin_day.get((day, index_symbol, isin)) for day in window]
                    stock_returns_window = [float(edge["stock_return_percent"]) if edge else None for edge in stock_window]
                    index_returns_window = [index_returns.get((day, index_symbol)) for day in window]
                    abnormal_window = [float(edge["abnormal_return_percent"]) if edge and edge["abnormal_return_percent"] is not None else None for edge in stock_window]
                    member = constituents.get((event_day, index_symbol), {}).get(isin)
                    if member is None:
                        continue
                    news_stock_edges.append({
                        **common,
                        "event_session_date": event_day.isoformat(),
                        "event_window_end_date": window[-1].isoformat(),
                        "event_window_session_dates": json.dumps([day.isoformat() for day in window]),
                        "symbol": symbol,
                        "isin": isin,
                        "index_symbol": index_symbol,
                        "index_price_basis": index_close[(event_day, index_symbol)][3],
                        "event_window_sessions_requested": len(window),
                        "event_window_sessions_observed": sum(value is not None for value in stock_returns_window),
                        "abnormal_return_sessions_observed": sum(value is not None for value in abnormal_window),
                        "stock_first_session_return_percent": stock_returns_window[0],
                        "index_first_session_return_percent": index_returns_window[0] * 100.0 if index_returns_window[0] is not None else None,
                        "cumulative_abnormal_return_first_session_percentage_points": abnormal_window[0],
                        "stock_cumulative_return_3_sessions_percent": compounded_percent(stock_returns_window),
                        "index_cumulative_return_3_sessions_percent": compounded_percent([value * 100.0 if value is not None else None for value in index_returns_window]),
                        "cumulative_abnormal_return_3_sessions_percentage_points": sum(value for value in abnormal_window if value is not None) if any(value is not None for value in abnormal_window) else None,
                        "causal_status": "event-study association only",
                    })
                    linked = True
        if not linked:
            unmatched_article_count += 1

    args.out.mkdir(parents=True, exist_ok=True)
    write_rows(args.out / "index-stock-daily-network.csv", INDEX_EDGE_FIELDS, preliminary)
    write_rows(args.out / "index-market-factor-daily-network.csv", INDEX_FACTOR_FIELDS, index_factor_edges)
    write_rows(args.out / "news-stock-event-links.csv", NEWS_STOCK_FIELDS, news_stock_edges)
    write_rows(args.out / "news-index-event-links.csv", NEWS_INDEX_FIELDS, news_index_edges)
    manifest = {
        "period_start": min((day.isoformat() for day, _ in index_close), default=None),
        "period_end": max((day.isoformat() for day, _ in index_close), default=None),
        "index_daily_rows": len(index_close),
        "index_symbols": sorted(index_symbols),
        "point_in_time_constituent_rows": sum(len(value) for value in constituents.values()),
        "stock_daily_rows": len(stock_prices),
        "index_stock_edge_rows": len(preliminary),
        "market_factor_daily_rows": len(market_factors),
        "index_market_factor_edge_rows": len(index_factor_edges),
        "news_article_rows_deduplicated": article_count,
        "unmatched_or_unusable_news_rows": unmatched_article_count,
        "news_stock_event_links": len(news_stock_edges),
        "news_index_event_links": len(news_index_edges),
        "method": {
            "index_contribution": "point-in-time index weight percent × stock session return as percentage points",
            "price_basis": "total_return_close, then adjusted_close, then unadjusted close; basis is retained per edge",
            "rolling_beta": f"covariance beta against leave-one-constituent-out index return, using prior observations only, up to {ROLLING_BETA_SESSIONS} sessions and at least {MIN_BETA_OBSERVATIONS} observations",
            "global_factor_association": f"index return versus pre-India-close factor change, rolling beta/correlation from prior observations only, up to {ROLLING_BETA_SESSIONS} sessions and at least {MIN_BETA_OBSERVATIONS} observations",
            "news_event_window": "first index close after publication timestamp through the next two trading sessions",
            "causality": "association only; no news-to-return link is labeled causal",
        },
        "input_files": {
            "index_daily": str(args.index_daily),
            "constituents": str(args.constituents),
            "stock_daily": str(args.stock_daily),
            "news": str(args.news),
            "market_factors": str(args.market_factors) if args.market_factors else None,
        },
        "limitations": [
            "Index/stock links require point-in-time constituent weights for each return session; missing dates have no inferred weight.",
            "Unadjusted closes omit dividends and corporate actions and can distort returns.",
            "Constituent coverage and the index residual expose missing weights, unmatched securities, and index-method differences.",
            "News matching is only as complete as the upstream entity-resolved article input; it is not exhaustive global coverage.",
            "Global market factor links are associations, require correctly time-aligned input changes, and are not causal estimates.",
            "Abnormal returns around an article are event-study associations, not proof of causation.",
        ],
    }
    temporary = args.out / "manifest.json.tmp"
    temporary.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    temporary.replace(args.out / "manifest.json")
    print(json.dumps(manifest, indent=2))


if __name__ == "__main__":
    main()
