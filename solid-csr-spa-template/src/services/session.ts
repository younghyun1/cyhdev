import {
  currentSession,
  hasAccount,
  sessionAnonymous,
  sessionResolved,
  sessionRevision,
  sessionRoleResolved,
} from "../state/auth";
import { updateServerBuildInfo } from "../state/server_info";
import { authApi } from "./contracts/account";

// The number of the newest question asked, so an older one can tell it was overtaken.
let newestHydration = 0;

/**
 * Asks the server who is signed in and records the answer, then asks for the
 * account's role. Resolves to whether an account is signed in.
 *
 * An answer is late when a newer question was asked while it was out, as when
 * the login page asks again before the application's first question returns,
 * or when the session changed meanwhile, as on a refused request. A late
 * answer, or a late failure, changes nothing and resolves to whether an
 * account is signed in now.
 *
 * Otherwise this rejects only when the first question fails; the session is
 * then left as it was and the caller decides what that means. A failed role
 * question reads as an ordinary member, since the server checks every
 * privileged request anyway.
 */
export async function hydrateSession(): Promise<boolean> {
  newestHydration += 1;
  const hydration = newestHydration;
  const revision = sessionRevision();
  const late = (): boolean =>
    hydration !== newestHydration || sessionRevision() !== revision;
  const signedInNow = (): boolean => currentSession().kind === "signed-in";

  let response: Awaited<ReturnType<typeof authApi.me>>;
  try {
    response = await authApi.me();
  } catch (error) {
    if (late()) return signedInNow();
    throw error;
  }
  const me = response.success ? response.data : null;
  if (me) {
    // The same build values every response carries in its headers; taking
    // them from this body fills the footer on the first response.
    updateServerBuildInfo({
      built_time: me.build_time,
      name: me.axum_version,
      rust_version: me.rust_version,
    });
  }
  if (late()) return signedInNow();
  if (!me || !hasAccount(me)) {
    sessionAnonymous();
    return false;
  }
  sessionResolved(me, null);
  let superuser = false;
  try {
    superuser = (await authApi.isSuperuser()).data?.is_superuser === true;
  } catch {
    // Left as a member.
  }
  // Dropped unless this account is still the one signed in.
  sessionRoleResolved(me.user_info.user_id, superuser);
  return true;
}
