from pathlib import Path
import sys
import unittest


sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import ci_plan


class CiPlanTests(unittest.TestCase):
    def test_docs_only_skips_all_owners(self):
        plan = ci_plan.plan_for_paths(["README.md", "docs/contributing/ci.md"], event="pull_request")
        for owner in ci_plan.ALL_OWNERS:
            self.assertFalse(getattr(plan, owner), owner)
        self.assertIn("docs-only", plan.reason)

    def test_workflow_change_runs_workflow_analysis_only(self):
        plan = ci_plan.plan_for_paths([".github/workflows/release.yml"], event="pull_request")
        self.assertTrue(plan.workflow)
        self.assertFalse(plan.core)
        self.assertFalse(plan.python)
        self.assertFalse(plan.wasm)

    def test_ci_workflow_change_runs_workflow_lints_and_core(self):
        plan = ci_plan.plan_for_paths([".github/workflows/ci.yml"], event="pull_request")
        self.assertTrue(plan.workflow)
        self.assertTrue(plan.lints)
        self.assertTrue(plan.core)
        self.assertFalse(plan.bevy)

    def test_binding_changes_are_scoped_to_their_owner_plus_lints(self):
        py_plan = ci_plan.plan_for_paths(["bindings/baozi-python/src/lib.rs"], event="pull_request")
        self.assertTrue(py_plan.lints)
        self.assertTrue(py_plan.python)
        self.assertFalse(py_plan.core)
        self.assertFalse(py_plan.wasm)
        self.assertFalse(py_plan.bevy)

        wasm_plan = ci_plan.plan_for_paths(["bindings/baozi-wasm/src/lib.rs"], event="pull_request")
        self.assertTrue(wasm_plan.lints)
        self.assertTrue(wasm_plan.wasm)
        self.assertFalse(wasm_plan.python)
        self.assertFalse(wasm_plan.core)

        bevy_plan = ci_plan.plan_for_paths(["integrations/baozi-bevy/src/lib.rs"], event="pull_request")
        self.assertTrue(bevy_plan.lints)
        self.assertTrue(bevy_plan.bevy)
        self.assertFalse(bevy_plan.core)

    def test_crate_change_fans_out_to_all_consumers_except_workflow_lint(self):
        plan = ci_plan.plan_for_paths(["crates/baozi-core/src/lib.rs"], event="pull_request")
        self.assertTrue(plan.lints)
        self.assertTrue(plan.core)
        self.assertTrue(plan.python)
        self.assertTrue(plan.wasm)
        self.assertTrue(plan.bevy)
        self.assertTrue(plan.web)
        self.assertFalse(plan.workflow)

    def test_shared_root_or_merge_group_selects_all_owners(self):
        for plan in (
            ci_plan.plan_for_paths(["Cargo.toml"], event="pull_request"),
            ci_plan.plan_for_paths(["README.md"], event="merge_group"),
            ci_plan.plan_for_paths([], event="workflow_dispatch"),
        ):
            for owner in ci_plan.ALL_OWNERS:
                self.assertTrue(getattr(plan, owner), owner)


if __name__ == "__main__":
    unittest.main()
