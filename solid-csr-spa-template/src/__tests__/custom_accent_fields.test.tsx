import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { flush } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import CustomAccentFields from "../components/CustomAccentFields";
import { EN_US_DEFAULT_TEXTS } from "../i18n/defaults/en-us";
import { customColor } from "../state/accent";
import { setCustomAccent } from "../state/custom_accent";
import { setLocaleSignal, setTexts } from "../state/i18n";

const field = () =>
  screen.getByRole("textbox", { name: EN_US_DEFAULT_TEXTS["accent.custom_rgb"] }) as HTMLInputElement;

describe("custom accent fields", () => {
  beforeEach(() => {
    setLocaleSignal("en-US");
    setTexts(EN_US_DEFAULT_TEXTS);
    setCustomAccent("#ff7828");
    flush();
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
  });

  it("follows a color applied from elsewhere", () => {
    const warn = vi.spyOn(console, "warn");
    render(() => <CustomAccentFields />);
    expect(field().value).toBe("255, 120, 40");

    // The other appearance menu (header or drawer) applies a new color.
    setCustomAccent("#123456");
    flush();

    expect(field().value).toBe("18, 52, 86");
    expect(warn.mock.calls.flat().join("\n")).not.toContain("STRICT_READ_UNTRACKED");
  });

  it("keeps typed text that already names the applied color", () => {
    render(() => <CustomAccentFields />);
    fireEvent.input(field(), { target: { value: "255,1,2" } });
    flush();

    expect(customColor()).toBe("#ff0102");
    expect(field().value).toBe("255,1,2");
  });

  it("keeps an unfinished value as typed", () => {
    render(() => <CustomAccentFields />);
    fireEvent.input(field(), { target: { value: "255, 1" } });
    flush();

    expect(customColor()).toBe("#ff7828");
    expect(field().value).toBe("255, 1");
  });
});
