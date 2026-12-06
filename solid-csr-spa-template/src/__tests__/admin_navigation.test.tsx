import { cleanup, render } from "@solidjs/testing-library";
import { flush } from "solid-js";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

import AdminNavigation from "../components/AdminNavigation";
import { ADMIN_DEFAULT_HREF } from "../components/admin/navigation";
import { EN_US_DEFAULT_TEXTS } from "../i18n/defaults/en-us";
import { handleAdminForbiddenResponse } from "../services/api";
import { isSuperuser, sessionAnonymous } from "../state/auth";
import { setLocaleSignal, setTexts } from "../state/i18n";
import { signIn } from "./session_fixture";

const renderedHrefs = (container: HTMLElement): ReadonlyArray<string> =>
  Array.from(
    container.querySelectorAll("a"),
    (link) => link.getAttribute("href"),
  ).filter((href): href is string => href !== null);

describe("administration navigation", () => {
  beforeEach(() => {
    sessionAnonymous();
    setLocaleSignal("en-US");
    setTexts(EN_US_DEFAULT_TEXTS);
  });

  afterEach(() => cleanup());

  it("drops stale admin controls after an authoritative admin denial", async () => {
    signIn("superuser");
    await Promise.resolve();
    handleAdminForbiddenResponse("/api/admin/media-cleanup/unresolved");
    await Promise.resolve();
    expect(isSuperuser()).toBe(false);

    signIn("superuser");
    await Promise.resolve();
    handleAdminForbiddenResponse("/api/administrator-profile");
    await Promise.resolve();
    expect(isSuperuser()).toBe(true);
  });

  it("stays absent until authentication confirms superuser access", () => {
    signIn("pending");
    const result = render(() => (
      <AdminNavigation
        variant="desktop"
        isActive={() => false}
      />
    ));

    expect(renderedHrefs(result.container)).toEqual([]);

    signIn("member");
    flush();
    expect(renderedHrefs(result.container)).toEqual([]);

    signIn("superuser");
    flush();
    expect(renderedHrefs(result.container)).toEqual([ADMIN_DEFAULT_HREF]);

    sessionAnonymous();
    flush();
    expect(renderedHrefs(result.container)).toEqual([]);
  });

  it.each(["desktop", "mobile"] as const)(
    "renders one plain admin link in the %s navigation",
    (variant) => {
      signIn("superuser");

      const result = render(() => (
        <AdminNavigation
          variant={variant}
          isActive={() => false}
        />
      ));

      expect(renderedHrefs(result.container)).toEqual([ADMIN_DEFAULT_HREF]);
      expect(result.container.querySelector("details")).toBeNull();
      expect(result.container.querySelector("summary")).toBeNull();
    },
  );

  it("marks the single link active across admin routes", () => {
    signIn("superuser");

    const result = render(() => (
      <AdminNavigation
        variant="desktop"
        isActive={(href) => href === "/admin/authorization"}
      />
    ));

    expect(result.container.querySelector("a")?.getAttribute("aria-current"))
      .toBe("page");
  });
});
