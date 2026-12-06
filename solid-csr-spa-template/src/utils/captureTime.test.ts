import { afterEach, describe, expect, it, vi } from "vitest";

import { formatCaptureTime, photographMonth } from "./captureTime";

const ZONES = ["Asia/Seoul", "America/Los_Angeles", "UTC"] as const;

/** Runs `read` as a viewer in each zone. */
const inEachZone = <T,>(read: () => T): T[] =>
  ZONES.map((zone) => {
    vi.stubEnv("TZ", zone);
    return read();
  });

afterEach(() => vi.unstubAllEnvs());

describe("photograph capture time", () => {
  // The last half hour of November on the camera: already December in Seoul.
  const SHOT_AT = "2026-11-30T23:30:00Z";

  it("changes the viewer's zone in this environment", () => {
    const hours = inEachZone(() => new Date(SHOT_AT).getHours());
    expect(hours).toEqual([8, 15, 23]);
  });

  it("shows the camera's wall clock to every viewer", () => {
    const shown = inEachZone(() => formatCaptureTime(SHOT_AT, "en-US"));
    expect(new Set(shown).size).toBe(1);
    expect(shown[0]).toContain("11/30/2026");
    expect(shown[0]).toContain("11:30:00 PM");
  });

  it("files the photograph under the camera's month for every viewer", () => {
    const months = inEachZone(() =>
      photographMonth(
        { photograph_shot_at: SHOT_AT, photograph_created_at: "2027-01-05T00:00:00Z" },
        "en-US",
      ),
    );
    for (const month of months) {
      expect(month).toEqual({ key: "2026-10", label: "November 2026" });
    }
  });

  it("files an undated photograph by its upload time in the viewer's zone", () => {
    const months = inEachZone(() =>
      photographMonth({ photograph_shot_at: null, photograph_created_at: SHOT_AT }, "en-US"),
    );
    expect(months.map((month) => month.label)).toEqual([
      "December 2026",
      "November 2026",
      "November 2026",
    ]);
    expect(months.map((month) => month.key)).toEqual(["2026-11", "2026-10", "2026-10"]);
    expect(
      photographMonth({ photograph_created_at: SHOT_AT }, "en-US").label,
    ).toBe(months[2]?.label);
  });

  it("orders month keys as dates", () => {
    const key = (shotAt: string) =>
      photographMonth({ photograph_shot_at: shotAt, photograph_created_at: shotAt }, "en-US").key;
    expect(key("2026-01-15T00:00:00Z") < key("2026-10-15T00:00:00Z")).toBe(true);
    expect(key("2025-12-31T23:59:59Z") < key("2026-01-01T00:00:00Z")).toBe(true);
  });
});
