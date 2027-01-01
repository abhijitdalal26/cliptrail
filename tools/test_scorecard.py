from io import StringIO
import unittest
from scorecard import FIELDS, summarize


class Scorecard(unittest.TestCase):
    def rows(self, data):
        return list(summarize(StringIO(",".join(FIELDS) + "\n" + data)))

    def test_trials(self):
        rows = self.rows("windows,mid,paste,3,0,1,10\nwindows,mid,paste,7,0,3,15\nwindows,mid,paste,0,1,2,12")
        self.assertIn(["windows", "mid", "paste", 3, 1, 5, 7, 2, 15], rows)
        self.assertEqual(sum(r[3] == "untested" for r in rows), 19)

    def test_no_diagnostics_or_bodies(self):
        for bad in ("windows,mid,paste,3,0,0,0,extra", "other,mid,paste,3,0,0,0", "android,low,wake,nan,0,0,0"):
            with self.assertRaises(ValueError):
                self.rows(bad)
