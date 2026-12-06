import { cleanup, render, screen, waitFor } from "@solidjs/testing-library";
import { flush } from "solid-js";
import { afterEach, describe, expect, it, vi } from "vitest";

// The real palette needs the router; the host only decides whether to mount it.
vi.mock("../components/CommandPalette", () => ({
  default: () => <div role="dialog" aria-modal="true" aria-label="Command palette" />,
}));

import CommandPaletteHost from "../components/CommandPaletteHost";
import { MobileDialog } from "../components/MobileDialog";
import { closeCommandPalette, commandPaletteOpen } from "../state/command_palette";

afterEach(() => {
  cleanup();
  closeCommandPalette();
  flush();
  document.body.style.overflow = "";
});

const pressShortcut = (target: Element) => {
  const event = new KeyboardEvent("keydown", {
    key: "k",
    ctrlKey: true,
    bubbles: true,
    cancelable: true,
  });
  target.dispatchEvent(event);
  flush();
  return event;
};

describe("command palette shortcut", () => {
  it("opens from a button and closes again", async () => {
    render(() => (
      <>
        <button type="button">Page control</button>
        <CommandPaletteHost />
      </>
    ));
    const control = screen.getByRole("button", { name: "Page control" });
    await waitFor(() => {
      const event = pressShortcut(control);
      expect(event.defaultPrevented).toBe(true);
      expect(commandPaletteOpen()).toBe(true);
    });
    expect(await screen.findByRole("dialog", { name: "Command palette" })).toBeTruthy();

    pressShortcut(control);
    expect(commandPaletteOpen()).toBe(false);
  });

  it("stays out of text fields", async () => {
    render(() => (
      <>
        <input type="text" aria-label="Editor" />
        <CommandPaletteHost />
      </>
    ));
    await Promise.resolve();
    const event = pressShortcut(screen.getByRole("textbox", { name: "Editor" }));
    expect(event.defaultPrevented).toBe(false);
    expect(commandPaletteOpen()).toBe(false);
  });

  it("does not open while another modal dialog owns the page", async () => {
    render(() => (
      <>
        <div id="app-root" />
        <MobileDialog onClose={() => {}} overlayClass="overlay" panelClass="panel" ariaLabel="Confirm">
          <input type="checkbox" aria-label="Acknowledge" />
          <button type="button">Apply</button>
        </MobileDialog>
        <CommandPaletteHost />
      </>
    ));
    await screen.findByRole("dialog", { name: "Confirm" });
    // A checkbox and a button are not text fields, so only the dialog stops the shortcut.
    for (const control of [
      screen.getByRole("checkbox", { name: "Acknowledge" }),
      screen.getByRole("button", { name: "Apply" }),
    ]) {
      const event = pressShortcut(control);
      expect(event.defaultPrevented).toBe(false);
      expect(commandPaletteOpen()).toBe(false);
    }
    expect(screen.queryByRole("dialog", { name: "Command palette" })).toBeNull();
  });

  it("leaves a shortcut that a control on the page has already handled", async () => {
    render(() => (
      <>
        <button type="button">Plain</button>
        <button type="button" onKeyDown={(event) => event.preventDefault()}>
          Link
        </button>
        <CommandPaletteHost />
      </>
    ));
    // The palette opens from an ordinary control, so the listener is in place.
    await waitFor(() => {
      pressShortcut(screen.getByRole("button", { name: "Plain" }));
      expect(commandPaletteOpen()).toBe(true);
    });
    closeCommandPalette();
    flush();
    pressShortcut(screen.getByRole("button", { name: "Link" }));
    expect(commandPaletteOpen()).toBe(false);
  });

  it("still opens beside a popover that is not modal", async () => {
    render(() => (
      <>
        <div role="dialog" aria-label="Appearance">
          <button type="button">Swatch</button>
        </div>
        <CommandPaletteHost />
      </>
    ));
    const swatch = screen.getByRole("button", { name: "Swatch" });
    await waitFor(() => {
      pressShortcut(swatch);
      expect(commandPaletteOpen()).toBe(true);
    });
  });
});
