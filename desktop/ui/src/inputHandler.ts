import { invoke } from "@tauri-apps/api/core";
import { AudioPlayer } from "./audioPlayer";
import { mapClientPointToDevice, RectCache, type RectLike } from "./inputMapping";

const ACTION_DOWN = 0;
const ACTION_UP = 1;
const ACTION_MOVE = 2;
const BUTTON_PRIMARY = 1;

const KEYCODE_MAP: Record<string, string> = {
  Escape: "back",
  Home: "home",
  Backspace: "backspace",
  Delete: "delete",
  Enter: "enter",
  Tab: "tab",
  ArrowUp: "up",
  ArrowDown: "down",
  ArrowLeft: "left",
  ArrowRight: "right",
  PageUp: "page_up",
  PageDown: "page_down",
};

export class InputHandler {
  private readonly canvas: HTMLCanvasElement;
  private readonly audioPlayer: AudioPlayer;
  private readonly rectCache: RectCache;
  private deviceWidth = 1080;
  private deviceHeight = 2424;
  private connected = false;
  private activePointerId: number | null = null;
  private lastMoveX = -1;
  private lastMoveY = -1;

  constructor(canvas: HTMLCanvasElement, audioPlayer: AudioPlayer) {
    this.canvas = canvas;
    this.audioPlayer = audioPlayer;
    this.rectCache = new RectCache(() => this.canvas.getBoundingClientRect());
    this.bind();
  }

  public setDeviceState(connected: boolean, width?: number, height?: number): void {
    this.connected = connected;
    if (width && width > 0) this.deviceWidth = width;
    if (height && height > 0) this.deviceHeight = height;
    this.rectCache.invalidate();
    if (!connected) {
      this.activePointerId = null;
      this.lastMoveX = -1;
      this.lastMoveY = -1;
    }
  }

  private bind(): void {
    window.addEventListener("resize", () => this.rectCache.invalidate());
    if (typeof ResizeObserver !== "undefined") {
      const resizeObserver = new ResizeObserver(() => this.rectCache.invalidate());
      resizeObserver.observe(this.canvas);
      if (this.canvas.parentElement) {
        resizeObserver.observe(this.canvas.parentElement);
      }
    }

    this.canvas.addEventListener("contextmenu", (e) => e.preventDefault());

    this.canvas.addEventListener("pointerdown", (e) => {
      if (!this.connected) return;
      this.audioPlayer.unlock();
      this.canvas.focus();

      if (e.button === 2) {
        void invoke("send_named_key", { key: "back" });
        return;
      }
      if (e.button !== 0) return;

      const pt = this.mapCoords(e.clientX, e.clientY, this.rectCache.refresh());
      if (!pt) return;

      this.activePointerId = e.pointerId;
      this.lastMoveX = pt.x;
      this.lastMoveY = pt.y;
      try {
        this.canvas.setPointerCapture(e.pointerId);
      } catch {
        // ignore capture errors
      }
      void invoke("send_touch", {
        action: ACTION_DOWN,
        x: pt.x,
        y: pt.y,
        width: this.deviceWidth,
        height: this.deviceHeight,
        pressure: 1.0,
        actionButton: BUTTON_PRIMARY,
        buttons: BUTTON_PRIMARY,
      });
    });

    this.canvas.addEventListener("pointermove", (e) => {
      if (!this.connected || this.activePointerId !== e.pointerId) return;
      const pt = this.mapCoords(e.clientX, e.clientY, this.rectCache.get());
      if (!pt) return;
      if (pt.x === this.lastMoveX && pt.y === this.lastMoveY) return;
      this.lastMoveX = pt.x;
      this.lastMoveY = pt.y;
      void invoke("send_touch", {
        action: ACTION_MOVE,
        x: pt.x,
        y: pt.y,
        width: this.deviceWidth,
        height: this.deviceHeight,
        pressure: 1.0,
        actionButton: 0,
        buttons: BUTTON_PRIMARY,
      });
    });

    const handlePointerEnd = (e: PointerEvent) => {
      if (!this.connected || this.activePointerId !== e.pointerId) return;
      const pt = this.mapCoords(e.clientX, e.clientY, this.rectCache.get()) ?? {
        x: Math.max(0, this.lastMoveX),
        y: Math.max(0, this.lastMoveY),
      };
      this.activePointerId = null;
      void invoke("send_touch", {
        action: ACTION_UP,
        x: pt.x,
        y: pt.y,
        width: this.deviceWidth,
        height: this.deviceHeight,
        pressure: 0.0,
        actionButton: BUTTON_PRIMARY,
        buttons: 0,
      });
    };

    this.canvas.addEventListener("pointerup", handlePointerEnd);
    this.canvas.addEventListener("pointercancel", handlePointerEnd);

    this.canvas.addEventListener(
      "wheel",
      (e) => {
        if (!this.connected) return;
        e.preventDefault();
        const pt = this.mapCoords(e.clientX, e.clientY, this.rectCache.get());
        if (!pt) return;

        if (e.ctrlKey) {
          const scale = e.deltaY < 0 ? 1.25 : 0.8;
          void invoke("send_pinch", { x: pt.x, y: pt.y, scale });
          return;
        }

        const hscroll = clamp(-e.deltaX / 80, -16, 16);
        const vscroll = clamp(-e.deltaY / 80, -16, 16);
        if (hscroll === 0 && vscroll === 0) return;
        void invoke("send_scroll", {
          x: pt.x,
          y: pt.y,
          width: this.deviceWidth,
          height: this.deviceHeight,
          hscroll,
          vscroll,
        });
      },
      { passive: false }
    );

    window.addEventListener("keydown", (e) => {
      if (!this.connected) return;
      const target = e.target as HTMLElement | null;
      if (
        target &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.tagName === "SELECT")
      ) {
        return;
      }

      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "v") {
        e.preventDefault();
        void navigator.clipboard
          .readText()
          .then((text) => {
            if (text) {
              return invoke("set_clipboard", { text, paste: true });
            }
          })
          .catch(() => {});
        return;
      }

      const mapped = KEYCODE_MAP[e.key];
      if (mapped) {
        e.preventDefault();
        void invoke("send_named_key", { key: mapped });
        return;
      }

      if (e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey) {
        e.preventDefault();
        void invoke("send_text", { text: e.key, submit: false });
      }
    });
  }

  private mapCoords(
    clientX: number,
    clientY: number,
    rect: RectLike
  ): { x: number; y: number } | null {
    return mapClientPointToDevice(clientX, clientY, rect, this.deviceWidth, this.deviceHeight);
  }
}

function clamp(v: number, min: number, max: number): number {
  return Math.max(min, Math.min(max, v));
}
