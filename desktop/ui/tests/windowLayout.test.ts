import { describe, it } from "node:test";
import assert from "node:assert/strict";
import {
  computeAutoFitWindowSize,
  computeBezelFitSize,
  computeClampedWindowPosition,
  computeDisconnectedWindowSize,
  computeSnappedWindowSize,
  getLogicalWorkAreaSize,
  type ChromeInsets,
  type MonitorWorkArea,
  type WindowBoundsConstraints,
} from "../src/windowLayout.ts";

const CHROME: ChromeInsets = {
  chromeW: 40,
  chromeH: 112,
  bezelPadW: 16,
  bezelPadH: 16,
};

const CONSTRAINTS: WindowBoundsConstraints = {
  minWinW: 340,
  minWinH: 420,
};

const MONITORS: Array<{ name: string; workArea: MonitorWorkArea }> = [
  {
    name: "1366x768@100%",
    workArea: { physX: 0, physY: 0, physWidth: 1366, physHeight: 728, scaleFactor: 1 },
  },
  {
    name: "1920x1080@150%",
    workArea: { physX: 0, physY: 0, physWidth: 1920, physHeight: 1020, scaleFactor: 1.5 },
  },
  {
    name: "1920x1080@125%",
    workArea: { physX: 0, physY: 0, physWidth: 1920, physHeight: 1032, scaleFactor: 1.25 },
  },
  {
    name: "2560x1440@100%",
    workArea: { physX: 0, physY: 0, physWidth: 2560, physHeight: 1400, scaleFactor: 1 },
  },
  {
    name: "3840x2160@100%",
    workArea: { physX: 0, physY: 0, physWidth: 3840, physHeight: 2120, scaleFactor: 1 },
  },
];

describe("computeAutoFitWindowSize", () => {
  it("fits portrait and landscape phone screens inside every monitor work area", () => {
    const devices = [
      { label: "portrait phone", w: 1080, h: 2424 },
      { label: "landscape phone", w: 2424, h: 1080 },
    ];

    for (const mon of MONITORS) {
      const logical = getLogicalWorkAreaSize(mon.workArea);
      for (const dev of devices) {
        const size = computeAutoFitWindowSize(dev.w, dev.h, mon.workArea, CHROME, CONSTRAINTS);
        assert.ok(
          size.width <= logical.width && size.height <= logical.height,
          `${dev.label} on ${mon.name} overflowed: ${size.width}x${size.height} vs ${logical.width}x${logical.height}`
        );
        assert.ok(size.width >= CONSTRAINTS.minWinW);
        assert.ok(size.height >= CONSTRAINTS.minWinH);

        const targetAspect = dev.w / dev.h;
        const vpW = size.width - CHROME.chromeW;
        const vpH = size.height - CHROME.chromeH;
        const isMinWidthClamped = size.width === CONSTRAINTS.minWinW && vpH * targetAspect + CHROME.chromeW < CONSTRAINTS.minWinW;
        if (!isMinWidthClamped) {
          assert.ok(
            Math.abs(vpW / vpH - targetAspect) < 0.02,
            `${dev.label} on ${mon.name} aspect mismatch: ${(vpW / vpH).toFixed(4)} vs ${targetAspect.toFixed(4)}`
          );
        }
      }
    }
  });

  it("handles foldables and tablets accurately", () => {
    const mon = MONITORS[3].workArea; // 2560x1400@100%
    const shapes = [
      { name: "foldable unfolded", w: 2208, h: 1840 },
      { name: "portrait tablet", w: 1600, h: 2560 },
      { name: "landscape tablet", w: 2560, h: 1600 },
    ];

    for (const shape of shapes) {
      const size = computeAutoFitWindowSize(shape.w, shape.h, mon, CHROME, CONSTRAINTS);
      const vpAspect = (size.width - CHROME.chromeW) / (size.height - CHROME.chromeH);
      assert.ok(
        Math.abs(vpAspect - shape.w / shape.h) < 0.015,
        `${shape.name} aspect mismatch: ${vpAspect} vs ${shape.w / shape.h}`
      );
      assert.ok(size.width <= 1500 && size.height <= 1100);
    }
  });

  it("honors preferredHeightRatio and scales down proportionally if width exceeds monitor", () => {
    const laptop = MONITORS[1].workArea; // 1280x680 logical
    const landscape = computeAutoFitWindowSize(2424, 1080, laptop, CHROME, CONSTRAINTS, 0.95);
    assert.ok(landscape.width <= Math.floor(1280 * 0.96));
    assert.ok(landscape.height <= Math.floor(680 * 0.96));
    const vpAspect = (landscape.width - CHROME.chromeW) / (landscape.height - CHROME.chromeH);
    assert.ok(Math.abs(vpAspect - 2424 / 1080) < 0.02);
  });
});

describe("computeSnappedWindowSize", () => {
  const mon = MONITORS[3].workArea; // 2560x1400@100%

  it("snaps height when user drags width more", () => {
    const snapped = computeSnappedWindowSize(540, 900, 440, 900, 1080, 2424, mon, CHROME, CONSTRAINTS);
    assert.equal(snapped.width, 540);
    const vpAspect = (snapped.width - CHROME.chromeW) / (snapped.height - CHROME.chromeH);
    assert.ok(Math.abs(vpAspect - 1080 / 2424) < 0.015);
  });

  it("snaps width when user drags height more", () => {
    const snapped = computeSnappedWindowSize(540, 1050, 540, 900, 1080, 2424, mon, CHROME, CONSTRAINTS);
    assert.equal(snapped.height, 1050);
    const vpAspect = (snapped.width - CHROME.chromeW) / (snapped.height - CHROME.chromeH);
    assert.ok(Math.abs(vpAspect - 1080 / 2424) < 0.015);
  });

  it("scales both axes down when dragged width would push height past monitor bounds", () => {
    const qhd = MONITORS[3].workArea; // 2560x1400@100%
    const snapped = computeSnappedWindowSize(900, 1000, 450, 1000, 1080, 2424, qhd, CHROME, CONSTRAINTS);
    assert.ok(snapped.height <= Math.floor(1400 * 0.98));
    assert.ok(snapped.width <= Math.floor(2560 * 0.98));
    const vpAspect = (snapped.width - CHROME.chromeW) / (snapped.height - CHROME.chromeH);
    assert.ok(Math.abs(vpAspect - 1080 / 2424) < 0.02);

    // On a short 1366x728 display where minWinW=340 prevents matching height within workArea,
    // window still respects bounds cleanly (and computeBezelFitSize eliminates distortion).
    const small = MONITORS[0].workArea;
    const clampedSmall = computeSnappedWindowSize(900, 600, 400, 600, 1080, 2424, small, CHROME, CONSTRAINTS);
    assert.equal(clampedSmall.width, CONSTRAINTS.minWinW);
    assert.equal(clampedSmall.height, Math.floor(728 * 0.98));
  });

  it("scales both axes down when dragged height would push width past monitor bounds", () => {
    const small = MONITORS[1].workArea; // 1280x680 logical
    const snapped = computeSnappedWindowSize(1000, 660, 1000, 480, 2424, 1080, small, CHROME, CONSTRAINTS);
    assert.ok(snapped.width <= Math.floor(1280 * 0.98));
    assert.ok(snapped.height <= Math.floor(680 * 0.98));
    const vpAspect = (snapped.width - CHROME.chromeW) / (snapped.height - CHROME.chromeH);
    assert.ok(Math.abs(vpAspect - 2424 / 1080) < 0.02);
  });
});

describe("computeBezelFitSize", () => {
  it("fits portrait phone cleanly inside fullscreen 1920x1080 stage with no distortion", () => {
    const bezel = computeBezelFitSize(1896, 1000, 1080, 2424, 16, 16);
    assert.ok(bezel.height <= 1000);
    assert.ok(bezel.width <= 1896);
    const vpAspect = (bezel.width - 16) / (bezel.height - 16);
    assert.ok(Math.abs(vpAspect - 1080 / 2424) < 0.01);
  });

  it("fits portrait phone inside narrow short window without overflowing stage", () => {
    const bezel = computeBezelFitSize(316, 410, 1080, 2424, 16, 16);
    assert.ok(bezel.width <= 316);
    assert.ok(bezel.height <= 410);
    const vpAspect = (bezel.width - 16) / (bezel.height - 16);
    assert.ok(Math.abs(vpAspect - 1080 / 2424) < 0.015);
  });
});

describe("computeClampedWindowPosition", () => {
  it("preserves center and clamps inside primary monitor bounds", () => {
    const mon = MONITORS[3].workArea; // 2560x1400@100%
    const pos = computeClampedWindowPosition(
      { x: 2200, y: 1100 },
      { width: 410, height: 740 },
      { width: 1400, height: 700 },
      mon
    );
    assert.ok(pos.x >= 0 && pos.x + 1400 <= 2560);
    assert.ok(pos.y >= 0 && pos.y + 700 <= 1400);
  });

  it("clamps cleanly on a secondary monitor with negative X coordinates and mixed DPI", () => {
    const leftMonitor: MonitorWorkArea = {
      physX: -1920,
      physY: 0,
      physWidth: 1920,
      physHeight: 1040,
      scaleFactor: 1.25,
    };
    const pos = computeClampedWindowPosition(
      { x: -1900, y: 400 },
      { width: 512, height: 900 },
      { width: 1200, height: 600 }, // 1500x750 physical
      leftMonitor
    );
    assert.ok(pos.x >= -1920 && pos.x + 1500 <= 0);
    assert.ok(pos.y >= 0 && pos.y + 750 <= 1040);
  });
});

describe("computeDisconnectedWindowSize", () => {
  it("clamps cleanly on short 1920x1080@150% displays", () => {
    const laptop = MONITORS[1].workArea; // 1280x680 logical
    const size = computeDisconnectedWindowSize(laptop, CONSTRAINTS);
    assert.equal(size.width, 410);
    assert.ok(size.height <= Math.floor(680 * 0.88));
    assert.ok(size.height <= Math.floor(680 * 0.94));
    assert.ok(size.height >= CONSTRAINTS.minWinH);
  });

  it("uses 410x740 on spacious monitors", () => {
    const qhd = MONITORS[3].workArea;
    const size = computeDisconnectedWindowSize(qhd, CONSTRAINTS);
    assert.deepEqual(size, { width: 410, height: 740 });
  });
});
