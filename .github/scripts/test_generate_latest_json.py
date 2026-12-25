#!/usr/bin/env python3
"""Unit tests for generate-latest-json.py."""

from __future__ import annotations

import importlib.util
import json
import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT_PATH = Path(__file__).resolve().parent / "generate-latest-json.py"


def load_module():
    spec = importlib.util.spec_from_file_location("generate_latest_json", SCRIPT_PATH)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


MOD = load_module()
ISO_UTC_RE = re.compile(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$")


class TestGenerateLatestJson(unittest.TestCase):
    def test_version_stripping(self) -> None:
        self.assertEqual(MOD.normalize_version("v0.2.1"), "0.2.1")
        self.assertEqual(MOD.normalize_version("V1.0.0-rc.1"), "1.0.0-rc.1")
        self.assertEqual(MOD.normalize_version("0.2.1"), "0.2.1")
        self.assertEqual(MOD.normalize_version("  v0.3.0  "), "0.3.0")
        with self.assertRaises(ValueError):
            MOD.normalize_version("v")
        with self.assertRaises(ValueError):
            MOD.normalize_version("   ")

    def test_github_asset_filename_normalization_spaces_to_dots(self) -> None:
        self.assertEqual(
            MOD.normalize_github_asset_name("Pixel Mirror_0.2.1_x64-setup.exe"),
            "Pixel.Mirror_0.2.1_x64-setup.exe",
        )
        self.assertEqual(
            MOD.normalize_github_asset_name("Pixel Mirror_0.2.1_x64_en-US.msi"),
            "Pixel.Mirror_0.2.1_x64_en-US.msi",
        )
        self.assertEqual(
            MOD.normalize_github_asset_name(
                r"release-assets\bundle\nsis\Pixel Mirror_0.2.1_x64-setup.exe"
            ),
            "Pixel.Mirror_0.2.1_x64-setup.exe",
        )
        self.assertEqual(
            MOD.normalize_github_asset_name(
                "release-assets/bundle/msi/Pixel  Mirror_0.2.1_x64_en-US.msi"
            ),
            "Pixel.Mirror_0.2.1_x64_en-US.msi",
        )
        self.assertEqual(
            MOD.normalize_github_asset_name("pixel-mirror_0.2.1_x64-setup.exe"),
            "pixel-mirror_0.2.1_x64-setup.exe",
        )

    def test_build_manifest_with_notes_and_both_platforms(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tmp_dir = Path(tmp)
            nsis_sig = tmp_dir / "Pixel Mirror_0.2.1_x64-setup.exe.sig"
            msi_sig = tmp_dir / "Pixel Mirror_0.2.1_x64_en-US.msi.sig"
            notes_file = tmp_dir / "release-notes.md"
            output_file = tmp_dir / "out" / "latest.json"

            nsis_sig.write_text("  NSIS_SIG_CONTENT_LINE1\nNSIS_SIG_LINE2  \n", encoding="utf-8")
            msi_sig.write_text("MSI_SIG_CONTENT\n", encoding="utf-8")
            notes_file.write_text("### What's New\n- Self-updating desktop app\n\n", encoding="utf-8")

            rc = MOD.main(
                [
                    "--version",
                    "v0.2.1",
                    "--tag",
                    "v0.2.1",
                    "--repo",
                    "APATAKER/pixel-mirror",
                    "--nsis-exe",
                    "release-assets/bundle/nsis/Pixel Mirror_0.2.1_x64-setup.exe",
                    "--nsis-sig",
                    str(nsis_sig),
                    "--msi",
                    "release-assets/bundle/msi/Pixel Mirror_0.2.1_x64_en-US.msi",
                    "--msi-sig",
                    str(msi_sig),
                    "--notes-file",
                    str(notes_file),
                    "--output",
                    str(output_file),
                ]
            )
            self.assertEqual(rc, 0)
            self.assertTrue(output_file.is_file())

            data = json.loads(output_file.read_text(encoding="utf-8"))
            self.assertEqual(data["version"], "0.2.1")
            self.assertEqual(data["notes"], "### What's New\n- Self-updating desktop app")
            self.assertRegex(data["pub_date"], ISO_UTC_RE)

            platforms = data["platforms"]
            self.assertEqual(
                set(platforms.keys()),
                {"windows-x86_64-nsis", "windows-x86_64-msi", "windows-x86_64"},
            )
            self.assertEqual(
                platforms["windows-x86_64-nsis"],
                {
                    "signature": "NSIS_SIG_CONTENT_LINE1\nNSIS_SIG_LINE2",
                    "url": "https://github.com/APATAKER/pixel-mirror/releases/download/v0.2.1/Pixel.Mirror_0.2.1_x64-setup.exe",
                },
            )
            self.assertEqual(
                platforms["windows-x86_64-msi"],
                {
                    "signature": "MSI_SIG_CONTENT",
                    "url": "https://github.com/APATAKER/pixel-mirror/releases/download/v0.2.1/Pixel.Mirror_0.2.1_x64_en-US.msi",
                },
            )
            self.assertEqual(
                platforms["windows-x86_64"],
                platforms["windows-x86_64-nsis"],
            )

    def test_optional_notes_file_omitted(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tmp_dir = Path(tmp)
            nsis_sig = tmp_dir / "setup.exe.sig"
            msi_sig = tmp_dir / "installer.msi.sig"
            output_file = tmp_dir / "latest.json"

            nsis_sig.write_text("SIG_NSIS", encoding="utf-8")
            msi_sig.write_text("SIG_MSI", encoding="utf-8")

            rc = MOD.main(
                [
                    "--version",
                    "0.2.2",
                    "--tag",
                    "v0.2.2",
                    "--repo",
                    "APATAKER/pixel-mirror",
                    "--nsis-exe",
                    "Pixel Mirror_0.2.2_x64-setup.exe",
                    "--nsis-sig",
                    str(nsis_sig),
                    "--msi",
                    "Pixel Mirror_0.2.2_x64_en-US.msi",
                    "--msi-sig",
                    str(msi_sig),
                    "--output",
                    str(output_file),
                ]
            )
            self.assertEqual(rc, 0)
            data = json.loads(output_file.read_text(encoding="utf-8"))
            self.assertEqual(data["version"], "0.2.2")
            self.assertEqual(data["notes"], "")
            self.assertRegex(data["pub_date"], ISO_UTC_RE)

    def test_asset_map_override_supports_gh_release_view_shape(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tmp_dir = Path(tmp)
            nsis_sig = tmp_dir / "nsis.sig"
            msi_sig = tmp_dir / "msi.sig"
            asset_map = tmp_dir / "assets.json"
            output_file = tmp_dir / "latest.json"

            nsis_sig.write_text("SIG_N", encoding="utf-8")
            msi_sig.write_text("SIG_M", encoding="utf-8")
            asset_map.write_text(
                json.dumps(
                    {
                        "assets": [
                            {
                                "name": "Pixel.Mirror_0.2.1_x64-setup.exe",
                                "url": "https://example.test/custom/nsis.exe",
                            },
                            {
                                "name": "Pixel.Mirror_0.2.1_x64_en-US.msi",
                                "url": "https://example.test/custom/msi.msi",
                            },
                        ]
                    }
                ),
                encoding="utf-8",
            )

            rc = MOD.main(
                [
                    "--version",
                    "v0.2.1",
                    "--tag",
                    "v0.2.1",
                    "--repo",
                    "APATAKER/pixel-mirror",
                    "--nsis-exe",
                    "Pixel Mirror_0.2.1_x64-setup.exe",
                    "--nsis-sig",
                    str(nsis_sig),
                    "--msi",
                    "Pixel Mirror_0.2.1_x64_en-US.msi",
                    "--msi-sig",
                    str(msi_sig),
                    "--asset-map",
                    str(asset_map),
                    "--output",
                    str(output_file),
                ]
            )
            self.assertEqual(rc, 0)
            data = json.loads(output_file.read_text(encoding="utf-8"))
            self.assertEqual(
                data["platforms"]["windows-x86_64-nsis"]["url"],
                "https://example.test/custom/nsis.exe",
            )
            self.assertEqual(
                data["platforms"]["windows-x86_64-msi"]["url"],
                "https://example.test/custom/msi.msi",
            )

    def test_validation_errors(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tmp_dir = Path(tmp)
            empty_sig = tmp_dir / "empty.sig"
            empty_sig.write_text("   \n", encoding="utf-8")

            with self.assertRaises(ValueError):
                MOD.read_signature(empty_sig)

            with self.assertRaises(FileNotFoundError):
                MOD.read_signature(tmp_dir / "missing.sig")

            with self.assertRaises(ValueError):
                MOD.build_manifest(
                    version="0.2.1",
                    tag="v0.2.1",
                    repo="APATAKER/pixel-mirror",
                    nsis_exe="Pixel Mirror_0.2.1_x64-setup.exe",
                    nsis_sig=None,
                )

            with self.assertRaises(ValueError):
                MOD.build_manifest(
                    version="0.2.1",
                    tag="v0.2.1",
                    repo="APATAKER/pixel-mirror",
                )

    def test_cli_subprocess_execution(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tmp_dir = Path(tmp)
            nsis_sig = tmp_dir / "a.exe.sig"
            msi_sig = tmp_dir / "b.msi.sig"
            output_file = tmp_dir / "latest.json"
            nsis_sig.write_text("CLI_NSIS_SIG", encoding="utf-8")
            msi_sig.write_text("CLI_MSI_SIG", encoding="utf-8")

            res = subprocess.run(
                [
                    sys.executable,
                    str(SCRIPT_PATH),
                    "--version",
                    "v0.2.1",
                    "--tag",
                    "v0.2.1",
                    "--repo",
                    "APATAKER/pixel-mirror",
                    "--nsis-exe",
                    "Pixel Mirror_0.2.1_x64-setup.exe",
                    "--nsis-sig",
                    str(nsis_sig),
                    "--msi",
                    "Pixel Mirror_0.2.1_x64_en-US.msi",
                    "--msi-sig",
                    str(msi_sig),
                    "--output",
                    str(output_file),
                ],
                check=False,
                capture_output=True,
                text=True,
            )
            self.assertEqual(res.returncode, 0, msg=res.stderr)
            data = json.loads(output_file.read_text(encoding="utf-8"))
            self.assertEqual(data["version"], "0.2.1")
            self.assertEqual(
                data["platforms"]["windows-x86_64"]["signature"], "CLI_NSIS_SIG"
            )


if __name__ == "__main__":
    unittest.main()
