import { Loading, Show, lazy, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import {
  closeCommandPalette,
  commandPaletteOpen,
  isPaletteShortcut,
  setCommandPaletteOpen,
} from "../state/command_palette";

const CommandPalette = lazy(() => import("./CommandPalette"));

function isEditable(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return (
    target.isContentEditable ||
    target instanceof HTMLTextAreaElement ||
    (target instanceof HTMLInputElement && target.type !== "checkbox" && target.type !== "radio")
  );
}

/** True while a modal dialog is open; the appearance popover and other non-modal panels do not count. */
function modalDialogOpen(): boolean {
  return document.querySelector('[role="dialog"][aria-modal="true"]') !== null;
}

/**
 * Owns the Ctrl/Command+K shortcut and mounts the lazily loaded palette. The
 * shortcut is ignored inside other text fields, where editors may bind it,
 * and when a control has already handled it, such as the post editor's
 * toolbar making a link, but still closes the palette from its own input. It also does not open the
 * palette while another modal dialog owns the page: the palette would appear
 * beneath or beside that dialog and take the keyboard from an unfinished
 * confirmation.
 */
export default function CommandPaletteHost(): JSX.Element {
  onSettled(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!isPaletteShortcut(event) || event.defaultPrevented) return;
      if (
        !commandPaletteOpen() &&
        (isEditable(event.target) || modalDialogOpen())
      ) {
        return;
      }
      event.preventDefault();
      setCommandPaletteOpen(!commandPaletteOpen());
    };
    document.addEventListener("keydown", onKeyDown);
    return () => document.removeEventListener("keydown", onKeyDown);
  });

  return (
    <Show when={commandPaletteOpen()}>
      <Loading>
        <CommandPalette onClose={closeCommandPalette} />
      </Loading>
    </Show>
  );
}
