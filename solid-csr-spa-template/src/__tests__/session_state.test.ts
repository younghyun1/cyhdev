import { flush } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import {
  handleAdminForbiddenResponse,
  handleUnauthorizedResponse,
} from "../services/api";
import {
  currentSession,
  isAuthenticated,
  isSuperuser,
  session,
  sessionAnonymous,
  sessionDemoted,
  sessionLeaving,
  sessionReset,
  sessionResolved,
  sessionRoleResolved,
  sessionUserUpdated,
  user,
} from "../state/auth";
import { TEST_ACCOUNT_ID, signIn, testAccount } from "./session_fixture";

const OTHER_ACCOUNT_ID = "22222222-2222-4222-8222-222222222222";

// Writes are visible to plain reads after the next flush.
const kind = () => {
  flush();
  return session().kind;
};

const readers = () => {
  flush();
  return {
    authenticated: isAuthenticated(),
    userId: user()?.user_info.user_id ?? null,
    superuser: isSuperuser(),
  };
};

const account = () => {
  flush();
  return user();
};

beforeEach(() => sessionReset());

describe("session readers", () => {
  it("know nothing before the server answers", () => {
    expect(kind()).toBe("resolving");
    expect(readers()).toEqual({ authenticated: null, userId: null, superuser: null });
  });

  it("read an anonymous session as signed out", () => {
    sessionAnonymous();
    expect(readers()).toEqual({ authenticated: false, userId: null, superuser: false });
  });

  it("keep the role unknown until it is answered", () => {
    sessionResolved(testAccount(), null);
    expect(readers()).toEqual({ authenticated: true, userId: TEST_ACCOUNT_ID, superuser: null });
    sessionRoleResolved(TEST_ACCOUNT_ID, true);
    expect(readers().superuser).toBe(true);
  });

  it("are visible outside the reactive graph at once, and to readers after a flush", () => {
    signIn("superuser");
    expect(currentSession().kind).toBe("signed-in");
    expect(session().kind).toBe("resolving");
    expect(kind()).toBe("signed-in");
  });

  it("apply transitions made in one tick in order", () => {
    sessionResolved(testAccount(), null);
    sessionRoleResolved(TEST_ACCOUNT_ID, true);
    sessionUserUpdated(testAccount({ user_name: "renamed" }));
    expect(readers()).toEqual({ authenticated: true, userId: TEST_ACCOUNT_ID, superuser: true });
    expect(account()?.user_info.user_name).toBe("renamed");

    sessionLeaving();
    sessionAnonymous();
    expect(kind()).toBe("anonymous");
  });

  it.each([
    ["member", false],
    ["superuser", true],
  ] as const)("read a %s", (role, superuser) => {
    signIn(role);
    expect(readers()).toEqual({ authenticated: true, userId: TEST_ACCOUNT_ID, superuser });
  });

  it("stay authenticated, with no account or role, while leaving", () => {
    signIn("superuser");
    sessionLeaving();
    expect(kind()).toBe("leaving");
    expect(readers()).toEqual({ authenticated: true, userId: null, superuser: false });
  });
});

describe("session transitions", () => {
  it("drop a role answer for an account that is no longer signed in", () => {
    sessionResolved(testAccount(), null);
    sessionAnonymous();
    sessionRoleResolved(TEST_ACCOUNT_ID, true);
    expect(kind()).toBe("anonymous");

    sessionResolved(testAccount({ user_id: OTHER_ACCOUNT_ID }), null);
    sessionRoleResolved(TEST_ACCOUNT_ID, true);
    expect(readers().superuser).toBeNull();
  });

  it("demote a superuser, and a pending role, to a member", () => {
    signIn("superuser");
    sessionDemoted();
    expect(readers()).toEqual({ authenticated: true, userId: TEST_ACCOUNT_ID, superuser: false });

    signIn("pending");
    sessionDemoted();
    expect(readers().superuser).toBe(false);
  });

  it("leave a signed-out session alone when demoted", () => {
    sessionAnonymous();
    sessionDemoted();
    expect(kind()).toBe("anonymous");
    sessionReset();
    sessionDemoted();
    expect(kind()).toBe("resolving");
  });

  it("replace the profile and keep the role", () => {
    signIn("superuser");
    sessionUserUpdated(testAccount({ user_name: "renamed" }));
    expect(account()?.user_info.user_name).toBe("renamed");
    expect(readers().superuser).toBe(true);
  });

  it("ignore a profile for nobody, for another account, or without a session", () => {
    const signedIn = signIn();
    sessionUserUpdated({ ...signedIn, user_info: null });
    expect(account()).toBe(signedIn);
    sessionUserUpdated(testAccount({ user_id: OTHER_ACCOUNT_ID }));
    expect(account()).toBe(signedIn);

    sessionAnonymous();
    sessionUserUpdated(signedIn);
    expect(kind()).toBe("anonymous");
  });

  it("only leave from a signed-in session", () => {
    sessionAnonymous();
    sessionLeaving();
    expect(kind()).toBe("anonymous");
  });
});

describe("responses that change the session", () => {
  const assign = vi.fn();

  beforeEach(() => {
    assign.mockReset();
    sessionStorage.clear();
    // jsdom does not navigate; the redirect is observed through the setter.
    vi.stubGlobal("location", {
      pathname: "/edit-profile",
      search: "",
      hash: "",
      origin: "https://cyhdev.example",
      set href(value: string) {
        assign(value);
      },
    });
  });

  afterEach(() => vi.unstubAllGlobals());

  it("signs out and sends the visitor to the login form on a refused session", () => {
    signIn("superuser");
    handleUnauthorizedResponse();
    expect(kind()).toBe("anonymous");
    expect(assign).toHaveBeenCalledWith("/login?next=%2Fedit-profile");
  });

  it("keeps the deletion receipt when a deleted account's request is refused", () => {
    signIn();
    sessionLeaving();
    // No flush: the HTTP layer sees the transition before the interface does.
    handleUnauthorizedResponse();
    expect(kind()).toBe("leaving");
    expect(assign).not.toHaveBeenCalled();
    expect(sessionStorage.getItem("post_login_redirect")).toBeNull();
  });

  it("demotes only on a refused administrative request", () => {
    signIn("superuser");
    handleAdminForbiddenResponse("/api/photographs/upload");
    expect(readers().superuser).toBe(true);
    handleAdminForbiddenResponse("/api/admin/authorization/users");
    expect(readers()).toEqual({ authenticated: true, userId: TEST_ACCOUNT_ID, superuser: false });
  });
});
