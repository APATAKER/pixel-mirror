export interface VideoDimensions {
  width: number;
  height: number;
  orientation: "portrait" | "landscape";
  codec?: string;
}

export class AudioPlayer {
  private ctx: AudioContext | null = null;
  private enabled = false;
  private nextPlayTime = 0;

  public setEnabled(enabled: boolean): void {
    this.enabled = enabled;
    if (!enabled) {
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
      this.ctx = new AudioContext({ sampleRate: 48000, latencyHint: "interactive" });
    }
  }
}
