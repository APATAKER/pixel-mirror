export interface UpdateInfo {
  current_version: string;
  version: string;
  body?: string | null;
  date?: string | null;
}

export interface UpdateProgressEvent {
  stage: "downloading" | "installing" | "error";
  downloaded_bytes: number;
  total_bytes?: number | null;
  percent?: number | null;
  message?: string | null;
}

export interface InstallProgressView {
  label: string;
  percent: number | null;
  indeterminate: boolean;
  tooltip: string;
  isError: boolean;
  errorMessage: string | null;
}

export function formatVersionTag(version: string): string {
  const trimmed = version.trim();
  if (!trimmed) return "";
  return trimmed.startsWith("v") || trimmed.startsWith("V")
    ? `v${trimmed.slice(1)}`
    : `v${trimmed}`;
}

export function formatCheckButtonTooltip(
  appVersion: string | null,
  checking: boolean
): string {
  if (checking) {
    return "Checking for updates…";
  }
  const tag = appVersion ? formatVersionTag(appVersion) : "";
  return tag ? `Check for updates (${tag})` : "Check for updates";
}

export function formatUpdatePillLabel(info: UpdateInfo): string {
  const tag = formatVersionTag(info.version);
  return tag ? `Update ${tag}` : "Update";
}

function summarizeReleaseBody(body: string | null | undefined, maxLen = 180): string {
  if (!body) return "";
  const compact = body
    .replace(/\r\n/g, "\n")
    .split("\n")
    .map((line) => line.replace(/^#+\s*/, "").trim())
    .filter(Boolean)
    .join(" · ");
  if (compact.length <= maxLen) return compact;
  return `${compact.slice(0, maxLen - 1).trimEnd()}…`;
}

export function formatUpdateTooltip(info: UpdateInfo): string {
  const nextTag = formatVersionTag(info.version) || info.version;
  const curTag = formatVersionTag(info.current_version);
  const header = curTag
    ? `Update available: ${curTag} → ${nextTag}`
    : `Update available: ${nextTag}`;

  const lines: string[] = [header];
  if (info.date) {
    const cleanDate = info.date.trim().slice(0, 10);
    if (cleanDate) {
      lines.push(`Released: ${cleanDate}`);
    }
  }
  const summary = summarizeReleaseBody(info.body);
  if (summary) {
    lines.push(summary);
  }
  lines.push("Click to download and install.");
  return lines.join("\n");
}

export function computeProgressPercent(ev: UpdateProgressEvent): number | null {
  if (typeof ev.percent === "number" && Number.isFinite(ev.percent)) {
    return Math.min(100, Math.max(0, Math.round(ev.percent)));
  }
  if (
    typeof ev.total_bytes === "number" &&
    Number.isFinite(ev.total_bytes) &&
    ev.total_bytes > 0 &&
    typeof ev.downloaded_bytes === "number" &&
    Number.isFinite(ev.downloaded_bytes) &&
    ev.downloaded_bytes >= 0
  ) {
    return Math.min(100, Math.max(0, Math.round((ev.downloaded_bytes / ev.total_bytes) * 100)));
  }
  return null;
}

export function formatBytesCompact(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  if (bytes < 1024) return `${Math.round(bytes)} B`;
  const kb = bytes / 1024;
  if (kb < 1024) return `${Math.round(kb)} KB`;
  const mb = kb / 1024;
  return `${mb.toFixed(1)} MB`;
}

export function formatUpdateError(err: unknown): string {
  if (err instanceof Error && err.message.trim()) {
    return err.message.trim();
  }
  const text = String(err ?? "").trim();
  return text || "Update failed. Please try again.";
}

export function formatInstallProgressView(
  info: UpdateInfo | null,
  ev: UpdateProgressEvent
): InstallProgressView {
  const versionTag = info ? formatVersionTag(info.version) : "";
  const versionLabel = versionTag ? ` ${versionTag}` : "";

  if (ev.stage === "error") {
    const errorMessage = ev.message?.trim() || "Update failed. Please try again.";
    return {
      label: info ? formatUpdatePillLabel(info) : "Update",
      percent: 0,
      indeterminate: false,
      tooltip: errorMessage,
      isError: true,
      errorMessage,
    };
  }

  if (ev.stage === "installing") {
    return {
      label: "Installing…",
      percent: 100,
      indeterminate: false,
      tooltip: ev.message?.trim() || `Installing Pixel Mirror${versionLabel}…`,
      isError: false,
      errorMessage: null,
    };
  }

  const percent = computeProgressPercent(ev);
  if (percent !== null) {
    const bytesPart =
      typeof ev.total_bytes === "number" && ev.total_bytes > 0
        ? ` (${formatBytesCompact(ev.downloaded_bytes)} / ${formatBytesCompact(ev.total_bytes)})`
        : "";
    return {
      label: `${percent}%`,
      percent,
      indeterminate: false,
      tooltip: `Downloading${versionLabel}: ${percent}%${bytesPart}`,
      isError: false,
      errorMessage: null,
    };
  }

  const downloaded = ev.downloaded_bytes > 0 ? formatBytesCompact(ev.downloaded_bytes) : "";
  return {
    label: downloaded || "Updating…",
    percent: null,
    indeterminate: true,
    tooltip: downloaded
      ? `Downloading${versionLabel}: ${downloaded}`
      : `Downloading${versionLabel}…`,
    isError: false,
    errorMessage: null,
  };
}
