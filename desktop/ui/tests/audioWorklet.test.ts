import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

interface WorkletProcessorStub {
  port: {
    onmessage: ((event: { data: unknown }) => void) | null;
  };
  process(inputs: unknown[], outputs: Float32Array[][]): boolean;
}

type ProcessorCtor = new () => WorkletProcessorStub;

function createProcessor(): WorkletProcessorStub {
  const source = readFileSync(new URL("../public/pcm-worklet.js", import.meta.url), "utf8");
  const registered = new Map<string, ProcessorCtor>();

  class AudioWorkletProcessor {
    port: { onmessage: ((event: { data: unknown }) => void) | null } = {
      onmessage: null,
    };
  }

  const context = vm.createContext({
    AudioWorkletProcessor,
    registerProcessor(name: string, ctor: ProcessorCtor) {
      registered.set(name, ctor);
    },
    Float32Array,
    DataView,
    ArrayBuffer,
    Math,
  });

  vm.runInContext(source, context, { filename: "pcm-worklet.js" });

  const Ctor = registered.get("pcm-ring-processor");
  assert.ok(Ctor, "expected pcm-ring-processor to be registered");
  return new Ctor();
}

function makeStereoPcmBuffer(frames: Array<[number, number]>): ArrayBuffer {
  const buf = new ArrayBuffer(frames.length * 4);
  const view = new DataView(buf);
  for (let i = 0; i < frames.length; i++) {
    view.setInt16(i * 4, frames[i][0], true);
    view.setInt16(i * 4 + 2, frames[i][1], true);
  }
  return buf;
}

function readOutput(proc: WorkletProcessorStub, frameCount: number): {
  left: Float32Array;
  right: Float32Array;
} {
  const left = new Float32Array(frameCount);
  const right = new Float32Array(frameCount);
  const keepAlive = proc.process([], [[left, right]]);
  assert.equal(keepAlive, true);
  return { left, right };
}

describe("pcm-ring-processor", () => {
  it("de-interleaves stereo Int16LE samples to Float32 accurately", () => {
    const proc = createProcessor();
    assert.ok(proc.port.onmessage);

    proc.port.onmessage({
      data: {
        type: "pcm",
        buffer: makeStereoPcmBuffer([
          [-32768, 32767],
          [0, -16384],
          [32767, -32768],
        ]),
      },
    });

    const { left, right } = readOutput(proc, 3);
    assert.equal(left[0], -1);
    assert.equal(right[0], 32767 / 32768);
    assert.equal(left[1], 0);
    assert.equal(right[1], -0.5);
    assert.equal(left[2], 32767 / 32768);
    assert.equal(right[2], -1);
  });

  it("wraps around cleanly across more than 16384 frames", () => {
    const proc = createProcessor();
    assert.ok(proc.port.onmessage);

    const chunkSize = 4096;
    const totalChunks = 6; // 24576 frames > 16384 ring capacity

    for (let c = 0; c < totalChunks; c++) {
      const frames: Array<[number, number]> = [];
      for (let i = 0; i < chunkSize; i++) {
        const idx = c * chunkSize + i;
        const left = (idx % 20000) - 10000;
        const right = -left;
        frames.push([left, right]);
      }

      proc.port.onmessage({
        data: { type: "pcm", buffer: makeStereoPcmBuffer(frames) },
      });

      const { left, right } = readOutput(proc, chunkSize);
      for (let i = 0; i < chunkSize; i++) {
        const idx = c * chunkSize + i;
        const expectedLeft = ((idx % 20000) - 10000) / 32768;
        const expectedRight = expectedLeft === 0 ? 0 : -expectedLeft;
        assert.equal(left[i], expectedLeft, `left mismatch at frame ${idx}`);
        assert.equal(right[i], expectedRight, `right mismatch at frame ${idx}`);
      }
    }
  });

  it("pads remaining output frames with silence on underrun", () => {
    const proc = createProcessor();
    assert.ok(proc.port.onmessage);

    proc.port.onmessage({
      data: {
        type: "pcm",
        buffer: makeStereoPcmBuffer([
          [16384, -16384],
          [-8192, 8192],
        ]),
      },
    });

    const { left, right } = readOutput(proc, 6);
    assert.deepEqual(Array.from(left), [0.5, -0.25, 0, 0, 0, 0]);
    assert.deepEqual(Array.from(right), [-0.5, 0.25, 0, 0, 0, 0]);
  });

  it("drops oldest frames down to 1200 when buffered frames exceed 7680", () => {
    const proc = createProcessor();
    assert.ok(proc.port.onmessage);

    const total = 8000;
    const frames: Array<[number, number]> = [];
    for (let i = 0; i < total; i++) {
      frames.push([i, -i]);
    }

    proc.port.onmessage({
      data: { type: "pcm", buffer: makeStereoPcmBuffer(frames) },
    });

    const { left, right } = readOutput(proc, 1210);
    for (let i = 0; i < 1200; i++) {
      const expectedIdx = total - 1200 + i;
      assert.equal(left[i], expectedIdx / 32768, `left mismatch at output ${i}`);
      assert.equal(right[i], -expectedIdx / 32768, `right mismatch at output ${i}`);
    }
    for (let i = 1200; i < 1210; i++) {
      assert.equal(left[i], 0);
      assert.equal(right[i], 0);
    }
  });

  it("discards queued samples immediately on clear message", () => {
    const proc = createProcessor();
    assert.ok(proc.port.onmessage);

    const frames: Array<[number, number]> = Array.from({ length: 512 }, () => [16384, -16384]);
    proc.port.onmessage({
      data: { type: "pcm", buffer: makeStereoPcmBuffer(frames) },
    });
    proc.port.onmessage({ data: { type: "clear" } });

    const { left, right } = readOutput(proc, 128);
    assert.ok(left.every((v) => v === 0));
    assert.ok(right.every((v) => v === 0));
  });
});
