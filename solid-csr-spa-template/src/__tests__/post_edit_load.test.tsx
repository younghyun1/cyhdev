import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { flush } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { readPost, updatePost, navigate } = vi.hoisted(() => ({
  readPost: vi.fn(),
  updatePost: vi.fn(),
  navigate: vi.fn(),
}));

vi.mock("@solidjs/router", () => ({
  useNavigate: () => navigate,
  useParams: () => ({ post_id: "a-readable-slug" }),
}));

vi.mock("../services/all_api", () => ({
  blogApi: { readPost, updatePost },
  i18nApi: { getUiTextBundle: vi.fn() },
}));

// The real editor is a large third-party widget; the page only needs a field.
vi.mock("../components/MarkdownEditor", () => ({
  default: (props: { value: string; onChange: (value: string) => void }) => (
    <textarea
      data-testid="editor"
      value={props.value}
      onInput={(event) => props.onChange(event.currentTarget.value)}
    />
  ),
}));

import EditPostPage from "../pages/posts/Edit";

const POST_ID = "0198f4d0-aaaa-7000-8000-000000000001";

const loaded = (published = true) => ({
  success: true,
  meta: {},
  data: {
    comments: [],
    comments_next_cursor: null,
    post: {
      post_content: "<p>Body</p>",
      post_id: POST_ID,
      post_is_published: published,
      post_metadata: { markdown_content: "Body in Markdown" },
      post_slug: "a-readable-slug",
      post_title: "Existing title",
    },
    post_tags: ["rust", "solid"],
    vote_state: 2,
  },
});

describe("post editor load state", () => {
  beforeEach(() => {
    readPost.mockReset();
    updatePost.mockReset();
    navigate.mockReset();
  });

  afterEach(() => cleanup());

  it("shows no form after a failed load, and loads on retry", async () => {
    readPost.mockRejectedValueOnce(new Error("Service unavailable"));
    readPost.mockResolvedValueOnce(loaded());
    const { container } = render(() => <EditPostPage />);

    expect((await screen.findByRole("alert")).textContent).toContain("Service unavailable");
    expect(container.querySelector("form")).toBeNull();
    expect(container.querySelector('button[type="submit"]')).toBeNull();
    expect(screen.queryByPlaceholderText("Title")).toBeNull();
    expect(screen.getByRole("link", { name: "Go back" }).getAttribute("href")).toBe(
      "/blog/a-readable-slug",
    );

    fireEvent.click(screen.getByRole("button", { name: "Try again" }));
    const title = await screen.findByPlaceholderText("Title");
    expect((title as HTMLInputElement).value).toBe("Existing title");
    expect(screen.queryByRole("alert")).toBeNull();
    expect(readPost).toHaveBeenCalledTimes(2);
  });

  it("shows the error and the retry for a failure that carries no message", async () => {
    readPost.mockRejectedValueOnce(new Error(""));
    readPost.mockResolvedValueOnce(loaded());
    const { container } = render(() => <EditPostPage />);
    expect((await screen.findByRole("alert")).textContent).toContain("Failed to load post.");
    expect(container.querySelector("form")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(((await screen.findByPlaceholderText("Title")) as HTMLInputElement).value).toBe("Existing title");
  });

  it("treats an unsuccessful answer as a failed load", async () => {
    readPost.mockResolvedValue({ success: false, data: null, meta: {} });
    const { container } = render(() => <EditPostPage />);
    expect((await screen.findByRole("alert")).textContent).toContain("Failed to load post.");
    expect(container.querySelector("form")).toBeNull();
  });

  it("saves to the canonical id of the loaded post, not the slug in the address", async () => {
    readPost.mockResolvedValue(loaded());
    updatePost.mockResolvedValue({
      success: true,
      meta: {},
      data: { post_id: POST_ID, post_slug: "a-readable-slug" },
    });
    const { container } = render(() => <EditPostPage />);

    const title = await screen.findByPlaceholderText("Title");
    expect((screen.getByTestId("editor") as HTMLTextAreaElement).value).toBe("Body in Markdown");
    expect((screen.getByPlaceholderText("Tags (comma separated)") as HTMLInputElement).value).toBe(
      "rust, solid",
    );
    fireEvent.input(title, { target: { value: "New title" } });
    flush();
    fireEvent.submit(container.querySelector("form") as HTMLFormElement);

    await waitFor(() => expect(updatePost).toHaveBeenCalledTimes(1));
    expect(readPost).toHaveBeenCalledWith("a-readable-slug");
    expect(updatePost).toHaveBeenCalledWith(
      {
        post_title: "New title",
        post_content: "Body in Markdown",
        post_tags: ["rust", "solid"],
        post_is_published: true,
      },
      POST_ID,
    );
    await waitFor(() =>
      expect(navigate).toHaveBeenCalledWith("/blog/a-readable-slug", { replace: true }),
    );
  });

  it("keeps the form and reports a failed save separately", async () => {
    readPost.mockResolvedValue(loaded(false));
    updatePost.mockRejectedValue(new Error("Conflict"));
    const { container } = render(() => <EditPostPage />);
    await screen.findByPlaceholderText("Title");
    expect(screen.getByRole("button", { name: "Save Draft" })).toBeTruthy();

    fireEvent.submit(container.querySelector("form") as HTMLFormElement);
    expect(await screen.findByText("Conflict")).toBeTruthy();
    expect(container.querySelector("form")).not.toBeNull();
    expect(navigate).not.toHaveBeenCalled();
  });
});
