"""Check GitHub.com settings. Explicit --apply initializes a new public repository."""

import argparse
import json
import shutil
import subprocess
from pathlib import Path

REPO = "repos/YemaPT/ympt-cli"
ENVIRONMENTS = ("live-test", "release-signing")
BRANCHES = {"protected_branches": False, "custom_branch_policies": True}
ACTIONS = {
    "actions/permissions/workflow": {
        "default_workflow_permissions": "read",
        "can_approve_pull_request_reviews": False,
    },
    "actions/permissions/fork-pr-contributor-approval": {
        "approval_policy": "all_external_contributors"
    },
}
RULESET = json.loads(
    (Path(__file__).resolve().parents[1] / ".github/main-ruleset.json").read_text()
)


def api(path, method="GET", data=None):
    args = [
        "gh",
        "api",
        "--hostname",
        "github.com",
        "--method",
        method,
        REPO + ("/" + path if path else ""),
    ]
    if data is not None:
        args.extend(["--input", "-"])
    result = subprocess.run(
        args,
        check=False,
        input=json.dumps(data) if data is not None else None,
        text=True,
        capture_output=True,
        timeout=45,
    )
    if result.returncode:
        raise SystemExit(
            f"{method} {path} failed. Check gh authentication and administrator permissions."
        )
    return json.loads(result.stdout or "null")


def includes(actual, expected):
    if isinstance(expected, dict):
        return isinstance(actual, dict) and all(
            includes(actual.get(k), v) for k, v in expected.items()
        )
    return actual == expected


def check(apply=False):
    repo = api("")
    if (
        repo["full_name"].lower() != "yemapt/ympt-cli"
        or repo["private"]
        or repo["default_branch"] != "main"
        or not repo["permissions"]["admin"]
    ):
        raise SystemExit(
            "Requires admin access to the public YemaPT/ympt-cli repository with default branch main."
        )
    api("branches/main")
    missing = []
    for path, expected in ACTIONS.items():
        if not includes(api(path), expected):
            if apply:
                api(path, "PUT", expected)
            else:
                missing.append(path)
    environments = api("environments?per_page=100")
    for name in ENVIRONMENTS:
        path = "environments/" + name
        policy = path + "/deployment-branch-policies"
        if not any(e["name"] == name for e in environments["environments"]):
            if environments["total_count"] > 100:
                raise SystemExit("Too many environments to initialize automatically.")
            if apply:
                api(path, "PUT", {"deployment_branch_policy": BRANCHES})
                api(policy, "POST", {"name": "main", "type": "branch"})
            else:
                missing.append(path)
        elif not includes(api(path).get("deployment_branch_policy"), BRANCHES):
            missing.append(f"Restrict existing {name} to selected branches and tags")
        else:
            policies = api(policy)
            if policies["total_count"] != 1 or not includes(
                policies["branch_policies"][0], {"type": "branch", "name": "main"}
            ):
                missing.append(f"Restrict existing {name} to the main branch only")
    if api("codeowners/errors")["errors"]:
        missing.append("Fix CODEOWNERS on main")
    # Existing repositories may use classic protection. Never silently layer a
    # second policy over a different set of classic review requirements.
    sets = api("rulesets?per_page=100")
    matching = [s for s in sets if s["name"] == RULESET["name"]]
    if not matching and api("branches/main").get("protected"):
        current = api("branches/main/protection")
        expected = {
            "enforce_admins": {"enabled": True},
            "required_pull_request_reviews": {
                "required_approving_review_count": 0,
                "require_code_owner_review": False,
                "require_last_push_approval": False,
            },
            "required_status_checks": {
                "strict": True,
                "checks": [{"context": "ympt-ci-required", "app_id": 15368}],
            },
            "allow_force_pushes": {"enabled": False},
            "allow_deletions": {"enabled": False},
        }
        if not includes(current, expected):
            missing.append("Review existing main branch protection")
    elif not matching:
        if apply and len(sets) < 100 and not missing:
            api("rulesets", "POST", RULESET)
        else:
            missing.append("ympt-main ruleset")
    else:
        actual = api("rulesets/" + str(matching[0]["id"]))
        rules = {rule["type"]: rule for rule in actual["rules"]}
        if not includes(
            actual, {k: v for k, v in RULESET.items() if k != "rules"}
        ) or not all(includes(rules.get(r["type"]), r) for r in RULESET["rules"]):
            missing.append("Review existing ympt-main ruleset")
    return missing


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--apply", action="store_true")
    apply = parser.parse_args().apply
    if not shutil.which("gh"):
        raise SystemExit("Install GitHub CLI and authenticate with gh auth login.")
    if apply:
        check(True)
    issues = check()
    if issues:
        raise SystemExit("Outstanding settings\n" + "\n".join(issues))
    print("GitHub protections verified")
