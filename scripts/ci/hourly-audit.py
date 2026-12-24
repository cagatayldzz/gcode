#!/usr/bin/env python3
"""Audit main using lightweight deterministic checks and maintain actionable GitHub issues."""

import json
import os
from pathlib import Path
import re
import subprocess
import sys
from urllib.error import HTTPError, URLError
from urllib.parse import quote
from urllib.request import Request, urlopen

ROOT = Path(__file__).resolve().parents[2]
REPOSITORY = os.environ["REPOSITORY"]
TOKEN = os.environ["GH_TOKEN"]
RUN_URL = os.environ["AUDIT_RUN_URL"]
BASE = "https://api.github.com"
MARKER = "<!-- hourly-audit:"
MAX_NEW = 5


def api(method, path, payload=None):
    """Call GitHub with a bounded timeout and fail closed on API errors."""
    body = json.dumps(payload).encode() if payload is not None else None
    headers = {
        "Authorization": f"Bearer {TOKEN}",
        "Accept": "application/vnd.github+json",
        "X-GitHub-Api-Version": "2022-11-28",
        "User-Agent": "gcode-hourly-audit",
    }
    if body is not None:
        headers["Content-Type"] = "application/json"
    request = Request(BASE + path, headers=headers, data=body, method=method)
    with urlopen(request, timeout=25) as response:
        return json.load(response)


def issue_list():
    """Read all issue pages so older open findings are also considered."""
    issues = []
    page = 1
    while True:
        batch = api("GET", f"/repos/{REPOSITORY}/issues?state=all&per_page=100&page={page}")
        issues.extend(item for item in batch if "pull_request" not in item)
        if len(batch) < 100:
            break
        page += 1
    return issues


def recent_runs():
    """Read completed CI and security runs for main without rerunning full builds hourly."""
    result = {}
    for workflow in ("ci.yml", "security.yml"):
        path = f"/repos/{REPOSITORY}/actions/workflows/{workflow}/runs?branch=main&status=completed&per_page=10"
        runs = api("GET", path)["workflow_runs"]
        result[workflow] = next((run for run in runs if run["event"] == "push"), None)
    return result


def command(args, cwd=ROOT):
    """Run a read-only check and retain its exit status and short diagnostic."""
    try:
        completed = subprocess.run(args, cwd=cwd, capture_output=True, text=True, timeout=90, check=False)
        return completed.returncode, (completed.stdout + "\n" + completed.stderr)[-4000:]
    except (OSError, subprocess.TimeoutExpired) as error:
        return 2, str(error)


def make_finding(key, priority, category, title, why, evidence, tasks, done, path=None):
    """Create a stable finding identity and the existing issue layout."""
    return {
        "key": key,
        "priority": priority,
        "category": category,
        "title": f"[{priority}] {title}",
        "why": why,
        "evidence": evidence,
        "tasks": tasks,
        "done": done,
        "path": path,
    }


def collect_findings():
    """Collect only reproducible findings with a concrete remediation path."""
    findings = []
    sha = command(["git", "rev-parse", "HEAD"])[1].strip()
    print(f"Audited main commit: {sha}")
    status, output = command(["git", "diff", "--check", "HEAD^", "HEAD"])
    # Shallow clones often have no HEAD^; validate the current index directly instead.
    status, output = command(["git", "diff-tree", "--check", "--root", "-r", "HEAD"])
    if status != 0 and "unknown option" not in output.lower():
        findings.append(make_finding(
            "git-whitespace", "P3", "enhancement", "Repository: fix whitespace errors in main",
            "Committed whitespace errors can create avoidable diffs and parser problems.",
            f"Commit: \`{sha}\`\n\n\`\`\`text\n{output[:1500]}\n\`\`\`",
            ["Correct the reported lines.", "Add or improve automated whitespace validation."],
            "The main checkout passes git whitespace checks.",
        ))

    for folder in ("apps", "crates", "extensions"):
        root = ROOT / folder
        if not root.is_dir():
            continue
        # Search only project-owned source/config and avoid dependencies or generated output.
        for path in root.rglob("*"):
            if not path.is_file() or path.suffix not in {".rs", ".ts", ".tsx", ".js", ".jsx"}:
                continue
            if any(segment in {"node_modules", "target", "dist", "build", ".next"} for segment in path.parts):
                continue
            if path.stat().st_size > 350_000:
                continue
            relative = path.relative_to(ROOT).as_posix()
            try:
                content = path.read_text(encoding="utf-8")
            except UnicodeDecodeError:
                continue
            # Merge all occurrences into one actionable issue per file, never one per match.
            matches = []
            for number, line in enumerate(content.splitlines(), 1):
                if re.search(r"(?i)\b(?:TODO|FIXME)\b", line) and not re.search(r"(?i)\b(?:TODO|FIXME)\b.*\b(?:example|fixture)\b", line):
                    matches.append(number)
            if len(matches) >= 12:
                lines = ", ".join(map(str, matches[:18]))
                findings.append(make_finding(
                    "maintenance-" + relative, "P3", "enhancement",
                    f"Maintenance: triage accumulated TODO/FIXME comments in {relative}",
                    "A concentrated backlog of source-level markers should be triaged instead of remaining undocumented.",
                    f"[{relative}](https://github.com/{REPOSITORY}/blob/{sha}/{quote(relative)}) contains {len(matches)} TODO/FIXME markers (lines {lines}).",
                    ["Review the markers and identify obsolete ones.", "Convert actionable work into scoped issues and remove stale comments."],
                    "Remaining comments describe genuinely deferred work and link to tracked issues.",
                    relative,
                ))
    runs = recent_runs()
    for workflow, run in runs.items():
        if not run or run["conclusion"] == "success":
            continue
        if run["conclusion"] not in {"failure", "timed_out"}:
            continue
        # A recent failure is evidence of a failure, not proof of a code defect.
        findings.append(make_finding(
            f"workflow-{workflow}", "P1", "bug",
            f"CI: investigate failing {workflow} workflow on main",
            "The latest completed push workflow on main failed and needs triage before release.",
            f"Conclusion: \`{run['conclusion']}\`. [Workflow run]({run['html_url']}). Commit: \`{run['head_sha']}\`.",
            ["Inspect the failing job logs and reproduce the failure.", "Fix the root cause, or document an infrastructure-only incident.", "Confirm a new main run succeeds."],
            "The relevant workflow completes successfully on main.",
            f".github/workflows/{workflow}",
        ))
    return findings[:80]


def render(finding):
    """Format evidence, remediation and acceptance criteria consistently."""
    tasks = "\n".join("- [ ] " + task for task in finding["tasks"])
    return (
        f"{MARKER}{finding['key']} -->\n"
        f"## Why\n{finding['why']}\n\n"
        f"## Evidence\n{finding['evidence']}\n\n"
        f"## Tasks\n{tasks}\n\n"
        f"## Done when\n{finding['done']}\n\n"
        f"---\nAutomated review of the latest \`main\` checkout. "
        f"[Audit run]({RUN_URL}). Findings require human verification before changes."
    )


def main():
    """Upsert findings, avoid duplicate open issues, and enforce a per-run creation limit."""
    findings = collect_findings()
    existing = issue_list()
    labels = {entry["name"] for entry in api("GET", f"/repos/{REPOSITORY}/labels?per_page=100")}
    created = updated = skipped = 0
    for finding in findings:
        exact = [item for item in existing if f"{MARKER}{finding['key']} -->" in (item.get("body") or "")]
        # Existing human-written issues also take precedence, so don't make a second issue.
        title_prefix = finding["title"].split(":")[0]
        similar = [
            item for item in existing
            if item["state"] == "open" and (
                item["title"] == finding["title"]
                or (finding["path"] and finding["path"] in (item.get("body") or "") and
                    item["title"].startswith(title_prefix))
            )
        ]
        if similar and not exact:
            skipped += 1
            continue
        body = render(finding)
        if exact:
            item = exact[0]
            if item["state"] == "open" and item.get("body") != body:
                # Only update bot-owned issues; preserve human additions.
                if (item.get("user") or {}).get("type") == "Bot":
                    api("PATCH", f"/repos/{REPOSITORY}/issues/{item['number']}", {"body": body})
                    updated += 1
            else:
                skipped += 1
            continue
        if created >= MAX_NEW:
            skipped += 1
            continue
        tags = [finding["category"]]
        if finding["path"] and finding["path"].endswith(".rs"):
            tags.append("rust")
        if finding["path"] and finding["path"].endswith(".yml"):
            tags.append("github_actions")
        tags = [tag for tag in tags if tag in labels]
        api("POST", f"/repos/{REPOSITORY}/issues", {
            "title": finding["title"], "body": body, "labels": tags,
        })
        created += 1
    report = f"### Hourly audit\n- Findings: {len(findings)}\n- Created: {created}\n- Updated: {updated}\n- Skipped: {skipped}\n"
    print(report)
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as summary:
            summary.write(report)


if __name__ == "__main__":
    try:
        main()
    except (HTTPError, URLError, KeyError, ValueError) as error:
        print(f"Audit did not finish: {error}", file=sys.stderr)
        sys.exit(1)
