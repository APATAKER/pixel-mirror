import { AudioPlayer, VideoDimensions } from "./audioPlayer";

const STREAM_TYPE_VIDEO = 0x01;
const STREAM_TYPE_AUDIO = 0x02;
const STREAM_TYPE_META = 0x03;

const FLAG_KEYFRAME = 0x01;
const FLAG_CONFIG = 0x02;

export class VideoPlayer {
  private readonly canvas: HTMLCanvasElement;
  private readonly ctx: CanvasRenderingContext2D;
  private readonly audioPlayer: AudioPlayer;
  private readonly onDimensions: (dims: VideoDimensions) => void;
  private readonly onFps: (fps: number) => void;

  private ws: WebSocket | null = null;
  private wsUrl = "";
  private stopped = false;
  private reconnectTimer: number | null = null;

  private decoder: VideoDecoder | null = null;
  private configuredCodec = "avc1.640029";
  private cachedConfig: Uint8Array | null = null;
  private receivedKeyframe = false;
  private hardwareFallback = false;

  private frameCount = 0;
  private lastFpsTs = performance.now();
  private lastReportedWidth = 0;
  private lastReportedHeight = 0;

  constructor(
    canvas: HTMLCanvasElement,
    audioPlayer: AudioPlayer,
    onDimensions: (dims: VideoDimensions) => void,
    onFps: (fps: number) => void
  ) {
    this.canvas = canvas;
    const ctx = canvas.getContext("2d", { alpha: false });
    if (!ctx) {
      throw new Error("2D canvas context unavailable");
    }
    this.ctx = ctx;
    this.audioPlayer = audioPlayer;
    this.onDimensions = onDimensions;
    this.onFps = onFps;
  }

  public start(wsUrl: string): void {
    this.wsUrl = wsUrl;
    this.stopped = false;
    this.connect();
  }

  public clearCanvas(): void {
    this.receivedKeyframe = false;
    this.cachedConfig = null;
    this.configuredCodec = "avc1.640029";
    this.hardwareFallback = false;
    this.frameCount = 0;
    this.lastFpsTs = performance.now();
    this.lastReportedWidth = 0;
    this.lastReportedHeight = 0;
    if (this.decoder) {
      try {
        this.decoder.close();
      } catch {
        // Ignore already closed decoder
      }
      this.decoder = null;
    }
    this.ctx.fillStyle = "#050811";
    this.ctx.fillRect(0, 0, this.canvas.width, this.canvas.height);
  }

  public stop(): void {
    this.stopped = true;
    if (this.reconnectTimer !== null) {
      window.clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
    if (this.ws) {
      this.ws.close();
      this.ws = null;
    }
    if (this.decoder) {
      try {
        this.decoder.close();
      } catch {
        // Ignore already closed decoder
      }
      this.decoder = null;
    }
  }

  private connect(): void {
    if (this.stopped || !this.wsUrl) return;

    const ws = new WebSocket(this.wsUrl);
    ws.binaryType = "arraybuffer";
    this.ws = ws;

    ws.onmessage = (ev) => {
      if (!(ev.data instanceof ArrayBuffer)) return;
      this.handleBinaryFrame(new Uint8Array(ev.data));
    };

    ws.onclose = () => {
      if (!this.stopped) {
        this.reconnectTimer = window.setTimeout(() => this.connect(), 1000);
      }
    };

    ws.onerror = () => {
      ws.close();
    };
  }

  private handleBinaryFrame(bytes: Uint8Array): void {
    if (bytes.byteLength < 13) return;
    const streamType = bytes[0];
    const flags = bytes[1];
    const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    const ptsHi = view.getUint32(2, false);
    const ptsLo = view.getUint32(6, false);
    const ptsUs = ptsHi * 0x100000000 + ptsLo;
    const payload = bytes.subarray(13);

    if (streamType === STREAM_TYPE_META) {
      try {
        const text = new TextDecoder().decode(payload);
        const meta = JSON.parse(text) as VideoDimensions;
        if (meta.codec && meta.codec !== this.configuredCodec) {
          this.configuredCodec = meta.codec;
          this.configureDecoder(this.configuredCodec);
        } else if (!this.decoder) {
          this.configureDecoder(this.configuredCodec);
        }
        this.lastReportedWidth = meta.width;
        this.lastReportedHeight = meta.height;
        this.onDimensions(meta);
      } catch {
        // Ignore malformed meta packet
      }
      return;
    }

    if (streamType === STREAM_TYPE_AUDIO) {
      this.audioPlayer.pushPcmPacket(payload);
      return;
    }

    if (streamType === STREAM_TYPE_VIDEO) {
      this.handleVideoPacket(flags, ptsUs, payload);
    }
  }

  private handleVideoPacket(flags: number, ptsUs: number, payload: Uint8Array): void {
    const isKeyframe = (flags & FLAG_KEYFRAME) !== 0;
    const isConfig = (flags & FLAG_CONFIG) !== 0;

    if (isConfig) {
      this.cachedConfig = new Uint8Array(payload);
      return;
    }

    if (!this.decoder || this.decoder.state === "closed") {
      this.configureDecoder(this.configuredCodec);
    }
    if (!this.decoder || this.decoder.state !== "configured") {
      return;
    }

    if (!this.receivedKeyframe && !isKeyframe) {
      return;
    }

    if (!isKeyframe && this.decoder.decodeQueueSize > 3) {
      return;
    }

    let chunkData = payload;
    if (isKeyframe && this.cachedConfig) {
      const merged = new Uint8Array(this.cachedConfig.byteLength + payload.byteLength);
      merged.set(this.cachedConfig, 0);
      merged.set(payload, this.cachedConfig.byteLength);
      chunkData = merged;
    }

    if (isKeyframe) {
      this.receivedKeyframe = true;
    }

    try {
      const chunk = new EncodedVideoChunk({
        type: isKeyframe ? "key" : "delta",
        timestamp: ptsUs,
        data: chunkData,
      });
      this.decoder.decode(chunk);
    } catch {
      this.receivedKeyframe = false;
      this.configureDecoder(this.configuredCodec);
    }
  }

  private configureDecoder(codec: string): void {
    if (!("VideoDecoder" in window)) {
      return;
    }

    if (this.decoder) {
      try {
        this.decoder.close();
      } catch {
        // ignore
      }
    }

    this.receivedKeyframe = false;
    this.decoder = new VideoDecoder({
      output: (frame) => {
        try {
          if (
            this.canvas.width !== frame.displayWidth ||
            this.canvas.height !== frame.displayHeight
          ) {
            this.canvas.width = frame.displayWidth;
            this.canvas.height = frame.displayHeight;
          }
          if (
            frame.displayWidth > 0 &&
            frame.displayHeight > 0 &&
            (frame.displayWidth !== this.lastReportedWidth ||
              frame.displayHeight !== this.lastReportedHeight)
          ) {
            this.lastReportedWidth = frame.displayWidth;
            this.lastReportedHeight = frame.displayHeight;
            this.onDimensions({
              width: frame.displayWidth,
              height: frame.displayHeight,
              orientation: frame.displayWidth > frame.displayHeight ? "landscape" : "portrait",
            });
          }
          this.ctx.drawImage(frame, 0, 0, this.canvas.width, this.canvas.height);
          this.tickFps();
        } finally {
          frame.close();
        }
      },
      error: () => {
        this.receivedKeyframe = false;
        if (!this.hardwareFallback) {
          this.hardwareFallback = true;
        }
      },
    });

    const hwAccel = this.hardwareFallback ? "no-preference" : "prefer-hardware";
    try {
      this.decoder.configure({
        codec,
        optimizeForLatency: true,
        hardwareAcceleration: hwAccel,
      });
    } catch {
      if (!this.hardwareFallback) {
        this.hardwareFallback = true;
        try {
          this.decoder.configure({
            codec,
            optimizeForLatency: true,
            hardwareAcceleration: "no-preference",
          });
          return;
        } catch {
          // Fall through to generic baseline codec retry
        }
      }
      if (codec !== "avc1.640029") {
        this.configuredCodec = "avc1.640029";
        try {
          this.decoder.configure({
            codec: "avc1.640029",
            optimizeForLatency: true,
            hardwareAcceleration: "no-preference",
          });
        } catch {
          // Leave decoder unconfigured until next config packet
        }
      }
    }
  }

  private tickFps(): void {
    this.frameCount += 1;
    const now = performance.now();
    const elapsed = now - this.lastFpsTs;
    if (elapsed >= 1000) {
      const fps = Math.round((this.frameCount * 1000) / elapsed);
      this.frameCount = 0;
      this.lastFpsTs = now;
      this.onFps(fps);
    }
  }
}
