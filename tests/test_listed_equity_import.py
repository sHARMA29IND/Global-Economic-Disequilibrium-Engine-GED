import csv
import importlib.util
import tempfile
import unittest
import zipfile
from pathlib import Path


MODULE_PATH = Path(__file__).parents[1] / "ingestion/india/import_listed_equities.py"
SPEC = importlib.util.spec_from_file_location("listed_import", MODULE_PATH)
listed_import = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(listed_import)


class ListedEquityImportTests(unittest.TestCase):
    def test_universe_merges_by_isin_and_filters_non_equity_bse_records(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            nse = root / "nse.csv"
            nse.write_text(
                "SYMBOL,NAME OF COMPANY, SERIES, DATE OF LISTING, FACE VALUE, ISIN NUMBER\n"
                "AAA,Alpha Ltd,EQ,01-JAN-2000,10,INE000A01000\n",
                encoding="utf-8",
            )
            bse = root / "bse.zip"
            header = "TckrSymb,SctySrs,FinInstrmNm,ISIN,FinInstrmId,SctyTpFlg,Sts,DelFlg\n"
            records = (
                "AAA,A,ALPHA LIMITED,INE000A01000,500001,EQ,A,\n"
                "DEBT,F,DEBT INSTRUMENT,INE000B01000,900001,DB,A,\n"
                "OLD,A,OLD LTD,INE000C01000,500003,EQ,X,\n"
            )
            with zipfile.ZipFile(bse, "w") as archive:
                archive.writestr("SCRIP/BSE_EQ_SCRIP_20261210.csv", header + records)
            table = listed_import.securities_table(nse, bse, "2026-12-10")
            self.assertEqual(len(table), 1)
            self.assertEqual(table[0]["isin"], "INE000A01000")
            self.assertEqual(table[0]["nse_symbol"], "AAA")
            self.assertEqual(table[0]["bse_security_code"], "500001")
            self.assertEqual(table[0]["listed_on_nse"], "true")
            self.assertEqual(table[0]["listed_on_bse"], "true")

    def test_quotes_use_integer_paise_and_match_master_series(self):
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "quotes.csv"
            headers = [
                "TradDt", "Sgmt", "FinInstrmTp", "ISIN", "TckrSymb", "SctySrs",
                "OpnPric", "HghPric", "LwPric", "ClsPric", "PrvsClsgPric",
                "TtlTradgVol", "TtlTrfVal", "TtlNbOfTxsExctd",
            ]
            records = [
                ["2026-12-10", "CM", "STK", "INE000A01000", "AAA", "BL", "99", "101", "98", "100", "95", "10", "1000", "2"],
                ["2026-12-10", "CM", "STK", "INE000A01000", "AAA", "EQ", "99.50", "101", "98", "100.25", "95", "10", "1000.50", "2"],
            ]
            with path.open("w", newline="", encoding="utf-8") as stream:
                writer = csv.writer(stream)
                writer.writerow(headers)
                writer.writerows(records)
            universe = {"INE000A01000": {"nse_series": "EQ"}}
            quotes = listed_import.exchange_quotes(path, "NSE", universe)
            self.assertEqual(len(quotes), 1)
            self.assertEqual(quotes[0]["close_paise"], "10025")
            self.assertEqual(quotes[0]["turnover_paise"], "100050")
            self.assertEqual(quotes[0]["volume"], "10")


if __name__ == "__main__":
    unittest.main()
