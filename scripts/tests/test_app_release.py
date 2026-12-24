"""Platform gate tests. No network, signing key or publishing required."""
import importlib.util
import unittest
from pathlib import Path

spec = importlib.util.spec_from_file_location("check_app_release",
    Path(__file__).resolve().parents[1] / "check_app_release.py")
gate = importlib.util.module_from_spec(spec)
spec.loader.exec_module(gate)


class ReleaseGateTests(unittest.TestCase):
    def setUp(self):
        self.run_info = dict(id=19, head_sha="abc", head_branch="main", event="push",
                             run_attempt=1, status="completed", conclusion="cancelled")
        self.jobs = [dict(id=i, name=name, head_sha="abc", run_id=19, run_attempt=1,
                          status="completed", conclusion="skipped" if name in gate.OPTIONAL
                          else "success", steps=[]) for i, name in enumerate(
                              [*sorted(gate.REQUIRED), *sorted(gate.OPTIONAL), gate.MAC])]
        self.mac = self.jobs[-1]
        self.mac["conclusion"] = "cancelled"

    def check(self, mode="allow-delay"):
        return gate.select_build(self.run_info, "abc", mode, self.jobs)

    def test_explicit_opt_in_only(self):
        self.assertFalse(self.check())
        for mode in ("require", "finish", ""):
            with self.assertRaises(ValueError):
                self.check(mode)

    def test_success_includes_mac_even_when_delay_allowed(self):
        self.run_info["conclusion"] = self.mac["conclusion"] = "success"
        for mode in ("require", "allow-delay", "finish"):
            self.assertTrue(self.check(mode))

    def test_no_bypass_for_a_started_or_failed_build(self):
        self.mac["steps"] = [{"name": "Set up job"}]
        with self.assertRaises(ValueError):
            self.check()
        self.mac.update(steps=[], conclusion="failure")
        with self.assertRaises(ValueError):
            self.check()

    def test_missing_or_unhealthy_required_jobs_block(self):
        for name in gate.REQUIRED:
            job = next(j for j in self.jobs if j["name"] == name)
            for conclusion in ("skipped", "cancelled", "failure"):
                job["conclusion"] = conclusion
                with self.assertRaises(ValueError):
                    self.check()
            job["conclusion"] = "success"
        self.jobs.pop(0)
        with self.assertRaises(ValueError):
            self.check()

    def test_unrelated_or_incomplete_runs_block(self):
        for field, value in [("head_sha", "wrong"), ("head_branch", "linux"),
                             ("event", "pull_request"), ("status", "in_progress")]:
            with self.assertRaises(ValueError):
                gate.select_build(dict(self.run_info, **{field: value}), "abc", "allow-delay", self.jobs)
        self.mac["run_id"] = 20
        with self.assertRaises(ValueError):
            self.check()

    def test_rerun_reuses_original_successes_but_checks_latest_mac_result(self):
        self.run_info.update(run_attempt=2, conclusion="success")
        self.jobs.insert(0, dict(self.mac, id=22, run_attempt=2, conclusion="success"))
        self.assertTrue(self.check("finish"))
        self.run_info["conclusion"] = "failure"
        self.jobs[0]["conclusion"] = "failure"
        with self.assertRaises(ValueError):
            self.check()


if __name__ == "__main__":
    unittest.main()
