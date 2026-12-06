import { onCleanup } from "solid-js";
import { isCompositionKey } from "./composition";

type DismissableOptions = {
  /** The element holding both the control and what it opens; presses and focus inside it keep it open. */
  readonly root: () => HTMLElement | undefined;
  /** The control that opened it. Escape returns focus here. */
  readonly trigger: () => HTMLElement | undefined;
  /** Called once per dismissal; the helper has already stopped listening. */
  readonly onDismiss: () => void;
};

export type Dismissable = {
  /** Starts listening. Call when the popover opens. */
  readonly arm: () => void;
  /** Stops listening. Call when the owner closes the popover itself. */
  readonly disarm: () => void;
  /**
   * Whether it is listening, which is whether the popover is open. A toggle
   * reads this rather than its own signal, whose last write is readable only
   * after the next flush.
   */
  readonly armed: () => boolean;
};

/**
 * Dismissal for a popover that is not a modal dialog: a header menu, a
 * navigation group, the appearance panel. While armed it closes on a press
 * outside the root, on Escape (returning focus to the trigger), and when focus
 * moves to an element outside the root. It listens only while armed and stops
 * when its owner is disposed, so call it from a component.
 */
export function createDismissable(options: DismissableOptions): Dismissable {
  let armedRoot: HTMLElement | null = null;
  let armed = false;

  const disarm = () => {
    if (!armed) return;
    armed = false;
    document.removeEventListener("pointerdown", onPointerDown);
    document.removeEventListener("keydown", onKeyDown);
    armedRoot?.removeEventListener("focusout", onFocusOut);
    armedRoot = null;
  };
  const dismiss = () => {
    disarm();
    options.onDismiss();
  };

  function onPointerDown(event: PointerEvent): void {
    const root = options.root();
    if (root && event.target instanceof Node && root.contains(event.target)) return;
    dismiss();
  }
  function onKeyDown(event: KeyboardEvent): void {
    // During composition Escape cancels the conversion, and a modal dialog
    // above a popover claims Escape first and marks the event handled.
    if (event.key !== "Escape" || isCompositionKey(event) || event.defaultPrevented) return;
    dismiss();
    options.trigger()?.focus();
  }
  function onFocusOut(event: FocusEvent): void {
    // No next target means focus left the page or a native picker opened, not
    // that the reader moved on.
    const next = event.relatedTarget;
    if (next instanceof Node && !options.root()?.contains(next)) dismiss();
  }

  const arm = () => {
    if (armed) return;
    armed = true;
    document.addEventListener("pointerdown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    armedRoot = options.root() ?? null;
    armedRoot?.addEventListener("focusout", onFocusOut);
  };

  onCleanup(disarm);
  return { arm, disarm, armed: () => armed };
}
