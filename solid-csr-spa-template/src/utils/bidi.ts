/**
 * Wraps a value in a left-to-right isolate (LRI ... PDI) before it is
 * interpolated into a translated sentence. Inside a right-to-left sentence the
 * bidi algorithm treats hyphens, signs, and digits as neutral and would reorder
 * an identifier, an address, or a number segment by segment.
 *
 * The control characters are written as escapes. As literal characters they
 * are invisible, so a tool that strips format characters would turn the helper
 * into an identity function without any visible change to the source.
 */
export function isolateLtr(value: string | number): string {
  return `\u2066${value}\u2069`;
}

/**
 * Wraps text whose direction is not known in advance in a first-strong isolate
 * (FSI ... PDI): user-authored names and titles, and dates formatted for the
 * selected language. The text takes its own direction and cannot reorder the
 * words or punctuation of the sentence around it.
 */
export function isolateAuto(value: string): string {
  return `\u2068${value}\u2069`;
}
