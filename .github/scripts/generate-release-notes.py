#!/usr/bin/env python3
"""Generate GitHub Release notes from CHANGELOG.md with conventional-commit fallback."""

from __future__ import annotations

import argparse
import re
import subprocess
import sys
from pathlib import Path

SECTION_ORDER = [
    "What's New",
    "Bug Fixes",
    "Documentation",
    "Build & Maintenance",
    "Other Updates",
]

LINK_DEF_RE = re.compile(r"^\[[^\]]+\]:\s+https?://")
BOLD_BULLET_HEADING_RE = re.compile(r"^[-*]\s+\*\*(.+?):?\*\*:?(?:\s+.*)?$")
CONVENTIONAL_PREFIX_RE = re.compile(
    r"^(?:feat|fix|docs|ci|build|chore|refactor|perf|style|test|revert)(?:\([^)]+\))?!?:\s*",
    re.IGNORECASE,
)


def run_git(*args: str) -> str:
    res = subprocess.run(
        ["git", *args],
        check=False,
        capture_output=True,
        text=True,
        encoding="utf-8",
    )
    if res.returncode != 0:
        return ""
    return res.stdout.strip()


def extract_changelog_section(changelog_path: Path, tag: str) -> str | None:
    if not changelog_path.is_file():
        return None
    version = tag.lstrip("v")
    heading_re = re.compile(
        rf"^##\s+\[?v?{re.escape(version)}\]?(?:\s|$|-)", re.IGNORECASE
    )
    lines = changelog_path.read_text(encoding="utf-8").splitlines()
    start_idx: int | None = None
    for idx, line in enumerate(lines):
        if heading_re.match(line):
            start_idx = idx + 1
            break
    if start_idx is None:
        return None

    body_lines: list[str] = []
    for line in lines[start_idx:]:
        if line.startswith("## ") or LINK_DEF_RE.match(line):
            break
        body_lines.append(line)

    body = "\n".join(body_lines).strip()
    return body or None


def condense_release_notes(notes: str) -> str:
    sections: list[tuple[str | None, list[str]]] = []
    current_heading: str | None = None
    current_bullets: list[str] = []

    def flush() -> None:
        if current_bullets:
            sections.append((current_heading, current_bullets.copy()))

    for raw_line in notes.splitlines():
        line = raw_line.strip()
        if not line:
            continue
        if line.startswith("### ") or line.startswith("#### "):
            flush()
            current_heading = line
            current_bullets = []
            continue

        bold_match = BOLD_BULLET_HEADING_RE.match(line)
        if bold_match:
            heading = bold_match.group(1).rstrip(":").strip()
            if heading:
                current_bullets.append(f"- {heading}")
            continue

        if line.startswith("- ") or line.startswith("* "):
            text = line[2:].strip()
            if text:
                current_bullets.append(f"- {text}")

    flush()

    parts: list[str] = []
    for heading, bullets in sections:
        if heading:
            parts.append(heading + "\n" + "\n".join(bullets))
        else:
            parts.append("\n".join(bullets))
    return "\n\n".join(parts)


def find_previous_tag(tag: str) -> str | None:
    all_tags = [t.strip() for t in run_git("tag", "--list", "v*", "--sort=-v:refname").splitlines() if t.strip()]
    tag_exists = bool(run_git("rev-parse", "--verify", "--quiet", f"refs/tags/{tag}"))

    if tag_exists:
        for candidate in all_tags:
            if candidate == tag:
                continue
            check = subprocess.run(
                ["git", "merge-base", "--is-ancestor", candidate, tag],
                check=False,
                capture_output=True,
            )
            if check.returncode == 0:
                return candidate
        return None

    for candidate in all_tags:
        if candidate != tag:
            return candidate
    return None


def classify_commit(subject: str) -> str:
    lower = subject.lower()
    if lower.startswith(("feat:", "feat(")):
        return "What's New"
    if lower.startswith(("fix:", "fix(")):
        return "Bug Fixes"
    if lower.startswith(("docs:", "docs(")):
        return "Documentation"
    if lower.startswith(
        ("ci:", "ci(", "build:", "build(", "chore:", "chore(", "refactor:", "refactor(", "test:", "test(")
    ):
        return "Build & Maintenance"
    return "Other Updates"


def humanize_subject(subject: str) -> str:
    cleaned = CONVENTIONAL_PREFIX_RE.sub("", subject).strip()
    if not cleaned:
        return subject.strip()
    return cleaned[0].upper() + cleaned[1:]


def build_commit_fallback(tag: str, prev_tag: str | None) -> str:
    tag_exists = bool(run_git("rev-parse", "--verify", "--quiet", f"refs/tags/{tag}"))
    end_ref = tag if tag_exists else "HEAD"
    rev_range = f"{prev_tag}..{end_ref}" if prev_tag else end_ref
    raw = run_git("log", "--no-merges", "--format=%h%x09%s", rev_range)
    if not raw:
        return f"Release {tag}."

    grouped: dict[str, list[str]] = {k: [] for k in SECTION_ORDER}
    for line in raw.splitlines():
        if "\t" not in line:
            continue
        sha, subject = line.split("\t", 1)
        category = classify_commit(subject)
        readable = humanize_subject(subject)
        grouped[category].append(f"- {readable} ({sha})")

    parts: list[str] = []
    for section in SECTION_ORDER:
        entries = grouped[section]
        if entries:
            parts.append(f"### {section}\n" + "\n".join(entries))
    return "\n\n".join(parts) if parts else f"Release {tag}."


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tag", required=True, help="Release tag (e.g. v0.2.0)")
    parser.add_argument("--repo", required=True, help="GitHub repo slug (owner/name)")
    parser.add_argument(
        "--changelog", default="CHANGELOG.md", help="Path to CHANGELOG.md"
    )
    parser.add_argument("--output", required=True, help="Output markdown file path")
    args = parser.parse_args()

    tag = args.tag.strip()
    repo = args.repo.strip()
    changelog_path = Path(args.changelog)
    prev_tag = find_previous_tag(tag)

    notes = extract_changelog_section(changelog_path, tag)
    if notes:
        notes = condense_release_notes(notes)
    if not notes:
        notes = build_commit_fallback(tag, prev_tag)

    sections = [notes.rstrip()]
    if prev_tag:
        compare_url = f"https://github.com/{repo}/compare/{prev_tag}...{tag}"
        if compare_url not in notes:
            sections.append(f"**Full Changelog**: {compare_url}")

    sections.append(
        "---\n\n"
        f"Free code signing provided by [SignPath.io](https://signpath.io), "
        f"certificate by [SignPath Foundation](https://signpath.org). "
        f"See the [Code Signing Policy](https://github.com/{repo}#code-signing-policy)."
    )

    out_path = Path(args.output)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text("\n\n".join(sections) + "\n", encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main())
