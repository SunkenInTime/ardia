import unittest

from compare import parse, rounds


class AndroidComparisonTest(unittest.TestCase):
    def test_order_balances_first_and_second(self):
        pairs = list(rounds(8))
        self.assertEqual(len(pairs), 8)
        self.assertEqual(pairs.count(("webview", "chromium")), 4)
        for i, pair in enumerate(pairs):
            self.assertEqual(set(pair), {"webview", "chromium"})
            if i:
                self.assertEqual(pair, pairs[i - 1][::-1])

    def test_requires_real_metrics_from_the_requested_package(self):
        result = ("ARDIA_MEASURE package=com.ardia.browser.webview.preview startupMs=401 loadMs=98 "
                  "frameP95Ms=17 frames=590 browserPssKiB=100000 elapsedMs=10301 deviceChargeUah=null")
        self.assertIsNone(parse(result, "webview")["deviceChargeUah"])
        self.assertEqual(parse(result, "webview")["frameP95Ms"], 17)
        for bad in ("", result.replace("webview", "chromium"), result.replace("frames=590", "frames=0"),
                    result.replace("loadMs=98", ""), result.replace("10301", "9000"), result + "\n" + result):
            with self.assertRaises(ValueError):
                parse(bad, "webview")
