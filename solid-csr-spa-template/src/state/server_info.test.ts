import { flush } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const STORAGE_KEY = "server_build_info_v1";
const BUILD = { built_time: "2026-11-30T10:00:00Z", name: "axum 0.9", rust_version: "rustc 1.99" };

/**
 * A fresh copy of the module, which reads its cache when it is first loaded.
 * `current` reads the value after pending writes have been applied.
 */
const load = async () => {
  vi.resetModules();
  const { serverBuildInfo, updateServerBuildInfo } = await import("./server_info");
  const current = () => {
    flush();
    return serverBuildInfo();
  };
  return { current, updateServerBuildInfo };
};

describe("server build info", () => {
  let setItem: ReturnType<typeof vi.spyOn>;

  beforeEach(() => {
    sessionStorage.clear();
    setItem = vi.spyOn(Storage.prototype, "setItem");
  });

  afterEach(() => setItem.mockRestore());

  it("stores a new value once and ignores the same value afterwards", async () => {
    const { current, updateServerBuildInfo } = await load();
    updateServerBuildInfo(BUILD);
    const first = current();
    expect(first).toEqual(BUILD);
    expect(setItem).toHaveBeenCalledTimes(1);
    expect(JSON.parse(sessionStorage.getItem(STORAGE_KEY) ?? "null")).toEqual(BUILD);

    // What every later response of the same deployment reports.
    updateServerBuildInfo({ ...BUILD });
    updateServerBuildInfo({ built_time: ` ${BUILD.built_time} ` });
    updateServerBuildInfo({});
    expect(current()).toBe(first);
    expect(setItem).toHaveBeenCalledTimes(1);
  });

  it("merges a changed field and stores it", async () => {
    const { current, updateServerBuildInfo } = await load();
    updateServerBuildInfo(BUILD);
    const first = current();
    updateServerBuildInfo({ rust_version: "rustc 2.00", name: "  " });
    expect(current()).not.toBe(first);
    expect(current()).toEqual({ ...BUILD, rust_version: "rustc 2.00" });
    expect(setItem).toHaveBeenCalledTimes(2);
  });

  it("starts from the cached value and does not rewrite it", async () => {
    sessionStorage.setItem(STORAGE_KEY, JSON.stringify(BUILD));
    setItem.mockClear();
    const { current, updateServerBuildInfo } = await load();
    expect(current()).toEqual(BUILD);
    updateServerBuildInfo(BUILD);
    expect(setItem).not.toHaveBeenCalled();
  });

  it("keeps the value when storage refuses the write", async () => {
    setItem.mockImplementation(() => {
      throw new Error("quota");
    });
    const { current, updateServerBuildInfo } = await load();
    expect(() => updateServerBuildInfo(BUILD)).not.toThrow();
    expect(current()).toEqual(BUILD);
  });
});
