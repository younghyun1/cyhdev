import { EditorView } from "@codemirror/view";
import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { createSignal, flush } from "solid-js";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("../services/all_api", () => ({
  photographyApi: { uploadPhotograph: vi.fn() },
  i18nApi: { getUiTextBundle: vi.fn() },
}));

import MarkdownEditor, { type MarkdownEditorOptions } from "../components/MarkdownEditor";
import type { UploadedImage } from "../components/markdown/formatting";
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

interface Clipboard {
  readonly types?: readonly string[];
  readonly text?: string;
}

function pasteImages(view: EditorView, images: readonly File[], clipboard: Clipboard = {}): void {
  const event = new Event("paste", { bubbles: true, cancelable: true });
  Object.defineProperty(event, "clipboardData", {
    value: {
      files: images,
      items: [],
      types: clipboard.types ?? ["Files"],
      getData: (type: string) => (type === "text/plain" ? (clipboard.text ?? "") : ""),
    },
  });
  view.contentDOM.dispatchEvent(event);
}

const pasteImage = (view: EditorView, image: File, clipboard?: Clipboard) =>
  pasteImages(view, [image], clipboard);

const png = (name: string) => new File(["x"], name, { type: "image/png" });

/** A promise with its settling functions, for uploads that finish when a test says so. */
function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((done, fail) => {
    resolve = done;
    reject = fail;
  });
  return { promise, resolve, reject };
}

/** Lets pending promise callbacks and timers run. */
const settle = () => new Promise<void>((done) => setTimeout(done, 0));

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
    const onUploadingChange = vi.fn();
    const uploadImage = vi.fn().mockResolvedValue({ url: "https://cdn.example/p.png", alt: "p.png" });
    const { result, view } = mount("Before  after", onChange, { uploadImage, onUploadingChange });
    view.dispatch({ selection: { anchor: 7 } });
    // Copying an image in a browser puts an <img> element beside the file.
    pasteImage(view, png("p.png"), { types: ["text/html", "Files"] });
    flush();
    expect(onUploadingChange).toHaveBeenLastCalledWith(true);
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
    expect(onUploadingChange.mock.calls).toEqual([[true], [false]]);
  });

  it("pastes the text, not its picture, from an office application", async () => {
    const uploadImage = vi.fn();
    const { view } = mount("", vi.fn(), { uploadImage });
    // Word, Excel and LibreOffice put a rendering of the copied text beside it.
    pasteImage(view, png("image.png"), {
      types: ["text/plain", "text/html", "text/rtf", "Files"],
      text: "Cell text",
    });
    await settle();
    expect(uploadImage).not.toHaveBeenCalled();
    expect(view.state.doc.toString()).toBe("Cell text");
  });

  it.each([
    ["in the order they finish", ["a", "b"]],
    ["when the later one finishes first", ["b", "a"]],
  ])("keeps two images pasted at one spot in paste order %s", async (_, finishing) => {
    const uploads = { a: deferred<UploadedImage>(), b: deferred<UploadedImage>() };
    const uploadImage = vi
      .fn()
      .mockReturnValueOnce(uploads.a.promise)
      .mockReturnValueOnce(uploads.b.promise);
    const { view } = mount("x", vi.fn(), { uploadImage });
    view.dispatch({ selection: { anchor: 1 } });
    pasteImage(view, png("a.png"));
    pasteImage(view, png("b.png"));
    for (const name of finishing) {
      uploads[name as "a" | "b"].resolve({ url: `https://cdn.example/${name}.png`, alt: name });
      await settle();
    }
    expect(view.state.doc.toString()).toBe(
      "x![a](https://cdn.example/a.png)![b](https://cdn.example/b.png)",
    );
  });

  it("uploads a dropped image and inserts it where it was dropped", async () => {
    const uploadImage = vi.fn().mockResolvedValue({ url: "https://cdn.example/d.png", alt: "d" });
    const { view } = mount("one two", vi.fn(), { uploadImage });
    const positionAt = vi.spyOn(view, "posAtCoords").mockReturnValue(4);
    const event = new Event("drop", { bubbles: true, cancelable: true });
    Object.defineProperties(event, {
      dataTransfer: { value: { files: [png("d.png")], items: [], types: ["Files"] } },
      clientX: { value: 40 },
      clientY: { value: 12 },
    });
    view.contentDOM.dispatchEvent(event);
    expect(event.defaultPrevented).toBe(true);
    expect(positionAt).toHaveBeenCalledWith({ x: 40, y: 12 });
    await waitFor(() =>
      expect(view.state.doc.toString()).toBe("one ![d](https://cdn.example/d.png)two"),
    );
  });

  it("stops a batch of uploads when the editor goes away", async () => {
    const error = vi.spyOn(console, "error").mockImplementation(() => undefined);
    const warn = vi.spyOn(console, "warn");
    const first = deferred<UploadedImage>();
    const uploadImage = vi
      .fn()
      .mockReturnValueOnce(first.promise)
      .mockResolvedValue({ url: "https://cdn.example/n.png", alt: "n" });
    const { view } = mount("", vi.fn(), { uploadImage });
    pasteImages(view, [png("1.png"), png("2.png"), png("3.png")]);
    cleanup();
    first.reject(new Error("offline"));
    await settle();
    // The failure is logged, but nothing is left to insert the rest into.
    expect(error).toHaveBeenCalledTimes(1);
    expect(uploadImage).toHaveBeenCalledTimes(1);
    expect(warn).not.toHaveBeenCalled();
  });

  it("inserts nothing when an upload finishes after the editor goes away", async () => {
    const warn = vi.spyOn(console, "warn");
    const error = vi.spyOn(console, "error");
    const pending = deferred<UploadedImage>();
    const onChange = vi.fn();
    const onUploadingChange = vi.fn();
    const { view } = mount("Text", onChange, {
      uploadImage: () => pending.promise,
      onUploadingChange,
    });
    pasteImage(view, png("late.png"));
    cleanup();
    pending.resolve({ url: "https://cdn.example/late.png", alt: "late" });
    await settle();
    expect(view.state.doc.toString()).toBe("Text");
    expect(onChange).not.toHaveBeenCalled();
    expect(onUploadingChange.mock.calls).toEqual([[true]]);
    expect(warn).not.toHaveBeenCalled();
    expect(error).not.toHaveBeenCalled();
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

  it("runs a formatting shortcut pressed on the toolbar instead of leaving it to the page", () => {
    const { view } = mount("make this bold", vi.fn());
    view.dispatch({ selection: { anchor: 10, head: 14 } });
    const press = (name: string, key: string) => {
      const event = new KeyboardEvent("keydown", { key, ctrlKey: true, bubbles: true, cancelable: true });
      screen.getByRole("button", { name }).dispatchEvent(event);
      return event;
    };
    expect(press(EN_US_DEFAULT_TEXTS["markdown.bold"], "b").defaultPrevented).toBe(true);
    expect(view.state.doc.toString()).toBe("make this **bold**");
    // Ctrl+K on the link button makes a link rather than opening the command palette.
    expect(press(EN_US_DEFAULT_TEXTS["markdown.link"], "k").defaultPrevented).toBe(true);
    expect(view.state.doc.toString()).toBe("make this **[bold](https://)**");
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

  it("opens preview links in a new tab, so following one keeps the unsaved post", async () => {
    const { result } = mount("[home](/blog) and [site](https://example.com)", vi.fn());
    await waitFor(() => expect(preview(result.container)?.querySelectorAll("a")).toHaveLength(2));
    for (const link of preview(result.container)?.querySelectorAll("a") ?? []) {
      expect(link.getAttribute("target")).toBe("_blank");
      expect(link.getAttribute("rel")).toBe("noopener noreferrer");
    }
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

  it("draws the numbered list for right-to-left pages instead of mirroring its numerals", () => {
    setLocaleSignal("ar");
    flush();
    mount("", vi.fn());
    const numbered = screen.getByRole("button", { name: EN_US_DEFAULT_TEXTS["markdown.ordered_list"] });
    expect(numbered.classList.contains("markdown-editor-tool--directional")).toBe(false);
    // The numerals move to the right of the lines and still read 1 and 2.
    expect([...numbered.querySelectorAll("path")].map((path) => path.getAttribute("d"))).toEqual([
      "M17 5l1.5-1v5",
      "M17 14.5a1.5 1.5 0 0 1 3 0c0 1.5-3 2-3 3.5h3",
      "M4 7h10",
      "M4 12h10",
      "M4 17h10",
    ]);
    // A quote bar has no glyph to read backwards, so its icon still mirrors.
    const quote = screen.getByRole("button", { name: EN_US_DEFAULT_TEXTS["markdown.quote"] });
    expect(quote.classList.contains("markdown-editor-tool--directional")).toBe(true);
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
    // The tabs are named after the field they switch.
    expect(screen.getByRole("tablist", { name: "Content" })).toBeTruthy();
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
