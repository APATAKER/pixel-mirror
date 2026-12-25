export interface MonitorWorkArea {
  physX: number;
  physY: number;
  physWidth: number;
  physHeight: number;
  scaleFactor: number;
}

export interface ChromeInsets {
  chromeW: number;
  chromeH: number;
  bezelPadW: number;
  bezelPadH: number;
}

export interface WindowBoundsConstraints {
  minWinW: number;
  minWinH: number;
  autoFitFill?: number;
  maxResizeFill?: number;
}

export interface Size2D {
  width: number;
  height: number;
}

export interface Point2D {
  x: number;
  y: number;
}

const DEFAULT_AUTO_FIT_FILL = 0.88;
const DEFAULT_MAX_RESIZE_FILL = 0.98;
const DEFAULT_AUTO_FIT_MAX_W = 1500;
const DEFAULT_AUTO_FIT_MAX_H = 1100;
const PREFERRED_FIT_MAX_FILL = 0.96;

function clamp(value: number, min: number, max: number): number {
  if (max < min) return min;
  return Math.max(min, Math.min(max, value));
}

function safeScale(scaleFactor: number): number {
  return Number.isFinite(scaleFactor) && scaleFactor > 0 ? scaleFactor : 1;
}

function safeAspect(deviceW: number, deviceH: number): number {
  return Number.isFinite(deviceW) && Number.isFinite(deviceH) && deviceW > 0 && deviceH > 0
    ? deviceW / deviceH
    : 0.445;
}

export function getLogicalWorkAreaSize(workArea: MonitorWorkArea): Size2D {
  const scale = safeScale(workArea.scaleFactor);
  return {
    width: Math.max(1, workArea.physWidth / scale),
    height: Math.max(1, workArea.physHeight / scale),
  };
}

function fitAspectIntoBox(boxW: number, boxH: number, aspect: number): Size2D {
  const availW = Math.max(1, boxW);
  const availH = Math.max(1, boxH);
  if (availW / availH > aspect) {
    const height = availH;
    return { width: height * aspect, height };
  }
  const width = availW;
  return { width, height: width / aspect };
}

export function computeAutoFitWindowSize(
  deviceW: number,
  deviceH: number,
  workArea: MonitorWorkArea,
  chrome: ChromeInsets,
  constraints: WindowBoundsConstraints,
  preferredHeightRatio?: number | null
): Size2D {
  const { width: workW, height: workH } = getLogicalWorkAreaSize(workArea);
  const aspect = safeAspect(deviceW, deviceH);
  const maxWinW = Math.max(constraints.minWinW, Math.floor(workW * DEFAULT_MAX_RESIZE_FILL));
  const maxWinH = Math.max(constraints.minWinH, Math.floor(workH * DEFAULT_MAX_RESIZE_FILL));

  if (
    preferredHeightRatio != null &&
    Number.isFinite(preferredHeightRatio) &&
    preferredHeightRatio > 0
  ) {
    const fitMaxW = Math.max(constraints.minWinW, Math.floor(workW * PREFERRED_FIT_MAX_FILL));
    const fitMaxH = Math.max(constraints.minWinH, Math.floor(workH * PREFERRED_FIT_MAX_FILL));
    let targetH = clamp(
      Math.round(preferredHeightRatio * workH),
      constraints.minWinH,
      fitMaxH
    );
    let vpH = Math.max(1, targetH - chrome.chromeH);
    let vpW = vpH * aspect;
    let targetW = vpW + chrome.chromeW;

    if (targetW > fitMaxW) {
      vpW = Math.max(1, fitMaxW - chrome.chromeW);
      vpH = vpW / aspect;
      targetW = vpW + chrome.chromeW;
      targetH = vpH + chrome.chromeH;
    }

    return {
      width: Math.round(clamp(targetW, constraints.minWinW, maxWinW)),
      height: Math.round(clamp(targetH, constraints.minWinH, maxWinH)),
    };
  }

  const fill = constraints.autoFitFill ?? DEFAULT_AUTO_FIT_FILL;
  const budgetWinW = clamp(
    Math.min(Math.floor(workW * fill), DEFAULT_AUTO_FIT_MAX_W),
    constraints.minWinW,
    maxWinW
  );
  const budgetWinH = clamp(
    Math.min(Math.floor(workH * fill), DEFAULT_AUTO_FIT_MAX_H),
    constraints.minWinH,
    maxWinH
  );

  const vp = fitAspectIntoBox(budgetWinW - chrome.chromeW, budgetWinH - chrome.chromeH, aspect);
  return {
    width: Math.round(clamp(vp.width + chrome.chromeW, constraints.minWinW, maxWinW)),
    height: Math.round(clamp(vp.height + chrome.chromeH, constraints.minWinH, maxWinH)),
  };
}

export function computeSnappedWindowSize(
  curW: number,
  curH: number,
  prevW: number,
  prevH: number,
  deviceW: number,
  deviceH: number,
  workArea: MonitorWorkArea,
  chrome: ChromeInsets,
  constraints: WindowBoundsConstraints
): Size2D {
  const { width: workW, height: workH } = getLogicalWorkAreaSize(workArea);
  const aspect = safeAspect(deviceW, deviceH);
  const maxFill = constraints.maxResizeFill ?? DEFAULT_MAX_RESIZE_FILL;
  const maxWinW = Math.max(constraints.minWinW, Math.floor(workW * maxFill));
  const maxWinH = Math.max(constraints.minWinH, Math.floor(workH * maxFill));

  const driveByWidth = Math.abs(curW - prevW) >= Math.abs(curH - prevH);
  let vpW: number;
  let vpH: number;

  if (driveByWidth) {
    const clampedW = clamp(curW, constraints.minWinW, maxWinW);
    vpW = Math.max(1, clampedW - chrome.chromeW);
    vpH = vpW / aspect;
    if (vpH + chrome.chromeH > maxWinH) {
      vpH = Math.max(1, maxWinH - chrome.chromeH);
      vpW = vpH * aspect;
    }
  } else {
    const clampedH = clamp(curH, constraints.minWinH, maxWinH);
    vpH = Math.max(1, clampedH - chrome.chromeH);
    vpW = vpH * aspect;
    if (vpW + chrome.chromeW > maxWinW) {
      vpW = Math.max(1, maxWinW - chrome.chromeW);
      vpH = vpW / aspect;
    }
  }

  return {
    width: Math.round(clamp(vpW + chrome.chromeW, constraints.minWinW, maxWinW)),
    height: Math.round(clamp(vpH + chrome.chromeH, constraints.minWinH, maxWinH)),
  };
}

export function computeDisconnectedWindowSize(
  workArea: MonitorWorkArea,
  constraints: WindowBoundsConstraints
): Size2D {
  const { width: workW, height: workH } = getLogicalWorkAreaSize(workArea);
  const hardMaxW = Math.max(1, Math.floor(workW * 0.96));
  const hardMaxH = Math.max(1, Math.floor(workH * 0.94));
  const minW = Math.min(constraints.minWinW, hardMaxW);
  const minH = Math.min(constraints.minWinH, hardMaxH);
  const maxW = Math.min(Math.floor(workW * 0.92), hardMaxW);
  const maxH = Math.min(Math.floor(workH * 0.88), hardMaxH);

  return {
    width: Math.round(clamp(410, minW, Math.max(minW, maxW))),
    height: Math.round(clamp(740, minH, Math.max(minH, maxH))),
  };
}

export function computeBezelFitSize(
  stageInnerW: number,
  stageInnerH: number,
  deviceW: number,
  deviceH: number,
  bezelPadW: number,
  bezelPadH: number
): Size2D {
  const aspect = safeAspect(deviceW, deviceH);
  const maxW = Math.max(1, stageInnerW);
  const maxH = Math.max(1, stageInnerH);
  const vp = fitAspectIntoBox(maxW - bezelPadW, maxH - bezelPadH, aspect);
  return {
    width: Math.max(1, Math.min(Math.floor(maxW), Math.floor(vp.width + bezelPadW))),
    height: Math.max(1, Math.min(Math.floor(maxH), Math.floor(vp.height + bezelPadH))),
  };
}

export function computeClampedWindowPosition(
  curPhysPos: Point2D,
  curPhysSize: Size2D,
  nextLogicalSize: Size2D,
  workArea: MonitorWorkArea
): Point2D {
  const scale = safeScale(workArea.scaleFactor);
  const nextPhysW = Math.round(nextLogicalSize.width * scale);
  const nextPhysH = Math.round(nextLogicalSize.height * scale);

  const centerX = curPhysPos.x + curPhysSize.width / 2;
  const centerY = curPhysPos.y + curPhysSize.height / 2;

  const desiredX = Math.round(centerX - nextPhysW / 2);
  const desiredY = Math.round(centerY - nextPhysH / 2);

  const maxX = workArea.physX + Math.max(0, workArea.physWidth - nextPhysW);
  const maxY = workArea.physY + Math.max(0, workArea.physHeight - nextPhysH);

  return {
    x: Math.round(clamp(desiredX, workArea.physX, maxX)),
    y: Math.round(clamp(desiredY, workArea.physY, maxY)),
  };
}
