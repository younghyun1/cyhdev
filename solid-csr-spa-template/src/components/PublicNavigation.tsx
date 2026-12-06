import {
  For,
  Show,
  type Component,
  createSignal,
  createUniqueId,
} from "solid-js";

import type { UiTextKey } from "../i18n/keys";
import { t } from "../state/i18n";
import { createDismissable } from "../utils/dismissable";
import { ARCHIVE_PATH } from "../utils/kcna_archive/routes";
import { canViewArchive } from "./kcna_archive/access";

type NavLink = {
  href: string;
  labelKey: UiTextKey;
};

/** A link only some visitors see; it stays out of the public link list. */
type GatedNavLink = NavLink & { readonly visible: () => boolean };

type NavGroup = {
  kind: "group";
  labelKey: UiTextKey;
  links: ReadonlyArray<NavLink>;
  gated?: ReadonlyArray<GatedNavLink>;
};

type NavItem = { kind: "link"; link: NavLink } | NavGroup;

/** The archive's entry, for the Projects menu and the command palette. */
export const ARCHIVE_NAV_LINK: GatedNavLink = {
  href: ARCHIVE_PATH,
  labelKey: "kcna.title",
  visible: canViewArchive,
};

/** A group's links for this visitor: the public ones, then the gated ones they may see. */
export const visibleGroupLinks = (group: NavGroup): ReadonlyArray<NavLink> => [
  ...group.links,
  ...(group.gated ?? []).filter((link) => link.visible()),
];

export const NAV_ITEMS: ReadonlyArray<NavItem> = [
  {
    kind: "link",
    link: { href: "/", labelKey: "top_bar.nav.home" },
  },
  {
    kind: "group",
    labelKey: "top_bar.nav.about_group",
    links: [
      { href: "/about", labelKey: "top_bar.nav.about" },
      { href: "/about-blog", labelKey: "top_bar.nav.about_blog" },
      { href: "/backend-stats", labelKey: "top_bar.nav.backend_stats" },
    ],
  },
  {
    kind: "link",
    link: { href: "/blog", labelKey: "top_bar.nav.blog" },
  },
  {
    kind: "group",
    labelKey: "top_bar.nav.community_group",
    links: [
      { href: "/forum", labelKey: "top_bar.nav.forum" },
      { href: "/live-chat", labelKey: "top_bar.nav.live_chat" },
      { href: "/visitor-board", labelKey: "top_bar.nav.visitor_board" },
    ],
  },
  {
    kind: "link",
    link: { href: "/photographs", labelKey: "top_bar.nav.photographs" },
  },
  {
    kind: "group",
    labelKey: "top_bar.nav.projects_group",
    links: [
      { href: "/projects", labelKey: "top_bar.nav.projects" },
      { href: "/minecraft", labelKey: "top_bar.nav.minecraft" },
      { href: "/geo-ip-db", labelKey: "top_bar.nav.geo_ip" },
      {
        href: "/eu5-locations-db",
        labelKey: "top_bar.nav.eu5_locations_db",
      },
    ],
    gated: [ARCHIVE_NAV_LINK],
  },
];

export const NAV_LINKS: ReadonlyArray<NavLink> = NAV_ITEMS.flatMap((item) =>
  item.kind === "link" ? [item.link] : item.links,
);

type PublicNavigationProps = {
  variant: "desktop" | "mobile";
  isActive: (href: string) => boolean;
  onNavigate?: () => void;
};

type NavigationGroupProps = {
  group: NavGroup;
  variant: "desktop" | "mobile";
  isActive: (href: string) => boolean;
  open: boolean;
  /** The group's button was pressed; the navigation decides what opens. */
  onToggle: (root: HTMLElement, trigger: HTMLElement) => void;
  /** One of the group's links was followed. */
  onFollow: () => void;
};

/** One group: its button and, while open, its links. */
const NavigationGroup: Component<NavigationGroupProps> = (props) => {
  const panelId = createUniqueId();
  let root: HTMLLIElement | undefined;
  let trigger: HTMLButtonElement | undefined;
  const active = () =>
    visibleGroupLinks(props.group).some((link) => props.isActive(link.href));

  return (
    <li
      ref={(element) => (root = element)}
      class={props.variant === "desktop" ? "site-nav-cell" : ""}
    >
      <button
        ref={(element) => (trigger = element)}
        type="button"
        aria-expanded={props.open ? "true" : "false"}
        aria-controls={panelId}
        onClick={() => {
          if (root && trigger) props.onToggle(root, trigger);
        }}
        class={
          props.variant === "desktop"
            ? [
                "site-nav-control site-nav-control--group",
                active() && "site-nav-control--active",
              ]
            : [
                "w-full cursor-pointer appearance-none border-0 bg-transparent px-4 py-2 text-start font-mono text-sm rounded-sm transition-colors after:ms-1 after:content-['▾']",
                active()
                  ? "text-ink bg-surface-2 border-s-2 border-accent"
                  : "text-ink-muted hover:text-ink hover:bg-surface-2",
              ]
        }
      >
        <span class={props.variant === "desktop" ? "site-nav-label" : undefined}>
          {t(props.group.labelKey)}
        </span>
      </button>
      <Show when={props.open}>
        <ul
          id={panelId}
          class={
            props.variant === "desktop"
              ? "site-nav-panel"
              : "mt-1 space-y-1 ps-3"
          }
        >
          <For each={visibleGroupLinks(props.group)}>
            {(link) => (
              <li>
                <a
                  href={link.href}
                  aria-current={props.isActive(link.href) ? "page" : undefined}
                  class={[
                    "block truncate rounded-sm px-3 py-2 font-mono text-sm transition-colors",
                    props.isActive(link.href)
                      ? "bg-surface-2 text-ink"
                      : "text-ink-muted hover:bg-surface-2 hover:text-ink",
                  ]}
                  onClick={() => props.onFollow()}
                >
                  {t(link.labelKey)}
                </a>
              </li>
            )}
          </For>
        </ul>
      </Show>
    </li>
  );
};

const PublicNavigation: Component<PublicNavigationProps> = (props) => {
  // At most one group is open. The plain variable is what the handlers read,
  // because a signal write is readable only after the next flush.
  let openKey: UiTextKey | null = null;
  const [openGroup, setOpenGroup] = createSignal<UiTextKey | null>(null);
  let openRoot: HTMLElement | undefined;
  let openTrigger: HTMLElement | undefined;

  // An outside press, Escape, or focus leaving the open group closes it.
  // Escape returns focus to the group's button, which would otherwise be lost
  // with the link that had it. What counts as inside depends on the variant;
  // see `toggle`.
  const dismissable = createDismissable({
    root: () => openRoot,
    trigger: () => openTrigger,
    onDismiss: () => {
      openKey = null;
      setOpenGroup(null);
    },
  });
  const close = () => {
    dismissable.disarm();
    openKey = null;
    setOpenGroup(null);
  };
  const toggle = (key: UiTextKey, root: HTMLElement, trigger: HTMLElement) => {
    const wasOpen = openKey === key;
    close();
    if (wasOpen) return;
    // The desktop panel floats over the page, so the group alone is inside. In
    // the drawer the open group's links push every item below them down: if a
    // press on one of those items closed the group, the item would move away
    // before the press became a click, and the tap would land on another item
    // or on nothing. There the whole list is inside, and opening another group
    // still closes this one through `toggle`.
    openRoot = props.variant === "mobile" ? (root.parentElement ?? root) : root;
    openTrigger = trigger;
    openKey = key;
    setOpenGroup(key);
    dismissable.arm();
  };
  const navigate = () => {
    close();
    props.onNavigate?.();
  };

  return (
    <For each={NAV_ITEMS}>
      {(item) =>
        item.kind === "link" ? (
          <li class={props.variant === "desktop" ? "site-nav-cell" : ""}>
            <a
              href={item.link.href}
              aria-current={props.isActive(item.link.href) ? "page" : undefined}
              class={
                props.variant === "desktop"
                  ? [
                      "site-nav-control",
                      props.isActive(item.link.href) && "site-nav-control--active",
                    ]
                  : [
                      "block px-4 py-2 font-mono text-sm rounded-sm transition-colors",
                      props.isActive(item.link.href)
                        ? "text-ink bg-surface-2 border-s-2 border-accent"
                        : "text-ink-muted hover:text-ink hover:bg-surface-2",
                    ]
              }
              onClick={navigate}
            >
              <span class={props.variant === "desktop" ? "site-nav-label" : undefined}>
                {t(item.link.labelKey)}
              </span>
            </a>
          </li>
        ) : (
          <NavigationGroup
            group={item}
            variant={props.variant}
            isActive={props.isActive}
            open={openGroup() === item.labelKey}
            onToggle={(root, trigger) => toggle(item.labelKey, root, trigger)}
            onFollow={navigate}
          />
        )
      }
    </For>
  );
};

export default PublicNavigation;
