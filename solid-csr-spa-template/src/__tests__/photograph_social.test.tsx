import { cleanup, fireEvent, render, screen, waitFor, within } from "@solidjs/testing-library";
import { flush } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { api, navigate } = vi.hoisted(() => ({
  api: {
    getPhotographDetail: vi.fn(),
    listPhotographComments: vi.fn(),
    votePhotograph: vi.fn(),
    rescindPhotographVote: vi.fn(),
    votePhotographComment: vi.fn(),
    rescindPhotographCommentVote: vi.fn(),
    submitPhotographComment: vi.fn(),
    updatePhotographComment: vi.fn(),
    deletePhotographComment: vi.fn(),
  },
  navigate: vi.fn(),
}));

vi.mock("@solidjs/router", () => ({ useNavigate: () => navigate }));

vi.mock("../services/all_api", () => ({
  photographyApi: api,
  i18nApi: { getUiTextBundle: vi.fn() },
}));

import PhotographSocial from "../components/photographs/PhotographSocial";
import type { PhotographCommentResponse } from "../generated";
import { EN_US_DEFAULT_TEXTS } from "../i18n/defaults/en-us";
import { sessionReset } from "../state/auth";
import { setLocaleSignal, setTexts } from "../state/i18n";
import { TEST_ACCOUNT_ID, signIn } from "./session_fixture";

const TEXT = EN_US_DEFAULT_TEXTS;
const PHOTO_ID = "0198f4d0-aaaa-7000-8000-000000000001";
const NOW = "2026-09-03T08:00:00.000Z";

const comment = (
  id: string,
  content: string,
  overrides: Partial<PhotographCommentResponse> = {},
): PhotographCommentResponse => ({
  photograph_id: PHOTO_ID,
  photograph_comment_id: id,
  photograph_comment_content: content,
  photograph_comment_created_at: NOW,
  photograph_comment_total_upvotes: 1,
  photograph_comment_total_downvotes: 0,
  user_id: TEST_ACCOUNT_ID,
  user_name: "member",
  user_profile_picture_url: "",
  vote_state: 2,
  ...overrides,
});

const ok = <T,>(data: T) => ({ success: true, meta: {}, data });
const detail = (comments: PhotographCommentResponse[] = []) =>
  ok({
    photograph: {
      photograph_id: PHOTO_ID,
      photograph_total_upvotes: 3,
      photograph_total_downvotes: 0,
      photograph_view_count: 7,
    },
    comments,
    comments_next_cursor: null,
    vote_state: 2,
  });

/** A request the test settles by hand. */
function deferred<T>() {
  let resolve: (value: T) => void = () => {};
  let reject: (error: Error) => void = () => {};
  const promise = new Promise<T>((resolvePromise, rejectPromise) => {
    resolve = resolvePromise;
    reject = rejectPromise;
  });
  return { promise, resolve, reject };
}

function type(field: HTMLTextAreaElement, value: string): void {
  fireEvent.input(field, { target: { value } });
  flush();
}

const composer = () =>
  screen.getByPlaceholderText(TEXT["blog.comments.placeholder"]) as HTMLTextAreaElement;
const button = (scope: HTMLElement, name: string) =>
  within(scope).getByRole("button", { name }) as HTMLButtonElement;
/** The row of the comment with this text. */
const row = (text: string) => {
  const element = screen.getByText(text).closest(".threaded-comment");
  if (!(element instanceof HTMLElement)) throw new Error(`no comment row for ${text}`);
  return element;
};

describe("photograph social block", () => {
  beforeEach(() => {
    setLocaleSignal("en-US");
    setTexts(TEXT);
    signIn();
    for (const mock of Object.values(api)) mock.mockReset();
    navigate.mockReset();
    vi.spyOn(console, "error").mockImplementation(() => {});
  });

  afterEach(() => {
    cleanup();
    sessionReset();
    vi.restoreAllMocks();
  });

  it("keeps a failed detail read inside the block and loads on retry", async () => {
    api.getPhotographDetail
      .mockRejectedValueOnce(new Error("Service unavailable"))
      .mockResolvedValueOnce(detail());
    render(() => (
      <>
        <p>Photograph metadata</p>
        <PhotographSocial photographId={PHOTO_ID} />
      </>
    ));

    expect((await screen.findByRole("alert")).textContent).toBe(TEXT["blog.comments.failed_load"]);
    // The rest of the viewer does not depend on the social block.
    expect(screen.getByText("Photograph metadata")).toBeTruthy();
    expect(screen.queryByPlaceholderText(TEXT["blog.comments.placeholder"])).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: TEXT["app.error.try_again"] }));
    expect(await screen.findByText(TEXT["photos.no_comments"])).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.getByText("Photograph metadata")).toBeTruthy();
    expect(api.getPhotographDetail).toHaveBeenCalledTimes(2);
    expect(composer().maxLength).toBe(8000);
  });

  it("shows a failed comment under the composer and keeps the draft", async () => {
    api.getPhotographDetail.mockResolvedValue(detail());
    api.submitPhotographComment
      .mockRejectedValueOnce(new Error("Too many requests"))
      .mockResolvedValueOnce(ok(comment("c-new", "A fine photograph")));
    const { container } = render(() => <PhotographSocial photographId={PHOTO_ID} />);
    await screen.findByText(TEXT["photos.no_comments"]);
    type(composer(), "A fine photograph");
    const form = container.querySelector("form");
    if (form === null) throw new Error("expected the comment form");
    fireEvent.submit(form);

    expect((await screen.findByRole("alert")).textContent).toBe(
      TEXT["blog.comments.failed_submit"],
    );
    expect(composer().value).toBe("A fine photograph");
    await waitFor(() =>
      expect(button(form, TEXT["blog.comments.post"]).disabled).toBe(false),
    );

    fireEvent.submit(form);
    await waitFor(() => expect(composer().value).toBe(""));
    expect(screen.queryByRole("alert")).toBeNull();
    expect(row("A fine photograph")).toBeTruthy();
    expect(api.submitPhotographComment).toHaveBeenCalledTimes(2);
  });

  it("keeps the composer read-only while its comment posts", async () => {
    api.getPhotographDetail.mockResolvedValue(detail());
    const posting = deferred<unknown>();
    api.submitPhotographComment.mockReturnValueOnce(posting.promise);
    const { container } = render(() => <PhotographSocial photographId={PHOTO_ID} />);
    await screen.findByText(TEXT["photos.no_comments"]);
    expect(composer().readOnly).toBe(false);
    type(composer(), "A fine photograph");
    const form = container.querySelector("form");
    if (form === null) throw new Error("expected the comment form");
    fireEvent.submit(form);

    // Posting clears the draft when it lands, so nothing may be typed meanwhile.
    await waitFor(() => expect(composer().readOnly).toBe(true));
    posting.resolve(ok(comment("c-new", "A fine photograph")));
    await waitFor(() => expect(composer().readOnly).toBe(false));
    expect(composer().value).toBe("");
    expect(row("A fine photograph")).toBeTruthy();
  });

  it("refuses a comment over the server's limit before sending it", async () => {
    api.getPhotographDetail.mockResolvedValue(detail());
    const { container } = render(() => <PhotographSocial photographId={PHOTO_ID} />);
    await screen.findByText(TEXT["photos.no_comments"]);
    // 4,001 characters in 8,002 UTF-16 units: the count is of characters.
    type(composer(), "\u{1F980}".repeat(4001));
    fireEvent.submit(container.querySelector("form") as HTMLFormElement);

    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain(TEXT["blog.comments.failed_submit"]);
    expect(alert.textContent).toContain("(4001/4000)");
    expect(api.submitPhotographComment).not.toHaveBeenCalled();

    type(composer(), "\u{1F980}".repeat(4000));
    api.submitPhotographComment.mockResolvedValue(ok(comment("c-crab", "crabs")));
    fireEvent.submit(container.querySelector("form") as HTMLFormElement);
    await waitFor(() => expect(api.submitPhotographComment).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
  });

  it("asks about the comment before deleting it and shows a failed delete in the row", async () => {
    api.getPhotographDetail.mockResolvedValue(detail([comment("c1", "First comment")]));
    const confirm = vi.spyOn(window, "confirm").mockReturnValue(false);
    render(() => <PhotographSocial photographId={PHOTO_ID} />);
    const first = await waitFor(() => row("First comment"));

    fireEvent.click(button(first, TEXT["common.delete"]));
    expect(confirm).toHaveBeenCalledWith(TEXT["blog.comments.delete_confirm"]);
    expect(api.deletePhotographComment).not.toHaveBeenCalled();

    confirm.mockReturnValue(true);
    const request = deferred<unknown>();
    api.deletePhotographComment.mockReturnValueOnce(request.promise);
    fireEvent.click(button(first, TEXT["common.delete"]));
    // A second press while the request is in flight is not a second request.
    fireEvent.click(button(first, TEXT["common.delete"]));
    await waitFor(() => expect(button(first, TEXT["common.delete"]).disabled).toBe(true));
    expect(api.deletePhotographComment).toHaveBeenCalledTimes(1);
    request.reject(new Error("Forbidden"));

    const alert = await within(first).findByRole("alert");
    expect(alert.textContent).toBe("Failed to delete comment: Forbidden");
    expect(within(first).getByText("First comment")).toBeTruthy();
    await waitFor(() => expect(button(first, TEXT["common.delete"]).disabled).toBe(false));

    api.deletePhotographComment.mockResolvedValueOnce(ok(null));
    fireEvent.click(button(first, TEXT["common.delete"]));
    expect(await screen.findByText(TEXT["blog.comments.deleted"])).toBeTruthy();
    expect(screen.queryByText("First comment")).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("sends one vote for two quick presses and lets the next press through afterwards", async () => {
    api.getPhotographDetail.mockResolvedValue(detail([comment("c1", "First comment")]));
    const request = deferred<unknown>();
    api.votePhotographComment.mockReturnValueOnce(request.promise);
    api.rescindPhotographCommentVote.mockResolvedValue(ok(null));
    render(() => <PhotographSocial photographId={PHOTO_ID} />);
    const first = await waitFor(() => row("First comment"));
    const upvote = button(first, TEXT["blog.vote.upvote"]);
    expect(upvote.getAttribute("aria-pressed")).toBe("false");

    fireEvent.click(upvote);
    fireEvent.click(upvote);
    await waitFor(() => expect(upvote.disabled).toBe(true));
    expect(button(first, TEXT["blog.vote.downvote"]).disabled).toBe(true);
    expect(upvote.getAttribute("aria-pressed")).toBe("true");
    expect(api.votePhotographComment).toHaveBeenCalledTimes(1);
    expect(api.rescindPhotographCommentVote).not.toHaveBeenCalled();

    request.resolve(ok(null));
    await waitFor(() => expect(upvote.disabled).toBe(false));
    fireEvent.click(upvote);
    await waitFor(() => expect(api.rescindPhotographCommentVote).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(upvote.getAttribute("aria-pressed")).toBe("false"));
    expect(api.votePhotographComment).toHaveBeenCalledTimes(1);
  });

  it("rolls a failed comment vote back", async () => {
    api.getPhotographDetail.mockResolvedValue(detail([comment("c1", "First comment")]));
    api.votePhotographComment.mockRejectedValueOnce(new Error("Too many requests"));
    render(() => <PhotographSocial photographId={PHOTO_ID} />);
    const first = await waitFor(() => row("First comment"));
    const upvote = button(first, TEXT["blog.vote.upvote"]);
    fireEvent.click(upvote);
    await waitFor(() => expect(api.votePhotographComment).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(upvote.disabled).toBe(false));
    expect(upvote.getAttribute("aria-pressed")).toBe("false");
  });

  it("keeps one form per row and a failed reply's draft", async () => {
    api.getPhotographDetail.mockResolvedValue(detail([comment("c1", "First comment")]));
    api.submitPhotographComment
      .mockRejectedValueOnce(new Error("Session expired"))
      .mockResolvedValueOnce(
        ok(comment("c2", "A reply", { parent_photograph_comment_id: "c1" })),
      );
    render(() => <PhotographSocial photographId={PHOTO_ID} />);
    const first = await waitFor(() => row("First comment"));

    fireEvent.click(button(first, TEXT["blog.comments.reply"]));
    const reply = (await within(first).findByPlaceholderText(
      TEXT["blog.comments.reply_placeholder"],
    )) as HTMLTextAreaElement;
    expect(reply.maxLength).toBe(8000);
    // The reply form is the row's one form: edit and delete wait for it.
    expect(button(first, TEXT["common.edit"]).disabled).toBe(true);
    expect(button(first, TEXT["common.delete"]).disabled).toBe(true);
    expect(button(first, TEXT["blog.comments.reply"]).disabled).toBe(false);

    type(reply, "A reply");
    fireEvent.click(button(first, TEXT["blog.comments.submit_reply"]));
    const alert = await within(first).findByRole("alert");
    expect(alert.textContent).toBe(TEXT["blog.comments.failed_reply"]);
    expect(reply.value).toBe("A reply");
    expect(api.submitPhotographComment).toHaveBeenCalledWith(
      { parent_comment_id: "c1", comment_content: "A reply" },
      PHOTO_ID,
    );

    fireEvent.click(button(first, TEXT["blog.comments.submit_reply"]));
    await waitFor(() =>
      expect(
        within(first).queryByPlaceholderText(TEXT["blog.comments.reply_placeholder"]),
      ).toBeNull(),
    );
    expect(within(first).queryByRole("alert")).toBeNull();
    // The reply is a row nested in the first, which is kept in place.
    expect(row("A reply").parentElement).toBe(first);
    const edits = within(first).getAllByRole("button", {
      name: TEXT["common.edit"],
    }) as HTMLButtonElement[];
    expect(edits.map((edit) => edit.disabled)).toEqual([false, false]);
  });

  it("keeps a failed edit open with its text and saves it on the next try", async () => {
    api.getPhotographDetail.mockResolvedValue(detail([comment("c1", "First comment")]));
    api.updatePhotographComment
      .mockRejectedValueOnce(new Error("Conflict"))
      .mockResolvedValueOnce(ok(comment("c1", "Edited comment")));
    render(() => <PhotographSocial photographId={PHOTO_ID} />);
    const first = await waitFor(() => row("First comment"));

    fireEvent.click(button(first, TEXT["common.edit"]));
    const field = await waitFor(() => {
      const element = first.querySelector("textarea");
      if (element === null) throw new Error("edit form not open yet");
      return element;
    });
    expect(field.value).toBe("First comment");
    expect(button(first, TEXT["blog.comments.reply"]).disabled).toBe(true);
    type(field, "Edited comment");
    fireEvent.click(button(first, TEXT["common.save"]));

    expect((await within(first).findByRole("alert")).textContent).toBe(
      TEXT["blog.comments.failed_update"],
    );
    expect(field.value).toBe("Edited comment");
    fireEvent.click(button(first, TEXT["common.save"]));
    expect(await screen.findByText("Edited comment")).toBeTruthy();
    await waitFor(() => expect(first.querySelector("textarea")).toBeNull());
    expect(within(first).queryByRole("alert")).toBeNull();
    expect(api.updatePhotographComment).toHaveBeenLastCalledWith(
      { comment_content: "Edited comment" },
      PHOTO_ID,
      "c1",
    );
  });
});
