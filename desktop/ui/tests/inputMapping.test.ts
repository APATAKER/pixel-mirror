import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { mapClientPointToDevice, RectCache, type RectLike } from "../src/inputMapping.ts";

describe("mapClientPointToDevice", () => {
  it("maps exact portrait fit accurately", () => {
    const rect: RectLike = { left: 20, top: 30, width: 540, height: 1212 };

    assert.deepEqual(mapClientPointToDevice(20, 30, rect, 1080, 2424), { x: 0, y: 0 });
    assert.deepEqual(mapClientPointToDevice(290, 636, rect, 1080, 2424), { x: 540, y: 1212 });
    assert.deepEqual(mapClientPointToDevice(560, 1242, rect, 1080, 2424), { x: 1079, y: 2423 });
  });

  it("accounts for horizontal letterboxing when box is wider than video", () => {
    // Video 1000x2000 (aspect 0.5) inside 1000x1000 box -> rendered 500x1000 at offsetX=250
    const rect: RectLike = { left: 100, top: 50, width: 1000, height: 1000 };

    assert.deepEqual(mapClientPointToDevice(150, 550, rect, 1000, 2000), { x: 0, y: 1000 });
    assert.deepEqual(mapClientPointToDevice(350, 50, rect, 1000, 2000), { x: 0, y: 0 });
    assert.deepEqual(mapClientPointToDevice(600, 550, rect, 1000, 2000), { x: 500, y: 1000 });
    assert.deepEqual(mapClientPointToDevice(850, 1050, rect, 1000, 2000), { x: 999, y: 1999 });
    assert.deepEqual(mapClientPointToDevice(1050, 550, rect, 1000, 2000), { x: 999, y: 1000 });
  });

  it("accounts for vertical letterboxing when box is taller than video", () => {
    // Video 2000x1000 (aspect 2.0) inside 1000x1000 box -> rendered 1000x500 at offsetY=250
    const rect: RectLike = { left: 10, top: 20, width: 1000, height: 1000 };

    assert.deepEqual(mapClientPointToDevice(510, 100, rect, 2000, 1000), { x: 1000, y: 0 });
    assert.deepEqual(mapClientPointToDevice(10, 270, rect, 2000, 1000), { x: 0, y: 0 });
    assert.deepEqual(mapClientPointToDevice(510, 520, rect, 2000, 1000), { x: 1000, y: 500 });
    assert.deepEqual(mapClientPointToDevice(1010, 770, rect, 2000, 1000), { x: 1999, y: 999 });
    assert.deepEqual(mapClientPointToDevice(510, 950, rect, 2000, 1000), { x: 1000, y: 999 });
  });

  it("clamps out-of-bounds coordinates to device edges", () => {
    const rect: RectLike = { left: 50, top: 60, width: 500, height: 1000 };

    assert.deepEqual(mapClientPointToDevice(-200, -300, rect, 1080, 2160), { x: 0, y: 0 });
    assert.deepEqual(mapClientPointToDevice(9000, 9000, rect, 1080, 2160), { x: 1079, y: 2159 });
  });

  it("returns null for zero-sized or negative rects", () => {
    assert.equal(mapClientPointToDevice(10, 10, { left: 0, top: 0, width: 0, height: 500 }, 1080, 2424), null);
    assert.equal(mapClientPointToDevice(10, 10, { left: 0, top: 0, width: 500, height: 0 }, 1080, 2424), null);
    assert.equal(mapClientPointToDevice(10, 10, { left: 0, top: 0, width: -10, height: 500 }, 1080, 2424), null);
  });
});

describe("RectCache", () => {
  it("caches across repeated get() calls and re-measures after invalidate() and refresh()", () => {
    let calls = 0;
    let current: RectLike = { left: 0, top: 0, width: 400, height: 800 };
    const cache = new RectCache(() => {
      calls++;
      return { ...current };
    });

    assert.equal(calls, 0);
    assert.deepEqual(cache.get(), { left: 0, top: 0, width: 400, height: 800 });
    assert.equal(calls, 1);

    current = { left: 10, top: 20, width: 500, height: 900 };
    assert.deepEqual(cache.get(), { left: 0, top: 0, width: 400, height: 800 });
    assert.equal(calls, 1);

    cache.invalidate();
    assert.deepEqual(cache.get(), { left: 10, top: 20, width: 500, height: 900 });
    assert.equal(calls, 2);

    current = { left: 30, top: 40, width: 600, height: 1000 };
    assert.deepEqual(cache.refresh(), { left: 30, top: 40, width: 600, height: 1000 });
    assert.equal(calls, 3);
    assert.deepEqual(cache.get(), { left: 30, top: 40, width: 600, height: 1000 });
    assert.equal(calls, 3);
  });
});
