import { EditorView } from "@codemirror/view";
import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { createSignal, flush } from "solid-js";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../services/all_api", () => ({
  photographyApi: { uploadPhotograph: vi.fn() },
  i18nApi: { getUiTextBundle: vi.fn() },
}));

import MarkdownEditor, { type MarkdownEditorOptions } from "../components/MarkdownEditor";
import { EN_US_DEFAULT_TEXTS } from "../i18n/defaults/en-us";
import { setLocaleSignal, setTexts } from "../state/i18n";

const LABEL_ID = "post-content-label";

beforeAll(() => {
  // jsdom lays nothing out; CodeMirror only needs these to exist.
  const empty = () => [] as unknown as DOMRectList;
  const rect = () => new DOMRect(0, 0, 0, 0);
  Range.prototype.getClientRects = empty;
  Range.prototype.getBoundingClientRect = rect;
});

beforeEach(() => {
  setLocaleSignal("en-US");
  setTexts(EN_US_DEFAULT_TEXTS);
  flush();
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

function mount(
  initial: string,
  onChange: (value: string) => void,
  options?: MarkdownEditorOptions,
) {
  const [value, setValue] = createSignal(initial);
  const result = render(() => (
    <div>
      <span id={LABEL_ID}>Content</span>
      <MarkdownEditor value={value()} onChange={onChange} labelledBy={LABEL_ID} options={options} />
    </div>
  ));
  flush();
  const element = result.container.querySelector<HTMLElement>(".cm-editor");
  const view = element ? EditorView.findFromDOM(element) : null;
  if (!view) throw new Error("the editor did not mount");
  return { result, view, setValue };
}

function pasteImage(view: EditorView, image: File): void {
  const event = new Event("paste", { bubbles: true, cancelable: true });
  Object.defineProperty(event, "clipboardData", {
    value: { files: [image], items: [], getData: () => "" },
  });
  view.contentDOM.dispatchEvent(event);
}

const preview = (container: HTMLElement) =>
  container.querySelector<HTMLElement>(".markdown-editor-preview .prose");

describe("MarkdownEditor", () => {
  it("shows the initial value in the editor and the preview", async () => {
    const warn = vi.spyOn(console, "warn");
    const { result, view } = mount("# Title\n\nBody", vi.fn());
    expect(view.state.doc.toString()).toBe("# Title\n\nBody");
    await waitFor(() => expect(preview(result.container)?.querySelector("h1")?.textContent).toBe("Title"));
    // Solid reports reads and writes in the wrong reactive scope as warnings.
    expect(warn).not.toHaveBeenCalled();
  });

  it("is named by its label and describes how to leave it by keyboard", () => {
    const { view } = mount("", vi.fn());
    expect(view.contentDOM.getAttribute("aria-labelledby")).toBe(LABEL_ID);
    const hint = document.getElementById(view.contentDOM.getAttribute("aria-describedby") ?? "");
    expect(hint?.textContent).toBe(EN_US_DEFAULT_TEXTS["markdown.tab_hint"]);
    expect(view.contentDOM.getAttribute("spellcheck")).toBe("true");
  });

  it("reports each edit through onChange", () => {
    const onChange = vi.fn();
    const { view } = mount("Hello", onChange);
    view.dispatch({ changes: { from: 5, insert: " world" }, userEvent: "input.type" });
    expect(onChange).toHaveBeenLastCalledWith("Hello world");
  });

  it("replaces the text when the value changes from outside, without echoing it", () => {
    const onChange = vi.fn();
    const { view, setValue } = mount("", onChange);
    setValue("Loaded post");
    flush();
    expect(view.state.doc.toString()).toBe("Loaded post");
    expect(onChange).not.toHaveBeenCalled();
  });

  it("uploads a pasted image and inserts its Markdown at the cursor", async () => {
    const onChange = vi.fn();
    const uploadImage = vi.fn().mockResolvedValue({ url: "https://cdn.example/p.png", alt: "p.png" });
    const { result, view } = mount("Before  after", onChange, { uploadImage });
    view.dispatch({ selection: { anchor: 7 } });
    pasteImage(view, new File(["x"], "p.png", { type: "image/png" }));
    flush();
    expect(result.container.querySelector("[role=status]")?.textContent).toBe(
      EN_US_DEFAULT_TEXTS["common.uploading"],
    );
    // Typing earlier in the text while the upload runs moves the insertion point with it.
    view.dispatch({ changes: { from: 0, insert: "> " } });
    await waitFor(() =>
      expect(view.state.doc.toString()).toBe("> Before ![p.png](https://cdn.example/p.png) after"),
    );
    expect(uploadImage).toHaveBeenCalledTimes(1);
    expect(onChange).toHaveBeenLastCalledWith("> Before ![p.png](https://cdn.example/p.png) after");
    await waitFor(() => expect(result.container.querySelector("[role=status]")?.textContent).toBe(""));
  });

  it("shows an error and leaves the text alone when an upload fails", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    const uploadImage = vi.fn().mockRejectedValue(new Error("offline"));
    const { view } = mount("Text", vi.fn(), { uploadImage });
    pasteImage(view, new File(["x"], "p.png", { type: "image/png" }));
    expect((await screen.findByRole("alert")).textContent).toBe(
      EN_US_DEFAULT_TEXTS["markdown.image_upload_failed"],
    );
    expect(view.state.doc.toString()).toBe("Text");
  });

  it("formats the selection from the toolbar", () => {
    const onChange = vi.fn();
    const { view } = mount("make this bold", onChange);
    view.dispatch({ selection: { anchor: 10, head: 14 } });
    fireEvent.click(screen.getByRole("button", { name: EN_US_DEFAULT_TEXTS["markdown.bold"] }));
    expect(view.state.doc.toString()).toBe("make this **bold**");
    expect(view.state.sliceDoc(view.state.selection.main.from, view.state.selection.main.to)).toBe("bold");
    expect(onChange).toHaveBeenLastCalledWith("make this **bold**");
  });

  it("sanitizes the preview", async () => {
    const { result } = mount('[click](javascript:alert(1))\n\n<script>alert(1)</script>', vi.fn());
    await waitFor(() => expect(preview(result.container)?.textContent).toContain("click"));
    const html = preview(result.container)?.innerHTML ?? "";
    expect(html).not.toContain("javascript:");
    expect(html).not.toContain("<script");
  });

  it("gives each line and preview block the direction of its own text", async () => {
    const { result, view } = mount("مرحبا بالعالم\n\n- عنصر\n- آخر\n\nEnglish", vi.fn());
    expect(view.state.facet(EditorView.perLineTextDirection)).toBe(true);
    expect(view.contentDOM.querySelector(".cm-line")?.getAttribute("dir")).toBe("auto");
    await waitFor(() => expect(preview(result.container)?.querySelector("ul")?.getAttribute("dir")).toBe("rtl"));
    const paragraphs = preview(result.container)?.querySelectorAll("p") ?? [];
    expect([...paragraphs].map((paragraph) => paragraph.getAttribute("dir"))).toEqual(["auto", "auto"]);
  });

  it("switches between writing and preview with tabs on narrow screens", async () => {
    vi.stubGlobal(
      "matchMedia",
      vi.fn().mockReturnValue({
        matches: true,
        addEventListener: vi.fn(),
        removeEventListener: vi.fn(),
      }),
    );
    const { result, view } = mount("**Bold**", vi.fn());
    const write = screen.getByRole("tab", { name: EN_US_DEFAULT_TEXTS["markdown.write"] });
    const show = screen.getByRole("tab", { name: EN_US_DEFAULT_TEXTS["markdown.preview"] });
    expect(write.getAttribute("aria-selected")).toBe("true");
    expect(result.container.querySelector(".markdown-editor-preview")?.hasAttribute("hidden")).toBe(true);

    view.dispatch({ changes: { from: 8, insert: " text" } });
    fireEvent.click(show);
    flush();
    expect(show.getAttribute("aria-selected")).toBe("true");
    expect(result.container.querySelector(".markdown-editor-write")?.hasAttribute("hidden")).toBe(true);
    // The preview catches up at once rather than after the typing pause.
    expect(preview(result.container)?.textContent?.trim()).toBe("Bold text");

    fireEvent.keyDown(show, { key: "ArrowLeft" });
    flush();
    await waitFor(() => expect(write.getAttribute("aria-selected")).toBe("true"));
  });
});
