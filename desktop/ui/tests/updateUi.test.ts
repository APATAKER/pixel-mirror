import { describe, it } from "node:test";
import assert from "node:assert/strict";
import {
  computeProgressPercent,
  formatBytesCompact,
  formatCheckButtonTooltip,
  formatInstallProgressView,
  formatUpdateError,
  formatUpdatePillLabel,
  formatUpdateTooltip,
  formatVersionTag,
  type UpdateInfo,
} from "../src/updateUi.ts";

const SAMPLE_UPDATE: UpdateInfo = {
  current_version: "0.2.1",
  version: "0.2.2",
  date: "2026-12-25T12:00:00Z",
  body: "## Highlights\nAdded automatic self-updates.\nFixed reconnect handling.",
};

describe("formatVersionTag", () => {
  it("normalizes semver strings with a single lowercase v prefix", () => {
    assert.equal(formatVersionTag("0.2.1"), "v0.2.1");
    assert.equal(formatVersionTag("v0.2.1"), "v0.2.1");
    assert.equal(formatVersionTag("V1.0.0"), "v1.0.0");
    assert.equal(formatVersionTag("  "), "");
  });
});

describe("formatCheckButtonTooltip", () => {
  it("includes app version when available and switches text while checking", () => {
    assert.equal(formatCheckButtonTooltip(null, false), "Check for updates");
    assert.equal(formatCheckButtonTooltip("0.2.1", false), "Check for updates (v0.2.1)");
    assert.equal(formatCheckButtonTooltip("0.2.1", true), "Checking for updates…");
  });
});

describe("formatUpdatePillLabel & formatUpdateTooltip", () => {
  it("formats compact pill label and informative tooltip", () => {
    assert.equal(formatUpdatePillLabel(SAMPLE_UPDATE), "Update v0.2.2");

    const tip = formatUpdateTooltip(SAMPLE_UPDATE);
    assert.match(tip, /v0\.2\.1 → v0\.2\.2/);
    assert.match(tip, /Released: 2026-12-25/);
    assert.match(tip, /Highlights/);
    assert.match(tip, /Click to download and install\./);
  });

  it("truncates long release notes cleanly", () => {
    const longBody = "A".repeat(250);
    const tip = formatUpdateTooltip({ ...SAMPLE_UPDATE, body: longBody });
    assert.ok(tip.includes("…"));
    assert.ok(tip.length < 300);
  });
});

describe("computeProgressPercent & formatBytesCompact", () => {
  it("prefers explicit percent and clamps to 0..100", () => {
    assert.equal(
      computeProgressPercent({
        stage: "downloading",
        downloaded_bytes: 50,
        total_bytes: 200,
        percent: 45,
      }),
      45
    );
    assert.equal(
      computeProgressPercent({
        stage: "downloading",
        downloaded_bytes: 50,
        total_bytes: 100,
        percent: 140,
      }),
      100
    );
  });

  it("derives percent from downloaded_bytes and total_bytes when percent is absent", () => {
    assert.equal(
      computeProgressPercent({
        stage: "downloading",
        downloaded_bytes: 512,
        total_bytes: 1024,
        percent: null,
      }),
      50
    );
    assert.equal(
      computeProgressPercent({
        stage: "downloading",
        downloaded_bytes: 512,
        total_bytes: null,
        percent: null,
      }),
      null
    );
  });

  it("formats byte sizes concisely", () => {
    assert.equal(formatBytesCompact(512), "512 B");
    assert.equal(formatBytesCompact(2048), "2 KB");
    assert.equal(formatBytesCompact(5 * 1024 * 1024), "5.0 MB");
  });
});

describe("formatInstallProgressView", () => {
  it("renders downloading percent, installing stage, indeterminate downloads, and errors", () => {
    const dl = formatInstallProgressView(SAMPLE_UPDATE, {
      stage: "downloading",
      downloaded_bytes: 4500000,
      total_bytes: 10000000,
      percent: 45,
    });
    assert.equal(dl.label, "45%");
    assert.equal(dl.percent, 45);
    assert.equal(dl.indeterminate, false);
    assert.equal(dl.isError, false);

    const indeterminate = formatInstallProgressView(SAMPLE_UPDATE, {
      stage: "downloading",
      downloaded_bytes: 2 * 1024 * 1024,
      total_bytes: null,
      percent: null,
    });
    assert.equal(indeterminate.label, "2.0 MB");
    assert.equal(indeterminate.percent, null);
    assert.equal(indeterminate.indeterminate, true);

    const installing = formatInstallProgressView(SAMPLE_UPDATE, {
      stage: "installing",
      downloaded_bytes: 10000000,
      total_bytes: 10000000,
      percent: 100,
    });
    assert.equal(installing.label, "Installing…");
    assert.equal(installing.percent, 100);
    assert.equal(installing.isError, false);

    const err = formatInstallProgressView(SAMPLE_UPDATE, {
      stage: "error",
      downloaded_bytes: 0,
      message: "Signature verification failed",
    });
    assert.equal(err.isError, true);
    assert.equal(err.errorMessage, "Signature verification failed");
    assert.equal(err.label, "Update v0.2.2");
  });
});

describe("formatUpdateError", () => {
  it("normalizes Error and string rejections", () => {
    assert.equal(formatUpdateError(new Error("Network offline")), "Network offline");
    assert.equal(formatUpdateError("HTTP 503"), "HTTP 503");
    assert.equal(formatUpdateError(""), "Update failed. Please try again.");
  });
});
