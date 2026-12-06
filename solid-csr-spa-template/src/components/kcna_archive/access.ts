import { createEffect, createMemo } from "solid-js";

import { kcnaArchiveApi } from "../../services/contracts/kcna_archive";
import { isAuthenticated, isSuperuser, user } from "../../state/auth";
import { archiveAccess, NO_ARCHIVE_ACCESS, setArchiveAccess } from "../../state/kcna_archive_access";

/**
 * Whether the archive may be shown to this visitor. Entry points (the Projects
 * menu and card, the command palette) and the route guard use this; the server
 * remains authoritative.
 */
export const canViewArchive = (): boolean =>
  isAuthenticated() === true && archiveAccess()?.canRead === true;

/** Whether this visitor manages the archive: its status, reload, and reader list. */
export const canManageArchive = (): boolean => isAuthenticated() === true && isSuperuser() === true;

/** True while nobody but superusers may read the archive. */
export const archiveIsRestricted = (): boolean => archiveAccess()?.adminOnly === true;

/**
 * Keeps the archive access in step with the session: asks the server once per
 * signed-in account and answers "no" without asking for a signed-out visitor.
 * Called once, from the application root.
 */
export function useArchiveAccess(): void {
  let latest = 0;
  // Whose access to ask for: null while the session is unknown, "" when there
  // is no account to ask for, otherwise the account id. It is a memo because
  // an effect runs every time its inputs change, even to an equal value. A
  // profile edit replaces the user object but keeps its id, and a session
  // without an account (signed out, or just deleted) would only be refused,
  // so neither asks the server.
  const accountKey = createMemo(() => {
    const authenticated = isAuthenticated();
    if (authenticated === null) return null;
    return authenticated ? (user()?.user_info?.user_id ?? "") : "";
  });
  createEffect(
    () => accountKey(),
    (account) => {
      latest += 1;
      const ticket = latest;
      if (account === null) {
        setArchiveAccess(null);
        return;
      }
      if (account === "") {
        setArchiveAccess(NO_ARCHIVE_ACCESS);
        return;
      }
      setArchiveAccess(null);
      // A failure, including an unverified address, reads as no access.
      kcnaArchiveApi.access().then(
        (access) => {
          if (ticket === latest) setArchiveAccess(access);
        },
        () => {
          if (ticket === latest) setArchiveAccess(NO_ARCHIVE_ACCESS);
        },
      );
    },
  );
}
