import { cleanup, render } from "@solidjs/testing-library";
import { createMemo, flush, Loading } from "solid-js";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

import AdminNavigation from "../components/AdminNavigation";
import { ADMIN_DEFAULT_HREF } from "../components/admin/navigation";
import { EN_US_DEFAULT_TEXTS } from "../i18n/defaults/en-us";
import { sessionAnonymous, user } from "../state/auth";
import { setLocaleSignal, setTexts } from "../state/i18n";
import { signIn } from "./session_fixture";

const settle = async (): Promise<void> => {
  for (let turn = 0; turn < 5; turn += 1) await Promise.resolve();
  flush();
};

describe("header session controls", () => {
  beforeEach(() => {
    sessionAnonymous();
    flush();
    setLocaleSignal("en-US");
    setTexts(EN_US_DEFAULT_TEXTS);
  });

  afterEach(() => cleanup());

  it("show a new session while the page below is still loading data for it", async () => {
    let land: (value: string) => void = () => undefined;
    // A page whose data depends on who is signed in, as most pages' do.
    const Page = () => {
      const data = createMemo(async () =>
        user() === null ? "public data" : new Promise<string>((resolve) => { land = resolve; }),
      );
      return <p data-testid="page">{data()}</p>;
    };
    const result = render(() => (
      <>
        <ul data-testid="header">
          <AdminNavigation variant="desktop" isActive={() => false} />
        </ul>
        <Loading fallback={null}>
          <Page />
        </Loading>
      </>
    ));
    await settle();
    const adminLinks = () => Array.from(result.getByTestId("header").querySelectorAll("a"), (link) => link.getAttribute("href"));
    expect(result.getByTestId("page").textContent).toBe("public data");
    expect(adminLinks()).toEqual([]);

    signIn("superuser");
    flush();

    // The page keeps its old data until the new data lands; the header does not wait for it.
    expect(result.getByTestId("page").textContent).toBe("public data");
    expect(adminLinks()).toEqual([ADMIN_DEFAULT_HREF]);

    land("account data");
    await settle();
    expect(result.getByTestId("page").textContent).toBe("account data");
    expect(adminLinks()).toEqual([ADMIN_DEFAULT_HREF]);
  });
});
