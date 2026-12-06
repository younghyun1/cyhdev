/**
 * What one comment row is doing besides being read. A row has at most one
 * form open, and a request in flight belongs to exactly one of them.
 *
 * - `idle`: only the comment and its actions.
 * - `replying`: the reply form is open with `draft`; `busy` while it is being posted.
 * - `editing`: the edit form is open with `draft`; `busy` while it is being saved.
 * - `deleting`: the delete request is in flight.
 */
export type RowMode =
  | { readonly kind: "idle" }
  | { readonly kind: "replying"; readonly draft: string; readonly busy: boolean }
  | { readonly kind: "editing"; readonly draft: string; readonly busy: boolean }
  | { readonly kind: "deleting" };

export const IDLE_ROW: RowMode = { kind: "idle" };

/** True while the row has a request in flight. */
export function rowBusy(mode: RowMode): boolean {
  return mode.kind === "deleting" ||
    ((mode.kind === "replying" || mode.kind === "editing") && mode.busy);
}

/** The Reply action: opens an empty reply form, or closes one that is not being posted. */
export function replyToggled(mode: RowMode): RowMode {
  if (mode.kind === "idle") return { kind: "replying", draft: "", busy: false };
  if (mode.kind === "replying" && !mode.busy) return IDLE_ROW;
  return mode;
}

/** The Edit action: opens the edit form on the comment's current text. */
export function editStarted(mode: RowMode, content: string): RowMode {
  return mode.kind === "idle"
    ? { kind: "editing", draft: content, busy: false }
    : mode;
}

/** Typing in the open form. Ignored while its request is in flight. */
export function draftChanged(mode: RowMode, draft: string): RowMode {
  if ((mode.kind !== "replying" && mode.kind !== "editing") || mode.busy) {
    return mode;
  }
  return { ...mode, draft };
}

/** Submits the open form, only when it has text and nothing is in flight. */
export function rowSubmitted(mode: RowMode): RowMode {
  if ((mode.kind !== "replying" && mode.kind !== "editing") || mode.busy) {
    return mode;
  }
  return mode.draft.trim().length === 0 ? mode : { ...mode, busy: true };
}

/** Cancel: closes a form that is not being submitted. */
export function rowCancelled(mode: RowMode): RowMode {
  if ((mode.kind !== "replying" && mode.kind !== "editing") || mode.busy) {
    return mode;
  }
  return IDLE_ROW;
}

/** The Delete action, after the visitor confirmed it. */
export function deleteStarted(mode: RowMode): RowMode {
  return mode.kind === "idle" ? { kind: "deleting" } : mode;
}

/** The request in flight succeeded: the form closes. */
export function rowSucceeded(mode: RowMode): RowMode {
  return rowBusy(mode) ? IDLE_ROW : mode;
}

/** The request in flight failed: a form stays open with its draft; a delete returns to idle. */
export function rowFailed(mode: RowMode): RowMode {
  if (mode.kind === "deleting") return IDLE_ROW;
  if ((mode.kind === "replying" || mode.kind === "editing") && mode.busy) {
    return { ...mode, busy: false };
  }
  return mode;
}
