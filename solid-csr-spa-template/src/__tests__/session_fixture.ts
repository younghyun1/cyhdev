import { sessionResolved, type SessionUser } from "../state/auth";

export const TEST_ACCOUNT_ID = "11111111-1111-4111-8111-111111111111";

/** A current-account response for a signed-in account; `profile` replaces profile fields. */
export function testAccount(
  profile: Partial<SessionUser["user_info"]> = {},
): SessionUser {
  return {
    axum_version: "test",
    build_time: "2026-09-03T08:00:00.000Z",
    rust_version: "1.test",
    user_info: {
      user_country: 840,
      user_email: "member@example.test",
      user_id: TEST_ACCOUNT_ID,
      user_is_email_verified: true,
      user_language: 1,
      user_name: "member",
      user_subdivision: null,
      ...profile,
    },
    user_profile_picture: null,
  };
}

/** Signs the test session in. `pending` leaves the role question unanswered. */
export function signIn(
  role: "member" | "superuser" | "pending" = "member",
  account: SessionUser = testAccount(),
): SessionUser {
  sessionResolved(account, role === "pending" ? null : role === "superuser");
  return account;
}
