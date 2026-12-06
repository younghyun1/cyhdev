import { describe, expect, it } from "vitest";

import {
  IDLE_ROW,
  type RowMode,
  deleteStarted,
  draftChanged,
  editStarted,
  replyToggled,
  rowBusy,
  rowCancelled,
  rowFailed,
  rowSubmitted,
  rowSucceeded,
} from "./commentRowMode";

const replying: RowMode = draftChanged(replyToggled(IDLE_ROW), "A reply");
const postingReply: RowMode = rowSubmitted(replying);
const editing: RowMode = editStarted(IDLE_ROW, "Original text");
const savingEdit: RowMode = rowSubmitted(editing);
const deleting: RowMode = deleteStarted(IDLE_ROW);

describe("comment row mode", () => {
  it("opens one form at a time", () => {
    expect(replyToggled(IDLE_ROW)).toEqual({ kind: "replying", draft: "", busy: false });
    expect(editing).toEqual({ kind: "editing", draft: "Original text", busy: false });
    // A second form cannot open over the first; the draft in progress is kept.
    expect(editStarted(replying, "Original text")).toBe(replying);
    expect(replyToggled(editing)).toBe(editing);
    expect(deleteStarted(replying)).toBe(replying);
    expect(deleteStarted(editing)).toBe(editing);
  });

  it("the Reply action closes its own form unless it is being posted", () => {
    expect(replyToggled(replying)).toBe(IDLE_ROW);
    expect(replyToggled(postingReply)).toBe(postingReply);
    expect(replyToggled(deleting)).toBe(deleting);
  });

  it("updates the draft only in an open form that is not in flight", () => {
    expect(draftChanged(editing, "Changed")).toEqual({ kind: "editing", draft: "Changed", busy: false });
    expect(draftChanged(IDLE_ROW, "Changed")).toBe(IDLE_ROW);
    expect(draftChanged(postingReply, "Changed")).toBe(postingReply);
    expect(draftChanged(deleting, "Changed")).toBe(deleting);
  });

  it("submits only a form with text, and only once", () => {
    expect(postingReply).toEqual({ kind: "replying", draft: "A reply", busy: true });
    expect(savingEdit).toEqual({ kind: "editing", draft: "Original text", busy: true });
    const blank = draftChanged(replyToggled(IDLE_ROW), "  \n ");
    expect(rowSubmitted(blank)).toBe(blank);
    expect(rowSubmitted(postingReply)).toBe(postingReply);
    expect(rowSubmitted(IDLE_ROW)).toBe(IDLE_ROW);
    expect(rowSubmitted(deleting)).toBe(deleting);
  });

  it("cancels only what is not in flight", () => {
    expect(rowCancelled(replying)).toBe(IDLE_ROW);
    expect(rowCancelled(editing)).toBe(IDLE_ROW);
    expect(rowCancelled(postingReply)).toBe(postingReply);
    expect(rowCancelled(savingEdit)).toBe(savingEdit);
    expect(rowCancelled(deleting)).toBe(deleting);
  });

  it("a delete starts only from an idle row, so it cannot be issued twice", () => {
    expect(deleting).toEqual({ kind: "deleting" });
    expect(deleteStarted(deleting)).toBe(deleting);
    expect(deleteStarted(savingEdit)).toBe(savingEdit);
  });

  it("a success closes the form; a failure keeps the draft", () => {
    expect(rowSucceeded(postingReply)).toBe(IDLE_ROW);
    expect(rowSucceeded(savingEdit)).toBe(IDLE_ROW);
    expect(rowSucceeded(deleting)).toBe(IDLE_ROW);
    expect(rowSucceeded(replying)).toBe(replying);

    expect(rowFailed(postingReply)).toEqual({ kind: "replying", draft: "A reply", busy: false });
    expect(rowFailed(savingEdit)).toEqual({ kind: "editing", draft: "Original text", busy: false });
    expect(rowFailed(deleting)).toBe(IDLE_ROW);
    expect(rowFailed(replying)).toBe(replying);
    expect(rowFailed(IDLE_ROW)).toBe(IDLE_ROW);
  });

  it("reports a request in flight", () => {
    expect([IDLE_ROW, replying, editing].map(rowBusy)).toEqual([false, false, false]);
    expect([postingReply, savingEdit, deleting].map(rowBusy)).toEqual([true, true, true]);
  });
});
