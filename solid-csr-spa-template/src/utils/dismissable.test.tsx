import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";
import { type Dismissable, createDismissable } from "./dismissable";

afterEach(() => cleanup());

/** A popover that is always rendered, so the tests exercise only the listeners. */
function mount(onDismiss: () => void): Dismissable {
  let dismissable: Dismissable | undefined;
  const Popover = () => {
    let root: HTMLDivElement | undefined;
    let trigger: HTMLButtonElement | undefined;
    dismissable = createDismissable({
      root: () => root,
      trigger: () => trigger,
      onDismiss,
    });
    return (
      <>
        <div ref={(element) => (root = element)}>
          <button ref={(element) => (trigger = element)} type="button">
            Trigger
          </button>
          <button type="button">Inside</button>
        </div>
        <button type="button">Outside</button>
      </>
    );
  };
  render(() => <Popover />);
  if (dismissable === undefined) throw new Error("expected the popover to mount");
  return dismissable;
}

const button = (name: string) => screen.getByRole("button", { name });

describe("popover dismissal", () => {
  it("does nothing until it is armed", () => {
    const onDismiss = vi.fn();
    const dismissable = mount(onDismiss);
    expect(dismissable.armed()).toBe(false);
    fireEvent.pointerDown(button("Outside"));
    fireEvent.keyDown(document, { key: "Escape" });
    fireEvent.focusOut(button("Inside"), { relatedTarget: button("Outside") });
    expect(onDismiss).not.toHaveBeenCalled();
  });

  it("closes on a press outside the root, and only once", () => {
    const onDismiss = vi.fn();
    const dismissable = mount(onDismiss);
    dismissable.arm();
    fireEvent.pointerDown(button("Inside"));
    fireEvent.pointerDown(button("Trigger"));
    expect(onDismiss).not.toHaveBeenCalled();
    expect(dismissable.armed()).toBe(true);
    fireEvent.pointerDown(button("Outside"));
    expect(onDismiss).toHaveBeenCalledTimes(1);
    // A dismissal disarms before it reports, so the owner can reopen at once.
    expect(dismissable.armed()).toBe(false);
    fireEvent.pointerDown(button("Outside"));
    expect(onDismiss).toHaveBeenCalledTimes(1);
  });

  it("closes on Escape and returns focus to the trigger", () => {
    const onDismiss = vi.fn();
    const dismissable = mount(onDismiss);
    dismissable.arm();
    button("Inside").focus();
    fireEvent.keyDown(button("Inside"), { key: "Enter" });
    expect(onDismiss).not.toHaveBeenCalled();
    fireEvent.keyDown(button("Inside"), { key: "Escape" });
    expect(onDismiss).toHaveBeenCalledTimes(1);
    expect(document.activeElement).toBe(button("Trigger"));
  });

  it("leaves Escape to an input method or to a dialog that already handled it", () => {
    const onDismiss = vi.fn();
    const dismissable = mount(onDismiss);
    dismissable.arm();
    fireEvent.keyDown(button("Inside"), { key: "Escape", isComposing: true });
    // Safari reports the committing key press with key code 229 and no composing flag.
    fireEvent.keyDown(button("Inside"), { key: "Escape", keyCode: 229 });
    const claim = (event: KeyboardEvent) => event.preventDefault();
    document.addEventListener("keydown", claim, true);
    fireEvent.keyDown(button("Inside"), { key: "Escape" });
    document.removeEventListener("keydown", claim, true);
    expect(onDismiss).not.toHaveBeenCalled();
  });

  it("closes when focus moves outside, but not when it has no next target", () => {
    const onDismiss = vi.fn();
    const dismissable = mount(onDismiss);
    dismissable.arm();
    fireEvent.focusOut(button("Trigger"), { relatedTarget: button("Inside") });
    // A native color picker or another window takes focus without naming a target.
    fireEvent.focusOut(button("Inside"), { relatedTarget: null });
    expect(onDismiss).not.toHaveBeenCalled();
    fireEvent.focusOut(button("Inside"), { relatedTarget: button("Outside") });
    expect(onDismiss).toHaveBeenCalledTimes(1);
  });

  it("stops listening when disarmed and when its owner is disposed", () => {
    const onDismiss = vi.fn();
    const dismissable = mount(onDismiss);
    dismissable.arm();
    dismissable.disarm();
    fireEvent.pointerDown(button("Outside"));
    fireEvent.keyDown(document, { key: "Escape" });
    expect(onDismiss).not.toHaveBeenCalled();

    dismissable.arm();
    cleanup();
    fireEvent.pointerDown(document.body);
    fireEvent.keyDown(document, { key: "Escape" });
    expect(onDismiss).not.toHaveBeenCalled();
  });
});
