# Blog post editor

`solid-csr-spa-template/src/components/MarkdownEditor.tsx` is the Markdown editor on the new-post and edit-post pages (`/blog/new`, `/blog/:post_id/edit`). It replaced Toast UI Editor 3.2.3 on 2026-12-06, after npm marked that package as no longer supported. It loads only with those routes; the initial module graph does not contain it.

## Source and preview

The source pane is CodeMirror 6 (`@codemirror/state`, `view`, `commands`, `language`, `lang-markdown`, and `@lezer/highlight`). It uses `markdownLanguage` directly rather than `markdown()`, so the HTML, CSS, and JavaScript languages that `markdown()` embeds are left out of the bundle. It has undo history, the default keymap, list and quote continuation on Enter, line wrapping, and the platform's spelling help. Brackets and quotes are not closed automatically: in prose a typed `(` or `"` is rarely code, and an inserted partner gets in the way.

The preview (`utils/markdownPreview.ts`) renders with marked and sanitizes the result with DOMPurify's HTML profile, the profile the post page applies to published HTML. The server renders saved posts with comrak (`rust-be-template/src/features/blog/service/markdown.rs`), and both sides use the same dialect: GitHub Flavored Markdown tables, strikethrough, task lists, and bare links; no hard line breaks for single newlines; raw HTML left out. Posts saved before 2026-12-06 keep the HTML stored then, without those extensions, until they are saved again. The preview catches up 150 ms after typing pauses and is not rendered while hidden.

## Layout and controls

At 768 pixels and wider the source and preview sit side by side in one bordered box whose height is `options.height` (28rem by default). Below 768 pixels Write and Preview tabs replace the second column; only the selected pane is shown and the arrow keys switch tabs. A formatting button pressed while the preview shows returns to the source first.

The toolbar holds heading, bold, italic, link, image, code, quote, bulleted list, numbered list, and table. It is one tab stop: the arrow keys, Home, and End move between buttons, mirrored in right-to-left pages. Buttons are fixed squares (36 pixels, 44 below 768) showing an icon; their accessible names and titles come from the `markdown.*` UI text keys, and the list and quote icons mirror in right-to-left pages. Bold, italic, and link also have Ctrl or Command with B, I, and K. Code is inline within a line and a fenced block across lines or on an empty line. Heading, bold, italic, code, quote, and both lists remove their formatting when it is already there. Styles live in `styles/markdown-editor.css` and use only site tokens, including the `md-*` syntax classes, so the editor follows light and dark mode and the chosen accent.

## Keyboard and assistive technology

The editing surface takes its name from the page's visible label (`labelledBy`) and is described by a hint under the editor. Tab indents, as nested list items need; Escape and then Tab within two seconds moves focus on, following CodeMirror's accessibility guidance. Escape also collapses a selection, and the editor's own Escape binding keeps that from cancelling the Tab exit. The preview pane can take focus so it can be scrolled by keyboard.

## Images

Pasting or dropping image files, or choosing them with the image button, uploads each one through `components/markdown/uploadPostImage.ts`: a photograph in the `post` context, with an AVIF thumbnail rendered in the browser as the gallery upload does. Files upload one at a time, and each inserts `![file name](address)` where the paste, drop, or cursor was, moved along by any typing during the upload. A status line reads "Uploading..." while uploads run. A failed upload shows an error and changes no text. `options.uploadImage` replaces the uploader.

## Direction and value

Each source line carries `dir="auto"` and `EditorView.perLineTextDirection` is on, so an Arabic line and an English line in one post each read and move the cursor in their own direction. The preview marks its blocks with `utils/blockDirections.ts`, shared with the post page. The editor's own controls follow the page direction.

A change to `value` from outside, such as a loaded post, replaces the document without calling `onChange` and without an undo step. Every edit in the editor calls `onChange` with the whole text. The view is destroyed when the component unmounts; an upload that finishes afterwards inserts nothing.

## Verification

Vitest: `src/__tests__/markdown_editor.test.tsx` (component), `markdown_formatting.test.ts` (toolbar commands), `markdown_preview.test.ts` (rendering and sanitization). Browser: `e2e/blog-editor.spec.ts`, the editor check in `e2e/desktop.spec.ts`, and the `/blog/new` and edit routes in the layout suite. Backend: the tests in `features/blog/service/markdown.rs`.
