import { beforeEach, describe, expect, it, vi } from "vitest";

const { me, isSuperuserRequest } = vi.hoisted(() => ({
  me: vi.fn(),
  isSuperuserRequest: vi.fn(),
}));

vi.mock("../services/contracts/account", () => ({
  authApi: { me, isSuperuser: isSuperuserRequest },
}));

import { hydrateSession } from "../services/session";
import { isSuperuser, session, sessionAnonymous, sessionReset, user } from "../state/auth";
import { serverBuildInfo } from "../state/server_info";
import { TEST_ACCOUNT_ID, testAccount } from "./session_fixture";

const answer = <T,>(data: T) => ({ success: true, data, meta: {} });

beforeEach(() => {
  me.mockReset();
  isSuperuserRequest.mockReset();
  sessionReset();
});

describe("session hydration", () => {
  it("signs in with the role pending, then records the role", async () => {
    me.mockResolvedValue(answer(testAccount()));
    let release: (value: unknown) => void = () => {};
    isSuperuserRequest.mockReturnValue(new Promise((resolve) => (release = resolve)));

    const hydrated = hydrateSession();
    await vi.waitFor(() => expect(isSuperuserRequest).toHaveBeenCalledTimes(1));
    expect(user()?.user_info.user_id).toBe(TEST_ACCOUNT_ID);
    expect(isSuperuser()).toBeNull();

    release(answer({ is_superuser: true }));
    await expect(hydrated).resolves.toBe(true);
    expect(isSuperuser()).toBe(true);
  });

  it("reads a failed role question as a member", async () => {
    me.mockResolvedValue(answer(testAccount()));
    isSuperuserRequest.mockRejectedValue(new Error("offline"));
    await expect(hydrateSession()).resolves.toBe(true);
    expect(isSuperuser()).toBe(false);
  });

  it("does not sign back in when the session ended during the role question", async () => {
    me.mockResolvedValue(answer(testAccount()));
    isSuperuserRequest.mockImplementation(async () => {
      sessionAnonymous();
      throw new Error("Unauthorized; redirected to login");
    });
    await expect(hydrateSession()).resolves.toBe(true);
    expect(session().kind).toBe("anonymous");
  });

  it("reads an answer without an account as anonymous and asks nothing more", async () => {
    me.mockResolvedValue(answer({ ...testAccount(), user_info: null }));
    await expect(hydrateSession()).resolves.toBe(false);
    expect(session().kind).toBe("anonymous");
    expect(isSuperuserRequest).not.toHaveBeenCalled();
  });

  it("takes the backend build from the same answer", async () => {
    me.mockResolvedValue(
      answer({ ...testAccount(), build_time: "2026-11-30T10:00:00Z", axum_version: "axum 9.9", rust_version: "rustc 9.9" }),
    );
    isSuperuserRequest.mockResolvedValue(answer({ is_superuser: false }));
    await hydrateSession();
    expect(serverBuildInfo()).toEqual({
      built_time: "2026-11-30T10:00:00Z",
      name: "axum 9.9",
      rust_version: "rustc 9.9",
    });
  });

  it("lets a newer question's answer stand against a late answer to an older one", async () => {
    // The application asks first; the login page asks again after a password
    // login, and its answer arrives before the application's.
    let answerFirst: (value: unknown) => void = () => {};
    let answerSecond: (value: unknown) => void = () => {};
    me.mockReturnValueOnce(new Promise((resolve) => (answerFirst = resolve)));
    me.mockReturnValueOnce(new Promise((resolve) => (answerSecond = resolve)));
    isSuperuserRequest.mockResolvedValue(answer({ is_superuser: false }));

    const first = hydrateSession();
    const second = hydrateSession();
    answerSecond(answer(testAccount()));
    await expect(second).resolves.toBe(true);
    answerFirst(answer({ ...testAccount(), user_info: null }));
    await expect(first).resolves.toBe(true);
    expect(session().kind).toBe("signed-in");
    expect(user()?.user_info.user_id).toBe(TEST_ACCOUNT_ID);
  });

  it("ignores a late failure of an older question", async () => {
    let failFirst: (reason: unknown) => void = () => {};
    me.mockReturnValueOnce(new Promise((_resolve, reject) => (failFirst = reject)));
    me.mockResolvedValueOnce(answer(testAccount()));
    isSuperuserRequest.mockResolvedValue(answer({ is_superuser: false }));

    const first = hydrateSession();
    await expect(hydrateSession()).resolves.toBe(true);
    failFirst(new Error("offline"));
    await expect(first).resolves.toBe(true);
    expect(session().kind).toBe("signed-in");
  });

  it("does not undo a session change made while its question was out", async () => {
    let answerMe: (value: unknown) => void = () => {};
    me.mockReturnValueOnce(new Promise((resolve) => (answerMe = resolve)));
    const hydrated = hydrateSession();
    // A request refused meanwhile has already ended the session.
    sessionAnonymous();
    answerMe(answer(testAccount()));
    await expect(hydrated).resolves.toBe(false);
    expect(session().kind).toBe("anonymous");
    expect(isSuperuserRequest).not.toHaveBeenCalled();
  });

  it("rejects and leaves the session alone when the first question fails", async () => {
    me.mockRejectedValue(new Error("offline"));
    await expect(hydrateSession()).rejects.toThrow("offline");
    expect(session().kind).toBe("resolving");
  });
});
