/**
 * Whether a key press belongs to an input method rather than to the page.
 * While a composition is open, Escape cancels the conversion, Enter confirms a
 * candidate, and Tab or the arrows move among candidates. Safari clears
 * `isComposing` on the keydown that commits a composition and reports key code
 * 229 for it instead, so both signs are checked.
 */
export const isCompositionKey = (event: KeyboardEvent): boolean =>
  event.isComposing || event.keyCode === 229;
