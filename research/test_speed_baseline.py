"""The speed recording's summary and its comparison of two recordings."""
from pathlib import Path
import subprocess
import sys
import unittest

REPOSITORY = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(REPOSITORY / "scripts"))
from speed_baseline import BASELINE, compare, summary, timings, verdict


def timing(median, spread):
    return {"median_ms": median, "spread_ms": spread}


def recording(cases, **changes):
    return {"cases": cases, "commit": "0123456789abcdef", "cpu": "Example CPU", "dudel_version": "1.2.3",
            "repeats": 9, "source_changed_since_commit": False, "threads": 8} | changes


class SpeedBaselineTests(unittest.TestCase):
    def test_only_speed_lines_are_read(self):
        output = "plain layer: 90 dabs, 1.23 ms per dab\nspeed\tpainting/plain layer/one dab\t1.2300\nother\t1\t2\n"
        self.assertEqual(timings(output), {"painting/plain layer/one dab": 1.23})

    def test_one_interrupted_repeat_changes_neither_median_nor_spread(self):
        steady = summary([{"b": 10.0, "a": value} for value in (1.0, 1.1, 1.2, 1.3, 1.4)])
        interrupted = summary([{"b": 10.0, "a": value} for value in (1.0, 1.1, 1.2, 1.3, 90.0)])
        self.assertEqual(steady, interrupted)
        self.assertEqual(steady, {"a": timing(1.2, 0.2), "b": timing(10.0, 0.0)})
        self.assertEqual(list(steady), ["a", "b"])

    def test_repeats_must_cover_the_same_cases(self):
        with self.assertRaises(ValueError):
            summary([{"a": 1.0}, {"b": 1.0}])

    def test_a_change_must_pass_both_the_spread_and_five_percent(self):
        # Steady repeats: 5% decides.
        self.assertEqual(verdict(timing(10, 0.1), timing(10.4, 0.1)), "same")
        self.assertEqual(verdict(timing(10, 0.1), timing(10.6, 0.1)), "slower")
        self.assertEqual(verdict(timing(10, 0.1), timing(9.4, 0.1)), "faster")
        # Unsteady repeats on either side: the added spreads decide.
        self.assertEqual(verdict(timing(10, 1), timing(12, 1.5)), "same")
        self.assertEqual(verdict(timing(10, 1), timing(13, 1.5)), "slower")
        self.assertEqual(verdict(timing(10, 1.5), timing(7, 1)), "faster")

    def test_report_names_moved_missing_and_new_cases(self):
        old = recording({"dab": timing(10, 0.1), "dry": timing(4, 0.1), "gone": timing(1, 0), "still": timing(5, 0.1)})
        new = recording({"dab": timing(15, 0.1), "dry": timing(2, 0.1), "added": timing(1, 0), "still": timing(5, 0.1)},
                        source_changed_since_commit=True)
        report = "\n".join(compare(old, new))
        self.assertNotIn("WARNING", report)
        self.assertIn("Slower: 1\n  dab: 10.000 to 15.000 ms (+50%)", report)
        self.assertIn("Faster: 1\n  dry: 4.000 to 2.000 ms (-50%)", report)
        self.assertIn("Within the noise: 1", report)
        self.assertIn("Only in the old recording:\n  gone", report)
        self.assertIn("Only in the new recording:\n  added", report)
        self.assertIn("new: Dudel 1.2.3 at 0123456789, with uncommitted source changes", report)

    def test_different_processors_are_warned_about_first(self):
        old = recording({"dab": timing(10, 0.1)})
        for changes in ({"cpu": "Another CPU"}, {"threads": 16}):
            self.assertTrue(compare(old, recording(old["cases"], **changes))[0].startswith("WARNING"), changes)

    def test_git_takes_the_baseline_but_no_other_measurement(self):
        def ignored(path):
            return subprocess.run(["git", "check-ignore", "-q", "--no-index", str(path)], cwd=REPOSITORY).returncode
        if ignored(BASELINE) == 128:
            self.skipTest("not a git checkout")
        self.assertEqual(ignored(BASELINE), 1)
        self.assertEqual(ignored(BASELINE.with_name("other.json")), 0)


if __name__ == "__main__":
    unittest.main()
