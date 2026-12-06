import { createSignal, latest as readLatest } from "solid-js";

export type ServerBuildInfo = {
  built_time?: string;
  name?: string;
  rust_version?: string;
};

const STORAGE_KEY = "server_build_info_v1";

const readCachedServerBuildInfo = (): ServerBuildInfo => {
  if (typeof window === "undefined") return {};
  try {
    const raw = window.sessionStorage.getItem(STORAGE_KEY);
    if (!raw) return {};
    const parsed = JSON.parse(raw) as ServerBuildInfo;
    return parsed ?? {};
  } catch {
    return {};
  }
};

const sanitize = (value?: string | null): string | undefined => {
  if (typeof value !== "string") return undefined;
  const trimmed = value.trim();
  return trimmed.length > 0 ? trimmed : undefined;
};

// The value last written. Every API response reports the same build, so the
// comparison below runs against this plain variable and the signal, with its
// readers and the storage write, is touched only when a value changes.
let latest: ServerBuildInfo = readCachedServerBuildInfo();

const [serverBuildInfo, setServerBuildInfo] =
  createSignal<ServerBuildInfo>(latest);

export { serverBuildInfo };

/**
 * The build info including a write still held by a loading page. The first
 * answer arrives while the first page loads its data; the footer has nothing to
 * keep consistent with that page, so it fills in at once.
 */
export const latestServerBuildInfo = (): ServerBuildInfo => readLatest(serverBuildInfo);

/** Merges the non-empty fields of `partial` into the known build info. */
export const updateServerBuildInfo = (
  partial: Partial<ServerBuildInfo>,
): void => {
  const next: ServerBuildInfo = {
    built_time: sanitize(partial.built_time) ?? latest.built_time,
    name: sanitize(partial.name) ?? latest.name,
    rust_version: sanitize(partial.rust_version) ?? latest.rust_version,
  };
  if (
    next.built_time === latest.built_time &&
    next.name === latest.name &&
    next.rust_version === latest.rust_version
  ) {
    return;
  }
  latest = next;
  setServerBuildInfo(next);
  try {
    window.sessionStorage.setItem(STORAGE_KEY, JSON.stringify(next));
  } catch {
    // Storage may be full or disabled; the footer still has the value.
  }
};
