import { onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import { t } from "../state/i18n";

const ITEM_CLASS =
  "w-full text-start px-3 py-2 sm:px-4 sm:py-2 hover:bg-surface-2 rounded-sm flex items-center gap-2 text-xs sm:text-sm transition-colors duration-90";

/**
 * The signed-in account's menu in the desktop header. It is mounted only while
 * open. As the menu role promises, it takes focus when it opens and the arrow,
 * Home, and End keys move between its items; closing it belongs to the header,
 * which owns the button.
 */
export default function ProfileMenu(props: {
  /** An item that leaves the menu was chosen; the header closes it. */
  readonly onSelect: () => void;
  readonly onLogout: () => void;
}): JSX.Element {
  let menu: HTMLDivElement | undefined;
  const items = () =>
    Array.from(menu?.querySelectorAll<HTMLElement>('[role="menuitem"]') ?? []);

  onSettled(() => {
    items()[0]?.focus();
  });

  const onKeyDown = (event: KeyboardEvent) => {
    const all = items();
    if (all.length === 0) return;
    const current = all.findIndex((item) => item === document.activeElement);
    let next: number;
    switch (event.key) {
      case "ArrowDown":
        next = current < 0 ? 0 : (current + 1) % all.length;
        break;
      case "ArrowUp":
        next = current < 0 ? all.length - 1 : (current - 1 + all.length) % all.length;
        break;
      case "Home":
        next = 0;
        break;
      case "End":
        next = all.length - 1;
        break;
      default:
        return;
    }
    event.preventDefault();
    all[next]?.focus();
  };

  return (
    <div
      ref={(element) => (menu = element)}
      class="profile-menu absolute end-0 mt-2 w-48 bg-surface/95 text-ink rounded-sm shadow-lg py-1 z-50 border border-line transition-colors duration-90"
      role="menu"
      onKeyDown={onKeyDown}
    >
      <a
        href="/edit-profile"
        role="menuitem"
        class={ITEM_CLASS}
        // The address does not change when the editor is already open, so the
        // route change cannot be what closes the menu.
        onClick={() => props.onSelect()}
      >
        <svg
          width="18"
          height="18"
          fill="none"
          stroke="currentColor"
          stroke-width="2"
          viewBox="0 0 24 24"
          aria-hidden="true"
        >
          <path d="M12 20h9" />
          <path d="M16.5 3.5a2.121 2.121 0 113 3L7 19l-4 1 1-4 12.5-12.5z" />
        </svg>
        {t("top_bar.profile.edit")}
      </a>
      <button
        type="button"
        role="menuitem"
        class={ITEM_CLASS}
        onClick={() => props.onLogout()}
      >
        {/* The exit arrow leaves toward the end edge, so it mirrors. */}
        <svg
          width="18"
          height="18"
          fill="none"
          stroke="currentColor"
          stroke-width="2"
          viewBox="0 0 24 24"
          class="rtl:-scale-x-100"
          aria-hidden="true"
        >
          <path d="M17 16l4-4m0 0l-4-4m4 4H7m6 4v1a2 2 0 01-2 2h-3a2 2 0 01-2-2V7a2 2 0 012-2h3a2 2 0 012 2v1" />
        </svg>
        {t("top_bar.auth.logout")}
      </button>
    </div>
  );
}
