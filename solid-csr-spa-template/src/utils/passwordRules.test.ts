import { describe, expect, it } from "vitest";

import { passwordProblem } from "./passwordRules";

const bytes = (value: string) => new TextEncoder().encode(value).byteLength;

describe("password rules", () => {
  it("counts the minimum in bytes", () => {
    expect(bytes("Abcde1x")).toBe(7);
    expect(passwordProblem("Abcde1x")).toBe("too_short");
    expect(bytes("Abcde1xy")).toBe(8);
    expect(passwordProblem("Abcde1xy")).toBeNull();
  });

  it("counts the maximum in bytes, not characters", () => {
    // 41 Hangul syllables are 123 bytes; with "Aa1" and padding that is 128 or 129.
    const hangul = "가".repeat(41);
    const fits = `${hangul}Aa1zz`;
    const over = `${hangul}Aa1zzz`;
    expect(bytes(fits)).toBe(128);
    expect(passwordProblem(fits)).toBeNull();
    expect(bytes(over)).toBe(129);
    expect(over.length).toBeLessThan(128);
    expect(passwordProblem(over)).toBe("too_long");
  });

  it("accepts letter case outside ASCII, as the server does", () => {
    expect(passwordProblem("Пароль12")).toBeNull();
    expect(passwordProblem("Ünïcödé9")).toBeNull();
  });

  it.each([
    ["no digit", "Abcdefgh"],
    ["no uppercase", "abcdefg1"],
    ["no lowercase", "ABCDEFG1"],
    ["caseless letters only", "가나다라마바사1"],
    ["a digit that is not ASCII", "Abcdefg１"],
  ])("reports missing classes for %s", (_label, password) => {
    expect(passwordProblem(password)).toBe("missing_classes");
  });

  it("reports length before classes", () => {
    expect(passwordProblem("abc")).toBe("too_short");
    expect(passwordProblem("a".repeat(129))).toBe("too_long");
  });
});
