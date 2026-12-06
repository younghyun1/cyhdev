import { describe, expect, it } from "vitest";

import { EN_US_DEFAULT_TEXTS } from "../i18n/defaults/en-us";
import { normalizeTexts } from "./i18n";

describe("server texts over the local catalog", () => {
  it("returns the catalog itself when the server changes nothing", () => {
    expect(normalizeTexts(EN_US_DEFAULT_TEXTS, { ...EN_US_DEFAULT_TEXTS })).toBe(EN_US_DEFAULT_TEXTS);
    expect(normalizeTexts(EN_US_DEFAULT_TEXTS, {})).toBe(EN_US_DEFAULT_TEXTS);
  });

  it("returns a new catalog carrying an overridden text", () => {
    const merged = normalizeTexts(EN_US_DEFAULT_TEXTS, {
      ...EN_US_DEFAULT_TEXTS,
      "common.close": "Dismiss",
    });
    expect(merged).not.toBe(EN_US_DEFAULT_TEXTS);
    expect(merged["common.close"]).toBe("Dismiss");
    expect(merged["common.cancel"]).toBe(EN_US_DEFAULT_TEXTS["common.cancel"]);
    expect(EN_US_DEFAULT_TEXTS["common.close"]).toBe("Close");
  });

  it("ignores empty texts and keys outside the catalog", () => {
    const merged = normalizeTexts(EN_US_DEFAULT_TEXTS, {
      "common.close": "",
      "not.a.catalog.key": "stray",
    });
    expect(merged).toBe(EN_US_DEFAULT_TEXTS);
    expect(Object.keys(merged)).not.toContain("not.a.catalog.key");
  });
});
