import { Show, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { t } from "../state/i18n";
import { createDismissable } from "../utils/dismissable";
import AccentPicker from "./AccentPicker";
import MotionToggle from "./MotionToggle";

/**
 * Header popover for the accent and the animation switch. The trigger shows the
 * active accent so the option is visible without opening it. Outside presses,
 * Escape, and tabbing past the end close the panel; Escape returns focus to the
 * trigger.
 */
export default function AppearanceMenu(): JSX.Element {
  const [open, setOpen] = createSignal(false);
  let root: HTMLDivElement | undefined;
  let trigger: HTMLButtonElement | undefined;

  const dismissable = createDismissable({
    root: () => root,
    trigger: () => trigger,
    onDismiss: () => setOpen(false),
  });
  const toggle = () => {
    if (dismissable.armed()) {
      setOpen(false);
      dismissable.disarm();
      return;
    }
    setOpen(true);
    dismissable.arm();
  };

  return (
    <div class="appearance-menu" ref={(element) => (root = element)}>
      <button
        ref={(element) => (trigger = element)}
        type="button"
        class="appearance-trigger"
        aria-label={t("appearance.label")}
        aria-haspopup="dialog"
        aria-expanded={open() ? "true" : "false"}
        title={t("appearance.label")}
        onClick={toggle}
      >
        <span class="appearance-trigger-dot" aria-hidden="true" />
      </button>
      <Show when={open()}>
        <div class="appearance-panel" role="dialog" aria-label={t("appearance.label")}>
          <div class="appearance-row appearance-row--stacked">
            <span class="appearance-row-label">{t("accent.label")}</span>
            <AccentPicker name="header-accent" />
          </div>
          <div class="appearance-row">
            <span class="appearance-row-label">{t("motion.label")}</span>
            <MotionToggle />
          </div>
        </div>
      </Show>
    </div>
  );
}
