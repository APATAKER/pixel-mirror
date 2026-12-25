"""Unit tests for .github/scripts/generate-release-notes.py."""

from __future__ import annotations

import importlib.util
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT_PATH = Path(__file__).resolve().parent / "generate-release-notes.py"
REPO_ROOT = Path(__file__).resolve().parents[2]
CHANGELOG_PATH = REPO_ROOT / "CHANGELOG.md"


def load_module():
    spec = importlib.util.spec_from_file_location("generate_release_notes", SCRIPT_PATH)
    assert spec and spec.loader
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


gen = load_module()


class CondenseReleaseNotesTests(unittest.TestCase):
    def test_strips_bold_descriptions_and_extra_prose(self) -> None:
        raw = """
Intro paragraph that should not appear in release notes.

### What's New
- **Colon inside bold:** Long explanation that should be stripped.
- **Colon outside bold**: Another explanation that should be stripped.
- **Bold heading only**
- Plain bullet kept verbatim

### Empty Section

Extra prose with no bullets.

### Bug Fixes
* **Fixed crash:** Detailed root cause and implementation notes.
"""
        expected = """### What's New
- Colon inside bold
- Colon outside bold
- Bold heading only
- Plain bullet kept verbatim

### Bug Fixes
- Fixed crash"""
        self.assertEqual(gen.condense_release_notes(raw), expected)

    def test_cli_outputs_heading_only_bullets_for_v022(self) -> None:
        with tempfile.TemporaryDirectory() as tmpdir:
            out_path = Path(tmpdir) / "notes-0.2.2.md"
            res = subprocess.run(
                [
                    sys.executable,
                    "-B",
                    str(SCRIPT_PATH),
                    "--tag",
                    "v0.2.2",
                    "--repo",
                    "APATAKER/pixel-mirror",
                    "--changelog",
                    str(CHANGELOG_PATH),
                    "--output",
                    str(out_path),
                ],
                cwd=REPO_ROOT,
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(res.returncode, 0, res.stderr)
            content = out_path.read_text(encoding="utf-8")

        expected = (
            "### What's New\n"
            "- In-app self-updates\n"
            "- Opt-in configuration cleanup on uninstall\n\n"
            "### Bug Fixes\n"
            "- Clean uninstalls and upgrades without locked ADB files\n\n"
            "**Full Changelog**: https://github.com/APATAKER/pixel-mirror/compare/v0.2.1...v0.2.2\n\n"
            "---\n\n"
            "Free code signing provided by [SignPath.io](https://signpath.io), "
            "certificate by [SignPath Foundation](https://signpath.org). "
            "See the [Code Signing Policy](https://github.com/APATAKER/pixel-mirror#code-signing-policy).\n"
        )
        self.assertEqual(content, expected)

    def test_cli_outputs_heading_only_bullets_for_v021(self) -> None:
        with tempfile.TemporaryDirectory() as tmpdir:
            out_path = Path(tmpdir) / "notes-0.2.1.md"
            res = subprocess.run(
                [
                    sys.executable,
                    "-B",
                    str(SCRIPT_PATH),
                    "--tag",
                    "v0.2.1",
                    "--repo",
                    "APATAKER/pixel-mirror",
                    "--changelog",
                    str(CHANGELOG_PATH),
                    "--output",
                    str(out_path),
                ],
                cwd=REPO_ROOT,
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(res.returncode, 0, res.stderr)
            content = out_path.read_text(encoding="utf-8")

        expected = (
            "### What's New & Improved\n"
            "- Live device status & Refresh button\n"
            "- Clearer device lists\n"
            "- Automatic screen fitting for any phone or PC monitor\n"
            "- Responsive bottom toolbar\n\n"
            "### Bug Fixes\n"
            "- Instant cleanup when a phone disconnects\n"
            "- Better fit & scrolling on smaller laptops\n\n"
            "**Full Changelog**: https://github.com/APATAKER/pixel-mirror/compare/v0.2.0...v0.2.1\n\n"
            "---\n\n"
            "Free code signing provided by [SignPath.io](https://signpath.io), "
            "certificate by [SignPath Foundation](https://signpath.org). "
            "See the [Code Signing Policy](https://github.com/APATAKER/pixel-mirror#code-signing-policy).\n"
        )
        self.assertEqual(content, expected)


if __name__ == "__main__":
    unittest.main()
