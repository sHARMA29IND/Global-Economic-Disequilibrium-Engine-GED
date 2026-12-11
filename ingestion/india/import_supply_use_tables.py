#!/usr/bin/env python3
"""Convert official MoSPI India Supply and Use Table workbooks to IO inputs.

The importer reads the 155-product x 67-industry Supply and Use Tables and
allocates each product's intermediate use to domestic supplying industries in
proportion to their observed supply at purchasers' prices. It produces
transparent rupee-value input coefficients; it does not claim firm-to-firm
supplier links.
"""

from __future__ import annotations

import argparse
import csv
import json
import math
import re
import zipfile
import xml.etree.ElementTree as ET
from pathlib import Path


NS = {"m": "http://schemas.openxmlformats.org/spreadsheetml/2006/main"}
INDUSTRY_COLS = list(range(3, 70))  # C:BQ, the 67 industry columns
PRODUCT_ROWS = range(3, 158)  # 155 product rows
OUTPUT_ROW = 161


def excel_col(number: int) -> str:
    label = ""
    while number:
        number, remainder = divmod(number - 1, 26)
        label = chr(65 + remainder) + label
    return label


def load_sheet(path: Path, member: str) -> dict[int, dict[str, str]]:
    with zipfile.ZipFile(path) as workbook:
        strings_root = ET.fromstring(workbook.read("xl/sharedStrings.xml"))
        shared_strings = ["".join(node.itertext()) for node in strings_root]
        root = ET.fromstring(workbook.read(member))

    rows: dict[int, dict[str, str]] = {}
    for row in root.findall(".//m:sheetData/m:row", NS):
        values: dict[str, str] = {}
        for cell in row.findall("m:c", NS):
            ref = cell.attrib["r"]
            column = re.match(r"[A-Z]+", ref).group(0)
            value = cell.findtext("m:v", default="", namespaces=NS)
            if cell.get("t") == "s" and value:
                value = shared_strings[int(value)]
            elif cell.get("t") == "inlineStr":
                inline = cell.find("m:is", NS)
                value = "".join(inline.itertext()) if inline is not None else ""
            values[column] = value.strip()
        rows[int(row.attrib["r"])] = values
    return rows


def numeric(value: str | None) -> float:
    if not value:
        return 0.0
    try:
        number = float(value.replace(",", ""))
    except ValueError:
        return 0.0
    if not math.isfinite(number):
        raise ValueError(f"non-finite value in MoSPI workbook: {value}")
    return number


def normalize(
    workbook_path: Path, year: str
) -> tuple[list[dict[str, str]], list[dict[str, str]], dict[str, object]]:
    supply = load_sheet(workbook_path, "xl/worksheets/sheet1.xml")
    use = load_sheet(workbook_path, "xl/worksheets/sheet2.xml")
    columns = [excel_col(i) for i in INDUSTRY_COLS]
    industries = [supply[2][column] for column in columns]
    if len(industries) != 67 or any(not industry for industry in industries):
        raise ValueError("expected 67 named industry columns in MoSPI SUT")

    output = {industry: numeric(supply[OUTPUT_ROW].get(column)) for industry, column in zip(industries, columns)}
    transactions = {(supplier, buyer): 0.0 for supplier in industries for buyer in industries}
    intermediate_by_buyer = {industry: 0.0 for industry in industries}
    product_rows = []
    for row_number in PRODUCT_ROWS:
        supply_row = supply.get(row_number, {})
        use_row = use.get(row_number, {})
        product = supply_row.get("B", "")
        if not product:
            raise ValueError(f"missing product label in row {row_number}")
        product_rows.append(product)

        supply_at_purchasers_prices = numeric(supply_row.get("BZ"))
        if supply_at_purchasers_prices <= 0:
            continue
        domestic_supply = {
            industry: max(0.0, numeric(supply_row.get(column)))
            for industry, column in zip(industries, columns)
        }
        # Allocate observed product use by each domestic industry's share of
        # supply at purchasers' prices. Imports, taxes and margins remain
        # outside the domestic company network as explicit non-domestic flows.
        for buyer, column in zip(industries, columns):
            use_value = max(0.0, numeric(use_row.get(column)))
            intermediate_by_buyer[buyer] += use_value
            for supplier, amount in domestic_supply.items():
                if amount:
                    transactions[(supplier, buyer)] += use_value * amount / supply_at_purchasers_prices
    # An allocation in purchaser-price units can exceed a supplier's recorded
    # basic-price output for a few sectors. Preserve the observed output cap by
    # proportionally balancing that supplier's allocated row; record every
    # adjustment in the manifest.
    row_allocated = {
        supplier: sum(transactions[(supplier, buyer)] for buyer in industries)
        for supplier in industries
    }
    balancing = {}
    for supplier in industries:
        if row_allocated[supplier] > output[supplier] and row_allocated[supplier] > 0:
            factor = output[supplier] / row_allocated[supplier]
            for buyer in industries:
                transactions[(supplier, buyer)] *= factor
            balancing[supplier] = factor

    rows: list[dict[str, str]] = []
    for supplier in industries:
        for buyer in industries:
            gross_output = output[buyer]
            flow = transactions[(supplier, buyer)]
            coefficient = flow / gross_output if gross_output > 0 else 0.0
            rows.append({
                "reference_year": year,
                "supplier_industry": supplier,
                "buyer_industry": buyer,
                "intermediate_input_crore": f"{flow:.10f}",
                "buyer_gross_output_crore": f"{gross_output:.10f}",
                "input_coefficient": f"{coefficient:.12f}",
            })

    industry_rows = []
    for industry, column in zip(industries, columns):
        incoming = sum(transactions[(supplier, industry)] for supplier in industries)
        industry_rows.append({
            "reference_year": year,
            "industry": industry,
            "gross_output_crore": f"{output[industry]:.10f}",
            "domestic_intermediate_sales_crore": f"{row_allocated[industry]:.10f}",
            "balanced_domestic_intermediate_sales_crore": f"{sum(transactions[(industry, buyer)] for buyer in industries):.10f}",
            "intermediate_consumption_crore": f"{intermediate_by_buyer[industry]:.10f}",
            "derived_final_demand_crore": f"{max(0.0, output[industry] - sum(transactions[(industry, buyer)] for buyer in industries)):.10f}",
            "gva_production_approach_crore": f"{numeric(use.get(162, {}).get(column)):.10f}",
            "compensation_employees_crore": f"{numeric(use.get(167, {}).get(column)):.10f}",
        })

    manifest = {
        "reference_year": year,
        "source_workbook": str(workbook_path),
        "source": "https://www.mospi.gov.in/publications-reports/innerpage/847",
        "supply_use_table": "MoSPI Supply and Use Tables, current prices, values in Rs. crore",
        "product_count": len(product_rows),
        "industry_count": len(industries),
        "supplier_buyer_coefficients": len(rows),
        "coefficient_definition": "domestic intermediate input flow / buyer industry gross output",
        "allocation_method": "product use allocated to domestic suppliers by their observed share of supply at purchasers prices",
        "balancing": {
            "method": "supplier flow rows scaled down when allocated intermediate sales exceed reported gross output",
            "adjusted_supplier_count": len(balancing),
            "supplier_row_scale_factors": {k: round(v, 10) for k, v in balancing.items()},
        },
        "limitations": [
            "This is an industry-level input-output linkage, not an observed firm-to-firm supplier graph.",
            "Imports are not represented as domestic industries; supplier shares are allocated within purchasers-price product supply.",
            "No causal elasticity or firm-level inventory, capacity, contract, or substitution behavior is inferred.",
            "Values are annual current-price flows and should not be mixed across reference years without a vintage decision.",
        ],
    }
    return rows, industry_rows, manifest


def write_rows(path: Path, rows: list[dict[str, str]]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("w", newline="", encoding="utf-8") as stream:
        writer = csv.DictWriter(stream, fieldnames=list(rows[0]))
        writer.writeheader()
        writer.writerows(rows)


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--year", required=True, choices=["2022-23", "2023-24"])
    parser.add_argument("--workbook", type=Path, required=True)
    parser.add_argument("--out", type=Path, default=Path("data/normalized"))
    args = parser.parse_args()
    coefficients, industries, manifest = normalize(args.workbook, args.year)
    write_rows(args.out / f"india-sut-industry-coefficients-{args.year}.csv", coefficients)
    write_rows(args.out / f"india-sut-industry-output-{args.year}.csv", industries)
    manifest["coefficient_file"] = f"india-sut-industry-coefficients-{args.year}.csv"
    manifest["industry_output_file"] = f"india-sut-industry-output-{args.year}.csv"
    (args.out / f"india-sut-manifest-{args.year}.json").write_text(
        json.dumps(manifest, indent=2) + "\n", encoding="utf-8"
    )
    print(json.dumps(manifest, indent=2))


if __name__ == "__main__":
    main()
