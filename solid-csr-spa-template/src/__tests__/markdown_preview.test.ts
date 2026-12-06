import { describe, expect, it } from "vitest";

import { renderMarkdownPreview } from "../utils/markdownPreview";

describe("Markdown preview rendering", () => {
  it("renders GitHub Flavored Markdown the way published posts are rendered", () => {
    const html = renderMarkdownPreview(
      "| a | b |\n| --- | --- |\n| 1 | 2 |\n\n~~gone~~\n\n- [x] done\n\nsee https://example.com\n",
    );
    expect(html).toContain("<table>");
    expect(html).toContain("<del>gone</del>");
    expect(html).toMatch(/<input[^>]*type="checkbox"/);
    expect(html).toContain('<a href="https://example.com">');
  });

  it("removes scripts, event attributes, and javascript: links", () => {
    const html = renderMarkdownPreview(
      '<script>alert(1)</script>\n\n[click](javascript:alert(1)) <img src="x" onerror="alert(1)">\n',
    );
    expect(html).not.toContain("<script");
    expect(html).not.toContain("javascript:");
    expect(html).not.toContain("onerror");
    expect(html).toContain(">click</a>");
  });

  it("removes unsafe link and image addresses that the Markdown parser lets through", () => {
    const html = renderMarkdownPreview(
      "![x](javascript:alert(1)) [v](vbscript:msgbox(1)) [d](data:text/html,<script>alert(1)</script>)\n",
    );
    const parsed = document.createElement("template");
    parsed.innerHTML = html;
    const links = [...parsed.content.querySelectorAll("a")];
    // The links are still rendered, so it is their addresses that were removed.
    expect(links.map((link) => link.textContent)).toEqual(["v", "d"]);
    const addresses = [...parsed.content.querySelectorAll("[href], [src]")].flatMap((element) => [
      element.getAttribute("href") ?? "",
      element.getAttribute("src") ?? "",
    ]);
    expect(addresses.filter((address) => /^\s*(javascript|vbscript|data):/i.test(address))).toEqual([]);
  });

  it("leaves raw HTML out, as the server does", () => {
    expect(renderMarkdownPreview("<b>bold</b> text")).toBe("<p>bold text</p>\n");
  });
});
