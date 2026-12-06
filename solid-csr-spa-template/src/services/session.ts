import {
  hasAccount,
  sessionAnonymous,
  sessionResolved,
  sessionRoleResolved,
} from "../state/auth";
import { updateServerBuildInfo } from "../state/server_info";
import { authApi } from "./contracts/account";

/**
 * Asks the server who is signed in and records the answer, then asks for the
 * account's role. Resolves to whether an account is signed in.
 *
 * Rejects only when the first question fails; the session is then left as it
 * was and the caller decides what that means. A failed role question reads as
 * an ordinary member, since the server checks every privileged request anyway.
 */
export async function hydrateSession(): Promise<boolean> {
  const response = await authApi.me();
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
  sessionRoleResolved(me.user_info.user_id, superuser);
  return true;
}
