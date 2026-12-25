export interface VideoDimensions {
  width: number;
  height: number;
  orientation: "portrait" | "landscape";
  codec?: string;
}

export class AudioPlayer {
  private ctx: AudioContext | null = null;
  private workletNode: AudioWorkletNode | null = null;
  private workletState: "idle" | "loading" | "ready" | "fallback" = "idle";
  private enabled = false;
  private nextPlayTime = 0;

  public setEnabled(enabled: boolean): void {
    this.enabled = enabled;
    if (!enabled) {
      this.clearWorklet();
      this.nextPlayTime = 0;
      if (this.ctx && this.ctx.state === "running") {
        void this.ctx.suspend();
      }
      return;
    }
    this.ensureContext();
    if (this.ctx && this.ctx.state === "suspended") {
      void this.ctx.resume();
    }
  }

  public unlock(): void {
    if (!this.enabled) return;
    this.ensureContext();
    if (this.ctx && this.ctx.state === "suspended") {
      void this.ctx.resume();
    }
  }

  public reset(): void {
    this.clearWorklet();
    this.nextPlayTime = 0;
    if (this.ctx && this.ctx.state === "running") {
      void this.ctx.suspend();
    }
  }

  public pushPcmPacket(payload: Uint8Array): void {
    if (!this.enabled || payload.byteLength < 4) return;
    this.ensureContext();
    const ctx = this.ctx;
    if (!ctx || ctx.state !== "running") return;

    if (this.workletState === "ready" && this.workletNode) {
      const validByteLength = Math.floor(payload.byteLength / 4) * 4;
      if (validByteLength <= 0) return;
      const copy = new Uint8Array(validByteLength);
      copy.set(payload.subarray(0, validByteLength));
      this.workletNode.port.postMessage(
        { type: "pcm", buffer: copy.buffer },
        [copy.buffer]
      );
      return;
    }

    const channels = 2;
    const sampleRate = 48000;
    const sampleCount = Math.floor(payload.byteLength / (channels * 2));
    if (sampleCount <= 0) return;

    const buffer = ctx.createBuffer(channels, sampleCount, sampleRate);
    const left = buffer.getChannelData(0);
    const right = buffer.getChannelData(1);
    const view = new DataView(payload.buffer, payload.byteOffset, payload.byteLength);

    for (let i = 0; i < sampleCount; i++) {
      const offset = i * 4;
      left[i] = view.getInt16(offset, true) / 32768;
      right[i] = view.getInt16(offset + 2, true) / 32768;
    }

    const src = ctx.createBufferSource();
    src.buffer = buffer;
    src.connect(ctx.destination);

    const now = ctx.currentTime;
    if (this.nextPlayTime < now || this.nextPlayTime - now > 0.16) {
      this.nextPlayTime = now + 0.025;
    }
    src.start(this.nextPlayTime);
    this.nextPlayTime += buffer.duration;
  }

  private ensureContext(): void {
    if (!this.ctx) {
      const ctx = new AudioContext({ sampleRate: 48000, latencyHint: "interactive" });
      this.ctx = ctx;
      void this.initWorklet(ctx);
    }
  }

  private async initWorklet(ctx: AudioContext): Promise<void> {
    if (!ctx.audioWorklet || typeof AudioWorkletNode === "undefined") {
      if (this.ctx === ctx) {
        this.workletState = "fallback";
      }
      return;
    }

    this.workletState = "loading";
    try {
      const workletUrl = new URL("./pcm-worklet.js", window.location.href).href;
      await ctx.audioWorklet.addModule(workletUrl);
      if (this.ctx !== ctx) return;

      const node = new AudioWorkletNode(ctx, "pcm-ring-processor", {
        numberOfInputs: 0,
        numberOfOutputs: 1,
        outputChannelCount: [2],
      });
      node.connect(ctx.destination);
      this.workletNode = node;
      this.workletState = "ready";
    } catch {
      if (this.ctx === ctx) {
        this.workletState = "fallback";
      }
    }
  }

  private clearWorklet(): void {
    if (this.workletNode) {
      this.workletNode.port.postMessage({ type: "clear" });
    }
  }
}
