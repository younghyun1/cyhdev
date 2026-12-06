import { createMemo, createSignal, latest } from "solid-js";
import type { MeResponse, UserInfo } from "../generated";

/** The current-account response of an account that is signed in. */
export type SessionUser = MeResponse & { readonly user_info: UserInfo };

/** A signed-in account's role; `resolving` until the server has answered. */
export type SessionRole = "resolving" | "member" | "superuser";

/**
 * What the browser knows about its session. It is one value so that
 * combinations such as a signed-out superuser cannot be written.
 *
 * - `resolving`: the server has not said yet who is signed in.
 * - `anonymous`: nobody is signed in.
 * - `signed-in`: the server confirmed this account.
 * - `leaving`: the account was just deleted and its cookie removed. Guarded
 *   pages stay mounted so the deletion receipt can be read, but there is no
 *   account to act as and the server refuses further requests.
 */
export type Session =
  | { readonly kind: "resolving" }
  | { readonly kind: "anonymous" }
  | {
      readonly kind: "signed-in";
      readonly user: SessionUser;
      readonly role: SessionRole;
    }
  | { readonly kind: "leaving" };

const RESOLVING: Session = { kind: "resolving" };
const ANONYMOUS: Session = { kind: "anonymous" };
const LEAVING: Session = { kind: "leaving" };

// The authoritative value. Transitions read and write this plain variable, so
// each one starts from the latest state, and code outside the reactive graph,
// such as the HTTP layer, can ask for it at once. The signal carries every
// change to the interface, where a write becomes visible on the next flush.
let current: Session = RESOLVING;
// Counts transitions. Two equal readings mean the session did not change in
// between, which is how an answer to an older question tells that it is late.
let revision = 0;
const [session, setSession] = createSignal<Session>(current);

export { session };

/** The session as of the last transition, for code outside the reactive graph. */
export const currentSession = (): Session => current;

/** A number that changes with every transition. */
export const sessionRevision = (): number => revision;

const transition = (next: Session): void => {
  if (next === current) return;
  current = next;
  revision += 1;
  setSession(next);
};

/** Narrows a current-account response to one that names an account. */
export function hasAccount(me: MeResponse): me is SessionUser {
  return !!me.user_info?.user_id;
}

// The readers below are memos so that each notifies its readers only when its
// own answer changes: a profile edit does not look like a sign-in, and a role
// answer does not look like a new account.

/** Null until the session is known; true while signed in and while leaving. */
export const isAuthenticated = createMemo((): boolean | null => {
  const shown = session();
  if (shown.kind === "resolving") return null;
  return shown.kind !== "anonymous";
});

/** The signed-in account, or null in every other state. */
export const user = createMemo((): SessionUser | null => {
  const shown = session();
  return shown.kind === "signed-in" ? shown.user : null;
});

/** Null while the session or the role is unknown; otherwise whether the account is a superuser. */
export const isSuperuser = createMemo((): boolean | null => {
  const shown = session();
  if (shown.kind === "resolving") return null;
  if (shown.kind !== "signed-in") return false;
  return shown.role === "resolving" ? null : shown.role === "superuser";
});

/*
 * Readers for the account controls in the site's header and drawer. A session
 * write made while the page below is still loading its data is held until that
 * data lands, so the page never shows one account beside data read for
 * another; at start-up that wait covers the first page's requests. The header
 * has nothing to keep consistent with the page, so it shows the answer as soon
 * as it arrives: a returning member sees their avatar instead of a sign-in link
 * the server has already contradicted. Guards and pages keep the held readers.
 */

/** `isAuthenticated` including a write still held by a loading page. */
export const latestAuthenticated = (): boolean | null => latest(isAuthenticated);

/** `user` including a write still held by a loading page. */
export const latestUser = (): SessionUser | null => latest(user);

/** `isSuperuser` including a write still held by a loading page. */
export const latestSuperuser = (): boolean | null => latest(isSuperuser);

/**
 * The server confirmed who is signed in. Pass null for `superuser` while the
 * role question is still open; `sessionRoleResolved` records its answer.
 */
export function sessionResolved(
  account: SessionUser,
  superuser: boolean | null,
): void {
  const role: SessionRole =
    superuser === null ? "resolving" : superuser ? "superuser" : "member";
  transition({ kind: "signed-in", user: account, role });
}

/**
 * Records the role answer for `userId`. An answer that arrives after that
 * account signed out, or after another one signed in, is dropped.
 */
export function sessionRoleResolved(userId: string, superuser: boolean): void {
  if (current.kind !== "signed-in") return;
  if (current.user.user_info.user_id !== userId) return;
  transition({ ...current, role: superuser ? "superuser" : "member" });
}

/** Nobody is signed in: signed out, refused, or never signed in. */
export function sessionAnonymous(): void {
  transition(ANONYMOUS);
}

/** The server refused an administrative request: the account stays signed in as a member. */
export function sessionDemoted(): void {
  if (current.kind !== "signed-in" || current.role === "member") return;
  transition({ ...current, role: "member" });
}

/**
 * Replaces the signed-in account's profile and keeps its role. A response for
 * nobody, or for another account, is not a profile update and is ignored.
 */
export function sessionUserUpdated(account: MeResponse): void {
  if (!hasAccount(account) || current.kind !== "signed-in") return;
  if (current.user.user_info.user_id !== account.user_info.user_id) return;
  transition({ ...current, user: account });
}

/** The signed-in account was deleted; see the `leaving` state. */
export function sessionLeaving(): void {
  if (current.kind === "signed-in") transition(LEAVING);
}

/** Forgets the session, as before the server's first answer. The application never goes back; tests start here. */
export function sessionReset(): void {
  transition(RESOLVING);
}
