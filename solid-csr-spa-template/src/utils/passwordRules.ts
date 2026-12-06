/** Why a new password would be refused, in the order the form reports it. */
export type PasswordProblem = "too_short" | "too_long" | "missing_classes";

const MIN_PASSWORD_BYTES = 8;
const MAX_PASSWORD_BYTES = 128;
const encoder = new TextEncoder();

/**
 * The server's password rule, so a form can refuse what the server would.
 *
 * Both bounds count UTF-8 bytes, as the server does: a password of non-Latin
 * letters reaches 128 bytes well before 128 characters. Letter case is the
 * Unicode property, so "Пароль12" passes; the digit must be an ASCII digit.
 * The server stays authoritative.
 */
export function passwordProblem(password: string): PasswordProblem | null {
  const bytes = encoder.encode(password).byteLength;
  if (bytes < MIN_PASSWORD_BYTES) return "too_short";
  if (bytes > MAX_PASSWORD_BYTES) return "too_long";
  if (
    !/\p{Lowercase}/u.test(password) ||
    !/\p{Uppercase}/u.test(password) ||
    !/[0-9]/.test(password)
  ) {
    return "missing_classes";
  }
  return null;
}
