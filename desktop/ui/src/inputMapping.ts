export interface RectLike {
  left: number;
  top: number;
  width: number;
  height: number;
}

export function mapClientPointToDevice(
  clientX: number,
  clientY: number,
  rect: RectLike,
  deviceWidth: number,
  deviceHeight: number
): { x: number; y: number } | null {
  if (rect.width <= 0 || rect.height <= 0 || deviceWidth <= 0 || deviceHeight <= 0) {
    return null;
  }

  // Account for object-fit: contain inside canvas element
  const videoAspect = deviceWidth / deviceHeight;
  const boxAspect = rect.width / rect.height;

  let renderW = rect.width;
  let renderH = rect.height;
  let offsetX = 0;
  let offsetY = 0;

  if (boxAspect > videoAspect) {
    renderW = rect.height * videoAspect;
    offsetX = (rect.width - renderW) / 2;
  } else {
    renderH = rect.width / videoAspect;
    offsetY = (rect.height - renderH) / 2;
  }

  const relX = (clientX - rect.left - offsetX) / renderW;
  const relY = (clientY - rect.top - offsetY) / renderH;
  const clampedX = Math.max(0, Math.min(1, relX));
  const clampedY = Math.max(0, Math.min(1, relY));

  return {
    x: Math.min(deviceWidth - 1, Math.round(clampedX * deviceWidth)),
    y: Math.min(deviceHeight - 1, Math.round(clampedY * deviceHeight)),
  };
}

export class RectCache {
  private readonly measure: () => RectLike;
  private cached: RectLike | null = null;

  constructor(measure: () => RectLike) {
    this.measure = measure;
  }

  public get(): RectLike {
    if (this.cached === null) {
      this.cached = this.measure();
    }
    return this.cached;
  }

  public refresh(): RectLike {
    this.cached = this.measure();
    return this.cached;
  }

  public invalidate(): void {
    this.cached = null;
  }
}
