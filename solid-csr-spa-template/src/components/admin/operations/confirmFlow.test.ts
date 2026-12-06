import { createRoot, flush } from "solid-js";
import { describe, expect, it } from "vitest";

import {
  acknowledgeConfirm,
  closedConfirm,
  type ConfirmFlow,
  createConfirmFlow,
  dismissConfirm,
  editConfirmDraft,
  failConfirm,
  openConfirm,
  submitConfirm,
  succeedConfirm,
} from "./confirmFlow";

type Flow = ConfirmFlow<string, string>;

const nonEmpty = (draft: string) => draft.length > 0;
const closed: Flow = closedConfirm();
const opened: Flow = openConfirm(closed, "record-1", "");
const ready: Flow = acknowledgeConfirm(editConfirmDraft(opened, "folder/key"), true);
const submitting: Flow = submitConfirm(ready, nonEmpty);

describe("confirmation flow transitions", () => {
  it("opens with a fresh draft, no acknowledgement, and no error", () => {
    expect(opened).toEqual({
      kind: "confirming",
      target: "record-1",
      draft: "",
      confirmed: false,
      error: null,
    });
  });

  it("opening for another record discards the previous attempt", () => {
    const failed = failConfirm(submitting, "Conflict");
    expect(openConfirm(failed, "record-2", "")).toEqual({
      kind: "confirming",
      target: "record-2",
      draft: "",
      confirmed: false,
      error: null,
    });
  });

  it("edits and acknowledges only while confirming", () => {
    expect(editConfirmDraft(closed, "x")).toBe(closed);
    expect(acknowledgeConfirm(closed, true)).toBe(closed);
    expect(editConfirmDraft(submitting, "x")).toBe(submitting);
    expect(acknowledgeConfirm(submitting, false)).toBe(submitting);
  });

  it("submits only an acknowledged dialog with a valid draft", () => {
    expect(submitConfirm(closed, nonEmpty)).toBe(closed);
    expect(submitConfirm(opened, nonEmpty)).toBe(opened);
    const unacknowledged = editConfirmDraft(opened, "folder/key");
    expect(submitConfirm(unacknowledged, nonEmpty)).toBe(unacknowledged);
    const emptyDraft = acknowledgeConfirm(opened, true);
    expect(submitConfirm(emptyDraft, nonEmpty)).toBe(emptyDraft);
    expect(submitting).toEqual({ kind: "submitting", target: "record-1", draft: "folder/key" });
    expect(submitConfirm(submitting, nonEmpty)).toBe(submitting);
  });

  it("cannot be dismissed or reopened while the request is in flight", () => {
    expect(dismissConfirm(submitting)).toBe(submitting);
    expect(openConfirm(submitting, "record-2", "")).toBe(submitting);
    expect(dismissConfirm(ready)).toEqual({ kind: "closed" });
    expect(dismissConfirm(closed)).toBe(closed);
  });

  it("a failure returns to the dialog with the error and everything typed", () => {
    expect(failConfirm(submitting, "Conflict")).toEqual({
      kind: "confirming",
      target: "record-1",
      draft: "folder/key",
      confirmed: true,
      error: "Conflict",
    });
    expect(failConfirm(ready, "Conflict")).toBe(ready);
    expect(failConfirm(closed, "Conflict")).toBe(closed);
  });

  it("a success closes the dialog, and only from a request in flight", () => {
    expect(succeedConfirm(submitting)).toEqual({ kind: "closed" });
    expect(succeedConfirm(ready)).toBe(ready);
  });
});

describe("confirmation flow controller", () => {
  it("starts each transition from the latest state within one turn", () => {
    let dispose = () => {};
    const confirm = createRoot((disposeRoot) => {
      dispose = disposeRoot;
      return createConfirmFlow<string, string>(nonEmpty);
    });
    // Transitions happen in handlers, outside the owner that created the flow.
    confirm.open("record-1", "");
    confirm.edit("folder/key");
    confirm.acknowledge(true);
    // No flush yet: the signal still shows the closed dialog.
    expect(confirm.flow()).toEqual({ kind: "closed" });
    expect(confirm.submit()).toEqual({ target: "record-1", draft: "folder/key" });
    expect(confirm.submit()).toBeNull();
    confirm.dismiss();
    flush();
    expect(confirm.submitting()).toBe(true);
    expect(confirm.target()).toBe("record-1");
    expect(confirm.confirmed()).toBe(true);
    expect(confirm.canSubmit()).toBe(false);

    confirm.fail("Conflict");
    flush();
    expect(confirm.submitting()).toBe(false);
    expect(confirm.error()).toBe("Conflict");
    expect(confirm.canSubmit()).toBe(true);
    expect(confirm.target()).toBe("record-1");

    expect(confirm.submit()).not.toBeNull();
    confirm.succeed();
    flush();
    expect(confirm.flow()).toEqual({ kind: "closed" });
    expect(confirm.target()).toBeNull();
    dispose();
  });
});
