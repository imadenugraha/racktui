#!/usr/bin/env python3
"""RustSec advisory gate entry point for Racktui.

Exit codes:
  0  pass (no vulnerabilities; warnings and ignored advisories are reported)
  1  vulnerabilities found
  2  infrastructure/tool/database failure (fail closed)
"""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import tempfile
import tomllib
from datetime import datetime, timedelta, timezone
from pathlib import Path


EXIT_PASS = 0
EXIT_VULNERABLE = 1
EXIT_INFRASTRUCTURE = 2
MAX_ADVISORY_DB_AGE_DAYS = 7
SCHEMA_VERSION = 1
SUMMARY_TITLE = "## RustSec security advisory audit"
UNKNOWN = "unknown"
NONE_PATCHED = "none listed"


class GateError(Exception):
    """Infrastructure, tool, policy, or advisory database failure."""


def parse_args(argv: list[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description="Run the RustSec security advisory gate.")
    parser.add_argument("--lockfile", default="Cargo.lock")
    parser.add_argument("--db")
    parser.add_argument("--offline", action="store_true")
    parser.add_argument("--summary")
    parser.add_argument("--report")
    return parser.parse_args(argv)


def write_summary(path: str | None, markdown: str) -> str | None:
    if not path:
        return None
    try:
        with open(path, "a", encoding="utf-8") as handle:
            handle.write(markdown + "\n")
    except OSError as exc:
        return f"failed to write summary {path}: {exc}"
    return None


def write_report(path: str | None, document: dict) -> str | None:
    if not path:
        return None
    try:
        with open(path, "w", encoding="utf-8") as handle:
            json.dump(document, handle, indent=2, sort_keys=True)
            handle.write("\n")
    except OSError as exc:
        return f"failed to write report {path}: {exc}"
    return None


def advisory_metadata(entry: dict) -> dict:
    advisory = entry.get("advisory")
    return advisory if isinstance(advisory, dict) else {}


def normalize_finding(
    entry: dict,
    kind: str | None = None,
    ignore_ids: frozenset[str] = frozenset(),
) -> dict:
    advisory = advisory_metadata(entry)
    package = entry.get("package") if isinstance(entry.get("package"), dict) else {}
    versions = entry.get("versions") if isinstance(entry.get("versions"), dict) else {}
    patched = versions.get("patched") if isinstance(versions.get("patched"), list) else []
    finding_id = str(advisory.get("id", UNKNOWN))
    ignored = finding_id in ignore_ids and finding_id != UNKNOWN
    finding = {
        "id": finding_id,
        "crate": str(package.get("name") or advisory.get("package") or UNKNOWN),
        "version": str(package.get("version", UNKNOWN)),
        "patched": [str(item) for item in patched],
        "title": str(advisory.get("title", "")),
        "ignored": ignored,
    }
    if ignored:
        finding["status"] = "ignored"
    if kind is not None:
        finding["kind"] = kind
    return finding


def collect_findings(
    report: dict, ignore_ids: frozenset[str]
) -> tuple[list[dict], list[dict], list[dict]]:
    vulnerabilities: list[dict] = []
    warnings: list[dict] = []
    ignored: list[dict] = []

    def classify(entry: object, kind: str | None = None) -> None:
        if not isinstance(entry, dict):
            return
        finding = normalize_finding(entry, kind, ignore_ids)
        if finding["ignored"]:
            ignored.append(finding)
        elif kind is None:
            vulnerabilities.append(finding)
        else:
            warnings.append(finding)

    for entry in report["vulnerabilities"]["list"]:
        classify(entry)
    raw_warnings = report.get("warnings")
    if not isinstance(raw_warnings, dict):
        raw_warnings = {}
    for kind in sorted(raw_warnings):
        entries = raw_warnings[kind]
        if not isinstance(entries, list):
            continue
        for entry in entries:
            classify(entry, str(kind))
    return vulnerabilities, warnings, ignored


def load_ignore_policy(lockfile: Path) -> frozenset[str]:
    candidates = [
        lockfile.parent / ".cargo" / "audit.toml",
        Path.cwd() / ".cargo" / "audit.toml",
    ]
    policy_path = next((path for path in candidates if path.is_file()), None)
    if policy_path is None:
        return frozenset()
    try:
        with open(policy_path, "rb") as handle:
            policy = tomllib.load(handle)
    except (OSError, tomllib.TOMLDecodeError) as exc:
        raise GateError(f"failed to read advisory policy {policy_path}: {exc}") from exc
    advisories = policy.get("advisories")
    if advisories is None:
        return frozenset()
    if not isinstance(advisories, dict):
        raise GateError(
            f"invalid advisory policy in {policy_path}: [advisories] must be a table"
        )
    ignore = advisories.get("ignore", [])
    if ignore is None:
        ignore = []
    if not isinstance(ignore, list) or not all(
        isinstance(item, str) and item.strip() for item in ignore
    ):
        raise GateError(
            f"invalid advisory policy in {policy_path}: "
            "[advisories].ignore must be a list of advisory IDs"
        )
    return frozenset(item.strip() for item in ignore)


def markdown_cell(value: object) -> str:
    return str(value).replace("|", "\\|").replace("\n", " ")


def single_line(text: str, limit: int = 1000) -> str:
    compact = " ".join(text.split())
    return compact[:limit]


def inspect_git_database(db_path: Path) -> dict:
    try:
        commit_result = subprocess.run(
            ["git", "-C", str(db_path), "rev-parse", "--verify", "HEAD^{commit}"],
            capture_output=True,
            text=True,
            errors="replace",
        )
        updated_result = subprocess.run(
            ["git", "-C", str(db_path), "show", "-s", "--format=%cI", "HEAD"],
            capture_output=True,
            text=True,
            errors="replace",
        )
    except OSError as exc:
        raise GateError(f"failed to inspect advisory database metadata: {exc}") from exc

    commit = commit_result.stdout.strip()
    updated = updated_result.stdout.strip()
    if (
        commit_result.returncode != 0
        or updated_result.returncode != 0
        or not commit
        or not updated
    ):
        detail = single_line(
            commit_result.stderr
            or updated_result.stderr
            or "no git HEAD commit metadata"
        )
        raise GateError(
            f"cannot determine advisory database version metadata for {db_path}: {detail}"
        )
    if len(commit) != 40 or any(char not in "0123456789abcdef" for char in commit.lower()):
        raise GateError(
            f"invalid advisory database commit metadata for {db_path}: {commit!r}"
        )
    try:
        datetime.fromisoformat(updated)
    except ValueError as exc:
        raise GateError(
            f"invalid advisory database update timestamp for {db_path}: {updated!r}"
        ) from exc
    return {"last-commit": commit, "last-updated": updated}


def prepare_offline_database(db_arg: str | None) -> tuple[Path, dict]:
    if not db_arg:
        raise GateError(
            "offline mode requires --db pointing at a local advisory database snapshot"
        )
    db_path = Path(db_arg).expanduser().resolve()
    if not db_path.is_dir():
        raise GateError(f"local advisory database not found: {db_path}")
    metadata = inspect_git_database(db_path)
    updated = datetime.fromisoformat(metadata["last-updated"])
    if updated.tzinfo is None:
        updated = updated.replace(tzinfo=timezone.utc)
    age = datetime.now(timezone.utc) - updated
    if age > timedelta(days=MAX_ADVISORY_DB_AGE_DAYS):
        raise GateError(
            "local advisory database is stale: last updated "
            f"{metadata['last-updated']} is older than "
            f"{MAX_ADVISORY_DB_AGE_DAYS} days"
        )
    return db_path, metadata


def resolve_database_metadata(report: dict, offline_metadata: dict | None) -> dict:
    database = report.get("database")
    if not isinstance(database, dict):
        raise GateError("cargo audit report is missing advisory database metadata")
    count = database.get("advisory-count")
    if isinstance(count, bool) or not isinstance(count, int) or count <= 0:
        raise GateError(
            "cargo audit report has no advisory data (advisory-count must be positive)"
        )
    if offline_metadata is not None:
        return {
            "advisory-count": count,
            "last-commit": offline_metadata["last-commit"],
            "last-updated": offline_metadata["last-updated"],
        }

    commit = database.get("last-commit")
    updated = database.get("last-updated")
    if not isinstance(commit, str) or not commit.strip():
        raise GateError(
            "cargo audit report is missing non-null advisory database commit metadata"
        )
    if not isinstance(updated, str) or not updated.strip():
        raise GateError(
            "cargo audit report is missing advisory database update timestamp"
        )
    updated = updated.strip()
    try:
        datetime.fromisoformat(updated)
    except ValueError as exc:
        raise GateError(
            f"invalid advisory database update timestamp in cargo audit report: {updated!r}"
        ) from exc
    return {
        "advisory-count": count,
        "last-commit": commit.strip(),
        "last-updated": updated,
    }


def format_patched(finding: dict) -> str:
    return ", ".join(finding["patched"]) or NONE_PATCHED


def render_summary(
    database: dict,
    lockfile: dict,
    vulnerabilities: list[dict],
    warnings: list[dict],
    ignored: list[dict],
) -> str:
    if vulnerabilities:
        result = f"FAIL - {len(vulnerabilities)} vulnerability finding(s)."
    else:
        notes = []
        if warnings:
            notes.append(f"{len(warnings)} warning(s) reported")
        if ignored:
            notes.append(f"{len(ignored)} ignored advisory(ies)")
        result = "PASS - no vulnerability findings"
        if notes:
            result += f" ({'; '.join(notes)})."
        else:
            result += "."

    lines = [
        SUMMARY_TITLE,
        "",
        f"**Result:** {result}",
        "",
        f"- Lockfile dependencies: {lockfile.get('dependency-count', UNKNOWN)}",
        f"- Advisory database: {database.get('advisory-count', UNKNOWN)} advisories, "
        f"commit `{database.get('last-commit', UNKNOWN)}`, "
        f"updated `{database.get('last-updated', UNKNOWN)}`",
    ]
    if ignored:
        lines.append(f"- Ignored advisories: {len(ignored)} (reported below)")
    else:
        lines.append("- Ignored advisories: none")

    lines.extend(["", "### Vulnerabilities", ""])
    if vulnerabilities:
        lines.append("| Advisory | Crate | Installed | Patched versions |")
        lines.append("| --- | --- | --- | --- |")
        for finding in vulnerabilities:
            lines.append(
                f"| {markdown_cell(finding['id'])} | {markdown_cell(finding['crate'])} | "
                f"{markdown_cell(finding['version'])} | "
                f"{markdown_cell(format_patched(finding))} |"
            )
    else:
        lines.append("No vulnerabilities found.")

    if warnings:
        lines.extend(
            [
                "",
                "### Warnings",
                "",
                "| Kind | Advisory | Crate | Installed | Patched versions |",
                "| --- | --- | --- | --- | --- |",
            ]
        )
        for warning in warnings:
            advisory_id = warning["id"] if warning["id"] != UNKNOWN else "-"
            lines.append(
                f"| {markdown_cell(warning['kind'])} | {markdown_cell(advisory_id)} | "
                f"{markdown_cell(warning['crate'])} | {markdown_cell(warning['version'])} | "
                f"{markdown_cell(format_patched(warning))} |"
            )

    if ignored:
        lines.extend(
            [
                "",
                "### Ignored advisories",
                "",
                "| Advisory | Crate | Installed | Patched versions | Status |",
                "| --- | --- | --- | --- | --- |",
            ]
        )
        for finding in ignored:
            status = "ignored"
            if finding.get("kind"):
                status = f"ignored ({finding['kind']})"
            lines.append(
                f"| {markdown_cell(finding['id'])} | {markdown_cell(finding['crate'])} | "
                f"{markdown_cell(finding['version'])} | "
                f"{markdown_cell(format_patched(finding))} | "
                f"{markdown_cell(status)} |"
            )

    return "\n".join(lines)


def render_error_summary(error: str, lockfile: Path) -> str:
    return "\n".join(
        [
            SUMMARY_TITLE,
            "",
            "**Result:** ERROR - advisory audit could not complete "
            "(infrastructure/tool/database failure).",
            "",
            f"- Lockfile: `{lockfile}`",
            "- Advisory database: unavailable",
            "",
            "### Error",
            "",
            error,
        ]
    )


def emit_annotations(vulnerabilities: list[dict], warnings: list[dict]) -> None:
    if os.environ.get("GITHUB_ACTIONS") != "true":
        return
    for finding in vulnerabilities:
        print(
            "::error title=RustSec vulnerability "
            f"{finding['id']}::{finding['crate']} {finding['version']} installed; "
            f"patched: {format_patched(finding)}"
        )
    for warning in warnings:
        advisory_id = warning["id"] if warning["id"] != UNKNOWN else warning["kind"]
        print(
            f"::warning title=RustSec warning {advisory_id}::"
            f"{warning['crate']} {warning['version']} ({warning['kind']}); "
            f"patched: {format_patched(warning)}"
        )


def emit_error_annotation(message: str) -> None:
    if os.environ.get("GITHUB_ACTIONS") != "true":
        return
    escaped = message.replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A")
    print(
        "::error title=RustSec advisory gate infrastructure failure::" + escaped
    )


def build_report(
    *,
    status: str,
    exit_code: int,
    vulnerabilities: list[dict] | None = None,
    warnings: list[dict] | None = None,
    ignored: list[dict] | None = None,
    database: dict | None = None,
    lockfile: dict | None = None,
    tool_report: dict | None = None,
    error: str | None = None,
) -> dict:
    return {
        "schema_version": SCHEMA_VERSION,
        "status": status,
        "exit_code": exit_code,
        "vulnerabilities": vulnerabilities or [],
        "warnings": warnings or [],
        "ignored": ignored or [],
        "database": database,
        "lockfile": lockfile,
        "tool_report": tool_report,
        "error": error,
    }


def finish_infrastructure_failure(args: argparse.Namespace, lockfile: Path, message: str) -> int:
    message = single_line(message)
    summary = render_error_summary(message, lockfile)
    report_error = write_report(
        args.report,
        build_report(
            status="infrastructure_error",
            exit_code=EXIT_INFRASTRUCTURE,
            error=message,
        ),
    )
    summary_error = write_summary(args.summary, summary)
    emit_error_annotation(message)
    print(f"security advisory gate: {message}", file=sys.stderr)
    for error in (report_error, summary_error):
        if error:
            line = single_line(error)
            if line not in message:
                print(f"security advisory gate: {line}", file=sys.stderr)
    print(summary)
    return EXIT_INFRASTRUCTURE


def main(argv: list[str]) -> int:
    args = parse_args(argv)
    lockfile = Path(args.lockfile).resolve()
    if not lockfile.is_file():
        return finish_infrastructure_failure(
            args, lockfile, f"lockfile not found: {lockfile}"
        )

    try:
        ignore_ids = load_ignore_policy(lockfile)
        offline_metadata = None
        if args.offline:
            db_path, offline_metadata = prepare_offline_database(args.db)
        else:
            db_path = Path(args.db).expanduser().resolve() if args.db else None
    except GateError as exc:
        return finish_infrastructure_failure(args, lockfile, str(exc))

    command = ["cargo", "audit", "--json", "--file", str(lockfile)]
    if args.offline:
        command.extend(["--db", str(db_path), "--no-fetch"])
    elif db_path is not None:
        command.extend(["--db", str(db_path)])

    try:
        with tempfile.TemporaryDirectory(
            prefix="racktui-security-audit-"
        ) as audit_cwd:
            process = subprocess.run(
                command,
                cwd=audit_cwd,
                capture_output=True,
                text=True,
                errors="replace",
            )
    except OSError as exc:
        return finish_infrastructure_failure(
            args, lockfile, f"failed to execute cargo audit: {exc}"
        )

    stderr_text = single_line(process.stderr)
    try:
        report = json.loads(process.stdout)
    except json.JSONDecodeError as exc:
        detail = stderr_text or f"invalid JSON from cargo audit: {exc}"
        return finish_infrastructure_failure(
            args, lockfile, f"cargo audit failed without a valid report: {detail}"
        )

    if not isinstance(report, dict):
        return finish_infrastructure_failure(
            args, lockfile, "cargo audit returned an unexpected JSON report"
        )
    vulnerability_info = report.get("vulnerabilities")
    if not isinstance(vulnerability_info, dict) or not isinstance(
        vulnerability_info.get("list"), list
    ):
        return finish_infrastructure_failure(
            args, lockfile, "cargo audit report is missing vulnerability findings"
        )
    if process.returncode not in (0, 1):
        detail = stderr_text or f"exit status {process.returncode}"
        return finish_infrastructure_failure(
            args, lockfile, f"cargo audit failed: {detail}"
        )

    try:
        database = resolve_database_metadata(report, offline_metadata)
    except GateError as exc:
        return finish_infrastructure_failure(args, lockfile, str(exc))

    vulnerability_entries = vulnerability_info.get("list") or []
    if process.returncode == 1 and not any(
        isinstance(entry, dict) for entry in vulnerability_entries
    ):
        detail = stderr_text or "no vulnerability findings in report"
        return finish_infrastructure_failure(
            args,
            lockfile,
            f"cargo audit exited with status 1 without vulnerability findings: {detail}",
        )

    vulnerabilities, warnings, ignored = collect_findings(report, ignore_ids)
    exit_code = EXIT_VULNERABLE if vulnerabilities else EXIT_PASS
    status = "vulnerable" if vulnerabilities else "pass"
    summary = render_summary(
        database,
        report.get("lockfile") if isinstance(report.get("lockfile"), dict) else {},
        vulnerabilities,
        warnings,
        ignored,
    )
    report_error = write_report(
        args.report,
        build_report(
            status=status,
            exit_code=exit_code,
            vulnerabilities=vulnerabilities,
            warnings=warnings,
            ignored=ignored,
            database=database,
            lockfile=report.get("lockfile"),
            tool_report=report,
        ),
    )
    summary_error = None
    if report_error is None:
        summary_error = write_summary(args.summary, summary)
    if report_error or summary_error:
        return finish_infrastructure_failure(
            args,
            lockfile,
            "; ".join(error for error in (report_error, summary_error) if error),
        )
    emit_annotations(vulnerabilities, warnings)
    print(summary)
    return exit_code


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
