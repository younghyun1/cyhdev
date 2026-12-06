import { describe, expect, it } from "vitest";
import { isolateAuto, isolateLtr } from "./bidi";

const codePoints = (value: string) =>
  Array.from(value, (character) => character.codePointAt(0));

describe("bidi isolates", () => {
  it("wraps a value in a left-to-right isolate", () => {
    expect(codePoints(isolateLtr("a"))).toEqual([0x2066, 0x61, 0x2069]);
    expect(isolateLtr(-12.5)).toBe("\u2066-12.5\u2069");
  });

  it("wraps text in a first-strong isolate", () => {
    expect(codePoints(isolateAuto("a"))).toEqual([0x2068, 0x61, 0x2069]);
    expect(isolateAuto("")).toBe("\u2068\u2069");
  });

  it("adds exactly two characters and keeps the value intact", () => {
    const uuid = "019d7f00-0000-7000-8000-000000000001";
    expect(isolateLtr(uuid).slice(1, -1)).toBe(uuid);
    expect(isolateLtr(uuid)).toHaveLength(uuid.length + 2);
    expect(isolateAuto(uuid)).toHaveLength(uuid.length + 2);
  });
});
