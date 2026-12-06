import { type Accessor, createSignal } from "solid-js";

/**
 * The lifecycle of one confirmation dialog that ends in a request.
 *
 * - `closed`: no dialog.
 * - `confirming`: the dialog is open for `target`; the operator edits `draft`
 *   and acknowledges. `error` is what the last attempt reported.
 * - `submitting`: the request for `target` is in flight. The dialog stays
 *   open and cannot be dismissed, so its outcome always has a place to show.
 *
 * `T` is the record acted on; `D` is what the operator types (`null` when the
 * dialog only asks for an acknowledgement).
 */
export type ConfirmFlow<T, D> =
  | { readonly kind: "closed" }
  | {
      readonly kind: "confirming";
      readonly target: T;
      readonly draft: D;
      readonly confirmed: boolean;
      readonly error: string | null;
    }
  | { readonly kind: "submitting"; readonly target: T; readonly draft: D };

const CLOSED = { kind: "closed" } as const;

/** No dialog. */
export function closedConfirm<T, D>(): ConfirmFlow<T, D> {
  return CLOSED;
}

/** Opens the dialog for `target` with a fresh draft. Ignored while a request is in flight. */
export function openConfirm<T, D>(
  flow: ConfirmFlow<T, D>,
  target: T,
  draft: D,
): ConfirmFlow<T, D> {
  if (flow.kind === "submitting") return flow;
  return { kind: "confirming", target, draft, confirmed: false, error: null };
}

/** Replaces the draft while the operator is still confirming. */
export function editConfirmDraft<T, D>(
  flow: ConfirmFlow<T, D>,
  draft: D,
): ConfirmFlow<T, D> {
  return flow.kind === "confirming" ? { ...flow, draft } : flow;
}

/** Records the acknowledgement checkbox while the operator is still confirming. */
export function acknowledgeConfirm<T, D>(
  flow: ConfirmFlow<T, D>,
  confirmed: boolean,
): ConfirmFlow<T, D> {
  return flow.kind === "confirming" ? { ...flow, confirmed } : flow;
}

/** Starts the request, only from an acknowledged dialog whose draft is valid. */
export function submitConfirm<T, D>(
  flow: ConfirmFlow<T, D>,
  isValid: (draft: D) => boolean,
): ConfirmFlow<T, D> {
  if (flow.kind !== "confirming" || !flow.confirmed || !isValid(flow.draft)) {
    return flow;
  }
  return { kind: "submitting", target: flow.target, draft: flow.draft };
}

/** The request failed: back to the dialog with the error, the draft, and the acknowledgement kept. */
export function failConfirm<T, D>(
  flow: ConfirmFlow<T, D>,
  error: string,
): ConfirmFlow<T, D> {
  if (flow.kind !== "submitting") return flow;
  return {
    kind: "confirming",
    target: flow.target,
    draft: flow.draft,
    confirmed: true,
    error,
  };
}

/** The request succeeded: the dialog closes. */
export function succeedConfirm<T, D>(flow: ConfirmFlow<T, D>): ConfirmFlow<T, D> {
  return flow.kind === "submitting" ? CLOSED : flow;
}

/** Cancel, Escape, or a backdrop press. Ignored while a request is in flight. */
export function dismissConfirm<T, D>(flow: ConfirmFlow<T, D>): ConfirmFlow<T, D> {
  return flow.kind === "confirming" ? CLOSED : flow;
}

/** What `submit` hands to the caller: the record and the draft the request is for. */
export type ConfirmRequest<T, D> = { readonly target: T; readonly draft: D };

export type ConfirmFlowController<T, D> = {
  readonly flow: Accessor<ConfirmFlow<T, D>>;
  /** The record the open dialog is about, or null when closed. Stable across a submit. */
  readonly target: Accessor<T | null>;
  readonly submitting: Accessor<boolean>;
  readonly confirmed: Accessor<boolean>;
  readonly error: Accessor<string | null>;
  /** True when the dialog is acknowledged, its draft is valid, and no request is in flight. */
  readonly canSubmit: Accessor<boolean>;
  open(target: T, draft: D): void;
  edit(draft: D): void;
  acknowledge(confirmed: boolean): void;
  /** Starts the request and returns what to send, or null when the flow may not submit. */
  submit(): ConfirmRequest<T, D> | null;
  fail(error: string): void;
  succeed(): void;
  dismiss(): void;
};

/**
 * One confirmation flow for a panel. The current state is also kept in a plain
 * variable: a signal write becomes readable only after the next flush, and two
 * transitions in one turn must each start from the latest state.
 */
export function createConfirmFlow<T, D>(
  isValid: (draft: D) => boolean,
): ConfirmFlowController<T, D> {
  let current: ConfirmFlow<T, D> = closedConfirm();
  const [flow, setFlow] = createSignal<ConfirmFlow<T, D>>(current);
  const apply = (next: ConfirmFlow<T, D>): void => {
    if (next === current) return;
    current = next;
    setFlow(() => next);
  };
  return {
    flow,
    target: () => {
      const shown = flow();
      return shown.kind === "closed" ? null : shown.target;
    },
    submitting: () => flow().kind === "submitting",
    confirmed: () => {
      const shown = flow();
      return shown.kind === "submitting" ||
        (shown.kind === "confirming" && shown.confirmed);
    },
    error: () => {
      const shown = flow();
      return shown.kind === "confirming" ? shown.error : null;
    },
    canSubmit: () => {
      const shown = flow();
      return shown.kind === "confirming" && shown.confirmed &&
        isValid(shown.draft);
    },
    open: (target, draft) => apply(openConfirm(current, target, draft)),
    edit: (draft) => apply(editConfirmDraft(current, draft)),
    acknowledge: (confirmed) => apply(acknowledgeConfirm(current, confirmed)),
    submit: () => {
      const next = submitConfirm(current, isValid);
      if (next === current || next.kind !== "submitting") return null;
      apply(next);
      return { target: next.target, draft: next.draft };
    },
    fail: (error) => apply(failConfirm(current, error)),
    succeed: () => apply(succeedConfirm(current)),
    dismiss: () => apply(dismissConfirm(current)),
  };
}
