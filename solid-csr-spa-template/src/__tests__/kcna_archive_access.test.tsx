import { cleanup, render } from "@solidjs/testing-library";
import { createRoot, flush } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { ADMIN_WORKSPACE_LINKS } from "../components/admin/navigation";
import ArchiveEntryCard from "../components/kcna_archive/ArchiveEntryCard";
import { canManageArchive, canViewArchive, useArchiveAccess } from "../components/kcna_archive/access";
import { ARCHIVE_NAV_LINK, NAV_ITEMS, NAV_LINKS, visibleGroupLinks } from "../components/PublicNavigation";
import { EN_US_DEFAULT_TEXTS } from "../i18n/defaults/en-us";
import { sessionAnonymous, sessionLeaving, sessionReset, sessionUserUpdated } from "../state/auth";
import { setLocaleSignal, setTexts } from "../state/i18n";
import { archiveAccess, NO_ARCHIVE_ACCESS, setArchiveAccess } from "../state/kcna_archive_access";
import { ARCHIVE_ADMIN_PATH, ARCHIVE_PATH } from "../utils/kcna_archive/routes";
import { signIn, testAccount } from "./session_fixture";

const entryLinks = (container: HTMLElement): HTMLAnchorElement[] =>
  Array.from(container.querySelectorAll<HTMLAnchorElement>(`a[href="${ARCHIVE_PATH}"]`));

const projectsGroup = () => {
  const group = NAV_ITEMS.find(
    (item) => item.kind === "group" && item.labelKey === "top_bar.nav.projects_group",
  );
  if (group?.kind !== "group") throw new Error("the Projects menu is missing");
  return group;
};

beforeEach(() => {
  sessionAnonymous();
  setArchiveAccess(NO_ARCHIVE_ACCESS);
  setLocaleSignal("en-US");
  setTexts(EN_US_DEFAULT_TEXTS);
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("archive entry on the Projects page", () => {
  it("shows nothing before the session or the server's answer is known", () => {
    sessionReset();
    setArchiveAccess(null);
    expect(render(() => <ArchiveEntryCard />).container.textContent).toBe("");
    cleanup();
    signIn();
    expect(render(() => <ArchiveEntryCard />).container.textContent).toBe("");
  });

  it("shows nothing to a signed-out visitor, even if a stale answer says yes", () => {
    setArchiveAccess({ canRead: true, adminOnly: false });
    const result = render(() => <ArchiveEntryCard />);
    expect(entryLinks(result.container)).toHaveLength(0);
    expect(result.container.textContent).not.toContain("KCNA");
  });

  it("shows nothing to a member who is not listed", () => {
    signIn();
    expect(render(() => <ArchiveEntryCard />).container.textContent).toBe("");
  });

  it("shows the card without a badge to a listed member", () => {
    signIn();
    setArchiveAccess({ canRead: true, adminOnly: false });
    const result = render(() => <ArchiveEntryCard />);
    const [link] = entryLinks(result.container);
    expect(link?.textContent).toContain("KCNA Archive");
    expect(link?.querySelector(".kcna-badge")).toBeNull();
  });

  it("marks the archive for a superuser while nobody else is listed", () => {
    signIn("superuser");
    setArchiveAccess({ canRead: true, adminOnly: true });
    const result = render(() => <ArchiveEntryCard />);
    const [link] = entryLinks(result.container);
    expect(link?.querySelector(".kcna-badge")?.textContent).toBe("Administrators only");
  });

  it("appears and disappears as the access changes", async () => {
    signIn();
    setArchiveAccess({ canRead: true, adminOnly: false });
    const result = render(() => <ArchiveEntryCard />);
    expect(entryLinks(result.container)).toHaveLength(1);
    setArchiveAccess(NO_ARCHIVE_ACCESS);
    await Promise.resolve();
    expect(entryLinks(result.container)).toHaveLength(0);
  });
});

describe("archive navigation entries", () => {
  it("is under Projects only for a visitor who may read it", () => {
    expect(NAV_LINKS.some((link) => link.href.startsWith(ARCHIVE_PATH))).toBe(false);
    expect(visibleGroupLinks(projectsGroup()).some((link) => link.href === ARCHIVE_PATH)).toBe(false);
    expect(ARCHIVE_NAV_LINK.visible()).toBe(false);

    signIn();
    setArchiveAccess({ canRead: true, adminOnly: false });
    flush();
    expect(ARCHIVE_NAV_LINK.visible()).toBe(true);
    const links = visibleGroupLinks(projectsGroup());
    expect(links[links.length - 1]).toMatchObject({ href: ARCHIVE_PATH, labelKey: "kcna.title" });
  });

  it("puts the access setting, not the archive, in the admin workspace", () => {
    const hrefs: ReadonlyArray<string> = ADMIN_WORKSPACE_LINKS.map((link) => link.href);
    expect(hrefs).toContain(ARCHIVE_ADMIN_PATH);
    expect(hrefs).not.toContain(ARCHIVE_PATH);
  });

  it("separates reading from managing", () => {
    signIn();
    setArchiveAccess({ canRead: true, adminOnly: false });
    flush();
    expect(canViewArchive()).toBe(true);
    expect(canManageArchive()).toBe(false);
    signIn("superuser");
    flush();
    expect(canManageArchive()).toBe(true);
  });
});

describe("archive access requests", () => {
  const ACCESS = { canRead: true, adminOnly: false };

  /** Answers every request with the access above and counts the archive ones. */
  const stubAccess = () => {
    const fetchMock = vi.fn(
      async (_input: RequestInfo | URL, _init?: RequestInit) =>
        new Response(JSON.stringify({ success: true, data: ACCESS, meta: {} }), { status: 200 }),
    );
    vi.stubGlobal("fetch", fetchMock);
    return fetchMock;
  };

  const settle = async (): Promise<void> => {
    flush();
    await new Promise((resolve) => setTimeout(resolve, 0));
    flush();
  };

  // Disposed after each case, also a failed one, so a hook cannot outlive it.
  let dispose: (() => void) | undefined;
  const mountHook = (): void => {
    dispose = createRoot((disposeRoot) => {
      useArchiveAccess();
      return disposeRoot;
    });
  };
  afterEach(() => {
    dispose?.();
    dispose = undefined;
  });

  it("asks once for a signed-in account", async () => {
    const fetchMock = stubAccess();
    mountHook();
    signIn();
    await settle();
    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(String(fetchMock.mock.calls[0]?.[0])).toContain("/api/kcna-archive/access");
    expect(archiveAccess()).toEqual(ACCESS);
  });

  it("does not ask for an account that was just deleted", async () => {
    const fetchMock = stubAccess();
    mountHook();
    signIn();
    await settle();
    expect(fetchMock).toHaveBeenCalledTimes(1);

    // Still authenticated, so the receipt page stays, but with no account.
    sessionLeaving();
    await settle();
    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(archiveAccess()).toEqual(NO_ARCHIVE_ACCESS);
  });

  it("does not ask again when the same account's profile changes", async () => {
    const fetchMock = stubAccess();
    mountHook();
    signIn();
    await settle();
    expect(fetchMock).toHaveBeenCalledTimes(1);

    sessionUserUpdated(testAccount({ user_name: "renamed" }));
    await settle();
    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(archiveAccess()).toEqual(ACCESS);
  });

  it("asks again for another account", async () => {
    const fetchMock = stubAccess();
    mountHook();
    signIn();
    await settle();
    signIn("member", testAccount({ user_id: "22222222-2222-4222-8222-222222222222" }));
    await settle();
    expect(fetchMock).toHaveBeenCalledTimes(2);
  });
});
