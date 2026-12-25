#!/usr/bin/env python3
"""Generate a Tauri v2 updater manifest (latest.json) for GitHub Releases."""

from __future__ import annotations

import argparse
import json
import re
import sys
from datetime import datetime, timezone
from pathlib import Path
from typing import Any
from urllib.parse import quote


def normalize_version(version: str) -> str:
    """Strip a leading 'v'/'V' from a release tag or version string."""
    cleaned = version.strip().lstrip("vV")
    if not cleaned:
        raise ValueError(f"Version cannot be empty: {version!r}")
    return cleaned


def normalize_github_asset_name(asset_path: str) -> str:
    """Normalize an installer filename to match GitHub Releases download URLs.

    When an asset whose filename contains spaces (such as
    ``Pixel Mirror_0.2.1_x64-setup.exe`` or ``Pixel Mirror_0.2.1_x64_en-US.msi``)
    is uploaded to GitHub Releases, GitHub automatically replaces spaces and
    other characters outside ``[A-Za-z0-9._-]`` with dots (e.g.
    ``Pixel.Mirror_0.2.1_x64-setup.exe``) and collapses consecutive dots in the
    hosted asset name and ``releases/download/<tag>/<name>`` URL.
    """
    basename = Path(asset_path.replace("\\", "/")).name.strip()
    if not basename:
        raise ValueError(f"Asset filename cannot be empty: {asset_path!r}")
    normalized = re.sub(r"[^A-Za-z0-9._-]+", ".", basename)
    normalized = re.sub(r"\.{2,}", ".", normalized).strip(".")
    if not normalized:
        raise ValueError(f"Asset filename normalized to empty string: {asset_path!r}")
    return normalized


def load_asset_map(asset_map_path: Path) -> dict[str, str]:
    """Load an optional mapping of local filenames to GitHub asset URLs or names.

    Supports either a flat ``{"local_name": "url_or_name"}`` JSON object or the
    ``{"assets": [{"name": ..., "url": ...}]}`` shape emitted by
    ``gh release view --json assets``.
    """
    raw = json.loads(asset_map_path.read_text(encoding="utf-8"))
    if isinstance(raw, dict) and isinstance(raw.get("assets"), list):
        mapping: dict[str, str] = {}
        for item in raw["assets"]:
            if not isinstance(item, dict):
                continue
            name = item.get("name")
            url = item.get("url") or item.get("browser_download_url")
            if isinstance(name, str) and isinstance(url, str):
                mapping[name] = url
        return mapping
    if isinstance(raw, dict):
        return {str(k): str(v) for k, v in raw.items()}
    raise ValueError(f"Unsupported asset map format in {asset_map_path}")


def build_asset_url(
    repo: str,
    tag: str,
    asset_path: str,
    asset_map: dict[str, str] | None = None,
) -> str:
    """Build the GitHub Releases download URL for an installer asset."""
    clean_repo = repo.strip().strip("/")
    clean_tag = tag.strip()
    if not clean_repo or "/" not in clean_repo:
        raise ValueError(f"Repository must be in 'owner/name' format: {repo!r}")
    if not clean_tag:
        raise ValueError(f"Release tag cannot be empty: {tag!r}")

    basename = Path(asset_path.replace("\\", "/")).name.strip()
    normalized = normalize_github_asset_name(asset_path)

    if asset_map:
        mapped = asset_map.get(basename) or asset_map.get(normalized)
        if mapped:
            if mapped.startswith(("http://", "https://")):
                return mapped
            return (
                f"https://github.com/{clean_repo}/releases/download/"
                f"{quote(clean_tag, safe='._-')}/{quote(mapped, safe='._-')}"
            )

    return (
        f"https://github.com/{clean_repo}/releases/download/"
        f"{quote(clean_tag, safe='._-')}/{quote(normalized, safe='._-')}"
    )


def read_signature(sig_path: Path) -> str:
    """Read and validate a Tauri minisign .sig file."""
    if not sig_path.is_file():
        raise FileNotFoundError(f"Signature file not found: {sig_path}")
    signature = sig_path.read_text(encoding="utf-8").strip()
    if not signature:
        raise ValueError(f"Signature file is empty: {sig_path}")
    return signature


def read_notes(notes_path: Path | None) -> str:
    """Read optional release notes markdown/text."""
    if notes_path is None:
        return ""
    if not notes_path.is_file():
        raise FileNotFoundError(f"Notes file not found: {notes_path}")
    return notes_path.read_text(encoding="utf-8").strip()


def utc_now_iso8601() -> str:
    """Return the current UTC timestamp in RFC 3339 / ISO-8601 format."""
    return datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def build_manifest(
    *,
    version: str,
    tag: str,
    repo: str,
    nsis_exe: str | None = None,
    nsis_sig: Path | None = None,
    msi: str | None = None,
    msi_sig: Path | None = None,
    notes_file: Path | None = None,
    asset_map: dict[str, str] | None = None,
    pub_date: str | None = None,
) -> dict[str, Any]:
    """Construct the Tauri v2 updater manifest dictionary."""
    if bool(nsis_exe) != bool(nsis_sig):
        raise ValueError("--nsis-exe and --nsis-sig must be provided together.")
    if bool(msi) != bool(msi_sig):
        raise ValueError("--msi and --msi-sig must be provided together.")
    if not nsis_exe and not msi:
        raise ValueError(
            "At least one installer pair (--nsis-exe/--nsis-sig or --msi/--msi-sig) is required."
        )

    clean_version = normalize_version(version)
    notes = read_notes(notes_file)
    resolved_pub_date = pub_date.strip() if pub_date else utc_now_iso8601()

    platforms: dict[str, dict[str, str]] = {}

    if nsis_exe and nsis_sig:
        platforms["windows-x86_64-nsis"] = {
            "signature": read_signature(nsis_sig),
            "url": build_asset_url(repo, tag, nsis_exe, asset_map=asset_map),
        }

    if msi and msi_sig:
        platforms["windows-x86_64-msi"] = {
            "signature": read_signature(msi_sig),
            "url": build_asset_url(repo, tag, msi, asset_map=asset_map),
        }

    # Generic Windows fallback key points to NSIS when available, else MSI.
    fallback = platforms.get("windows-x86_64-nsis") or platforms["windows-x86_64-msi"]
    platforms["windows-x86_64"] = dict(fallback)

    return {
        "version": clean_version,
        "notes": notes,
        "pub_date": resolved_pub_date,
        "platforms": platforms,
    }


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--version", required=True, help="Release version (e.g. v0.2.1 or 0.2.1)"
    )
    parser.add_argument("--tag", required=True, help="Release tag (e.g. v0.2.1)")
    parser.add_argument("--repo", required=True, help="GitHub repo slug (owner/name)")
    parser.add_argument("--nsis-exe", help="Path or filename of the NSIS .exe installer")
    parser.add_argument("--nsis-sig", help="Path to the NSIS .exe.sig signature file")
    parser.add_argument("--msi", help="Path or filename of the MSI .msi installer")
    parser.add_argument("--msi-sig", help="Path to the MSI .msi.sig signature file")
    parser.add_argument(
        "--notes-file", help="Optional path to release notes markdown file"
    )
    parser.add_argument(
        "--asset-map",
        help="Optional JSON file mapping local filenames to exact GitHub asset URLs or names",
    )
    parser.add_argument(
        "--pub-date",
        help="Optional ISO-8601 UTC publish date override (defaults to current UTC time)",
    )
    parser.add_argument("--output", required=True, help="Output latest.json file path")
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)

    asset_map = load_asset_map(Path(args.asset_map)) if args.asset_map else None
    manifest = build_manifest(
        version=args.version,
        tag=args.tag,
        repo=args.repo,
        nsis_exe=args.nsis_exe,
        nsis_sig=Path(args.nsis_sig) if args.nsis_sig else None,
        msi=args.msi,
        msi_sig=Path(args.msi_sig) if args.msi_sig else None,
        notes_file=Path(args.notes_file) if args.notes_file else None,
        asset_map=asset_map,
        pub_date=args.pub_date,
    )

    out_path = Path(args.output)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(
        json.dumps(manifest, indent=2, ensure_ascii=False) + "\n",
        encoding="utf-8",
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
