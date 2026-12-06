import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { flush } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { navigate } = vi.hoisted(() => ({ navigate: vi.fn() }));

vi.mock("@solidjs/router", () => ({ useNavigate: () => navigate }));

import CommandPalette from "../components/CommandPalette";
import { EN_US_DEFAULT_TEXTS } from "../i18n/defaults/en-us";
import { sessionAnonymous, sessionReset } from "../state/auth";
import { setLocaleSignal, setTexts } from "../state/i18n";

const input = () => screen.getByRole("combobox") as HTMLInputElement;
const activeOption = () => input().getAttribute("aria-activedescendant");

describe("command palette", () => {
  const onClose = vi.fn();
  // jsdom has no layout, so it does not implement scrolling an option into view.
  const scrollIntoView = vi.fn();

  beforeEach(() => {
    Object.assign(Element.prototype, { scrollIntoView });
    setLocaleSignal("en-US");
    setTexts(EN_US_DEFAULT_TEXTS);
    sessionAnonymous();
    flush();
    onClose.mockReset();
    navigate.mockReset();
    render(() => <CommandPalette onClose={onClose} />);
  });

  afterEach(async () => {
    // Moving the active option scrolls it into view a microtask later.
    await Promise.resolve();
    cleanup();
    Reflect.deleteProperty(Element.prototype, "scrollIntoView");
    sessionReset();
    flush();
    document.body.style.overflow = "";
  });

  it("leaves Enter, the arrows, and Escape to an input method that is composing", () => {
    const before = activeOption();
    fireEvent.keyDown(input(), { key: "ArrowDown", isComposing: true });
    fireEvent.keyDown(input(), { key: "Enter", isComposing: true });
    fireEvent.keyDown(input(), { key: "Escape", isComposing: true });
    // Safari reports the committing key press with key code 229 and no composing flag.
    fireEvent.keyDown(input(), { key: "Enter", keyCode: 229 });
    flush();
    expect(activeOption()).toBe(before);
    expect(navigate).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
    expect(screen.getByRole("dialog")).toBeTruthy();
  });

  it("runs the active entry on Enter once composition is over", () => {
    fireEvent.keyDown(input(), { key: "ArrowDown" });
    flush();
    expect(activeOption()).toBe("cmdk-option-1");
    fireEvent.keyDown(input(), { key: "ArrowUp" });
    flush();
    expect(activeOption()).toBe("cmdk-option-0");
    fireEvent.keyDown(input(), { key: "Enter" });
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(navigate).toHaveBeenCalledWith("/");
  });

  it("gives each run of ranked results its own heading id", () => {
    fireEvent.input(input(), { target: { value: "ba" } });
    flush();
    const headings = Array.from(document.querySelectorAll<HTMLElement>(".cmdk-group"));
    const labels = headings.map((heading) => heading.textContent);
    // The ranking interleaves groups, so one group name heads more than one run.
    expect(new Set(labels).size).toBeLessThan(labels.length);
    const ids = headings.map((heading) => heading.id);
    expect(new Set(ids).size).toBe(ids.length);

    const lists = Array.from(document.querySelectorAll<HTMLElement>('ul[role="group"]'));
    expect(lists).toHaveLength(headings.length);
    lists.forEach((list, index) => {
      expect(list.getAttribute("aria-labelledby")).toBe(headings[index]?.id);
      expect(list.previousElementSibling).toBe(headings[index]);
    });
  });
});
