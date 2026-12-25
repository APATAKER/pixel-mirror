const RING_CAPACITY = 16384;
const RING_MASK = RING_CAPACITY - 1;
const MAX_BUFFERED_FRAMES = 7680; // 160 ms @ 48 kHz
const TARGET_BUFFERED_FRAMES = 1200; // 25 ms @ 48 kHz

class PcmRingProcessor extends AudioWorkletProcessor {
  constructor() {
    super();
    this.leftBuf = new Float32Array(RING_CAPACITY);
    this.rightBuf = new Float32Array(RING_CAPACITY);
    this.readIdx = 0;
    this.writeIdx = 0;
    this.available = 0;

    this.port.onmessage = (event) => {
      const data = event?.data;
      if (!data || typeof data !== "object") return;

      if (data.type === "clear") {
        this.readIdx = 0;
        this.writeIdx = 0;
        this.available = 0;
        return;
      }

      if (
        data.type !== "pcm" ||
        !data.buffer ||
        typeof data.buffer.byteLength !== "number"
      ) {
        return;
      }

      const frameCount = Math.floor(data.buffer.byteLength / 4);
      if (frameCount <= 0) return;

      const view = new DataView(data.buffer);
      for (let i = 0; i < frameCount; i++) {
        const offset = i * 4;
        this.leftBuf[this.writeIdx] = view.getInt16(offset, true) / 32768;
        this.rightBuf[this.writeIdx] = view.getInt16(offset + 2, true) / 32768;
        this.writeIdx = (this.writeIdx + 1) & RING_MASK;
        if (this.available < RING_CAPACITY) {
          this.available++;
        } else {
          this.readIdx = (this.readIdx + 1) & RING_MASK;
        }
      }

      if (this.available > MAX_BUFFERED_FRAMES) {
        const drop = this.available - TARGET_BUFFERED_FRAMES;
        this.readIdx = (this.readIdx + drop) & RING_MASK;
        this.available = TARGET_BUFFERED_FRAMES;
      }
    };
  }

  process(_inputs, outputs) {
    const output = outputs?.[0];
    if (!output || output.length === 0) return true;

    const leftOut = output[0];
    if (!leftOut) return true;
    const rightOut = output.length > 1 ? output[1] : null;
    const frames = leftOut.length;

    for (let i = 0; i < frames; i++) {
      if (this.available > 0) {
        leftOut[i] = this.leftBuf[this.readIdx];
        if (rightOut) rightOut[i] = this.rightBuf[this.readIdx];
        this.readIdx = (this.readIdx + 1) & RING_MASK;
        this.available--;
      } else {
        leftOut[i] = 0;
        if (rightOut) rightOut[i] = 0;
      }
    }

    return true;
  }
}

registerProcessor("pcm-ring-processor", PcmRingProcessor);
