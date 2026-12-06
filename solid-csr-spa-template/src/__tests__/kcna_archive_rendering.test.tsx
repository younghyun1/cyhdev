import { cleanup, render } from "@solidjs/testing-library";
import { createSignal, flush } from "solid-js";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

import Histogram from "../components/kcna_archive/Histogram";
import Reader from "../components/kcna_archive/Reader";
import Segments from "../components/kcna_archive/Segments";
import { Notice } from "../components/kcna_archive/Notice";
import { EN_US_DEFAULT_TEXTS } from "../i18n/defaults/en-us";
import type { ArchiveDocumentResponse } from "../services/contracts/kcna_archive";
import { setLocaleSignal, setTexts } from "../state/i18n";

const document_: ArchiveDocumentResponse = {
  id: "0198f4d0-aaaa-7000-8000-000000000001",
  title: [
    { text: "<script>bad()</script> ", hit: false },
    { text: "다리", hit: true },
  ],
  paragraphs: [[{ text: '<img src=x onerror="bad()">', hit: false }]],
  publicationDate: "2026-09-02",
  publicationPrecision: "day",
  language: "kor",
  source: "kcna_kp",
  sources: ["kcna_kp"],
  canonicalUrl: "http://www.kcna.kp/kp/article/q/1.kcmsf",
  category: null,
  sourceRecordId: null,
  metadata: null,
  translations: [{ id: "0198f4d0-aaaa-7000-8000-000000000002", language: "eng", title: "Bridge" }],
  copies: [{ id: "0198f4d0-aaaa-7000-8000-000000000003", source: "kcna_co_jp", canonicalUrl: "http://www.kcna.co.jp/a.html" }],
};

describe("archive text rendering", () => {
  beforeEach(() => {
    setLocaleSignal("en-US");
    setTexts(EN_US_DEFAULT_TEXTS);
  });
  afterEach(() => cleanup());

  it("renders matches as marks and everything else as plain text", () => {
    const result = render(() => <Segments segments={document_.title} />);
    expect(result.container.querySelectorAll("mark")).toHaveLength(1);
    expect(result.container.querySelector("mark")?.textContent).toBe("다리");
    expect(result.container.querySelector("script")).toBeNull();
    expect(result.container.textContent).toContain("<script>bad()</script>");
  });

  it("gives the article its own language, reads left to right, and offers no stored-page link", () => {
    const result = render(() => (
      <Reader
        document={document_}
        beside={undefined}
        besideLanguage={undefined}
        hrefFor={(id) => `/x/${id}`}
        onBeside={() => {}}
      />
    ));
    const title = result.container.querySelector(".kcna-document-title");
    expect(title?.getAttribute("lang")).toBe("kor");
    expect(title?.getAttribute("dir")).toBe("ltr");
    const body = result.container.querySelector(".kcna-document-body");
    expect(body?.getAttribute("lang")).toBe("kor");
    expect(body?.getAttribute("dir")).toBe("ltr");
    expect(result.container.querySelector("img")).toBeNull();
    const hrefs = Array.from(result.container.querySelectorAll("a"), (link) => link.getAttribute("href"));
    expect(hrefs.some((href) => href?.includes("/raw"))).toBe(false);
    const source = Array.from(result.container.querySelectorAll("a")).find((link) => link.textContent === "Source page");
    expect(source?.getAttribute("href")).toBe(document_.canonicalUrl);
    expect(source?.getAttribute("rel")).toBe("noreferrer noopener");
    expect(source?.getAttribute("target")).toBe("_blank");
  });

  it("keeps the page still for links between editions only when the reader is beside the list", () => {
    const link = (keepScroll: boolean | undefined): Element | null =>
      render(() => (
        <Reader
          document={document_}
          beside={undefined}
          besideLanguage={undefined}
          hrefFor={(id) => `/x/${id}`}
          keepScroll={keepScroll}
          onBeside={() => {}}
        />
      )).container.querySelector(".kcna-translation-link");
    expect(link(true)?.hasAttribute("noscroll")).toBe(true);
    cleanup();
    expect(link(undefined)?.hasAttribute("noscroll")).toBe(false);
  });

  it("shows both editions in rows when a translation is open, each in its language", () => {
    const beside: ArchiveDocumentResponse = {
      ...document_,
      id: "0198f4d0-aaaa-7000-8000-000000000002",
      language: "eng",
      title: [{ text: "Bridge", hit: false }],
      paragraphs: [[{ text: "English text", hit: false }]],
    };
    const result = render(() => (
      <Reader
        document={document_}
        beside={beside}
        besideLanguage="eng"
        hrefFor={(id) => `/x/${id}`}
        onBeside={() => {}}
      />
    ));
    const rows = result.container.querySelectorAll(".kcna-parallel-row");
    expect(rows).toHaveLength(1);
    expect(rows[0]?.children[0]?.getAttribute("lang")).toBe("kor");
    expect(rows[0]?.children[1]?.getAttribute("lang")).toBe("eng");
    expect(result.container.querySelector("[aria-pressed='true']")?.textContent).toBe("Close side by side");
  });
});

describe("archive lists across reads", () => {
  beforeEach(() => {
    setLocaleSignal("en-US");
    setTexts(EN_US_DEFAULT_TEXTS);
  });
  afterEach(() => cleanup());

  // Every read answers with new objects, even for records already on screen.
  const months = (scale: number) =>
    ["2024-11-01", "2024-12-01", "2025-01-01", "2025-02-01", "2026-01-01"].map((start, index) => ({
      start,
      count: (index + 1) * scale,
    }));

  it("keeps each histogram bar and year label when a search returns the same months", () => {
    const [buckets, setBuckets] = createSignal(months(1));
    const result = render(() => (
      <Histogram buckets={buckets()} from={null} to={null} onSelect={() => {}} />
    ));
    const bars = Array.from(result.container.querySelectorAll("rect"));
    const labels = Array.from(result.container.querySelectorAll(".kcna-histogram-axis span"));
    expect(bars.length).toBeGreaterThan(5);
    expect(labels.map((label) => label.textContent)).toEqual(["2025", "2026"]);
    const tallest = () => bars.at(-1)?.getAttribute("style");
    const before = tallest();

    setBuckets(months(2).map((bucket, index) => (index === 0 ? { ...bucket, count: 50 } : bucket)));
    flush();

    const barsAfter = Array.from(result.container.querySelectorAll("rect"));
    expect(barsAfter).toHaveLength(bars.length);
    expect(barsAfter.every((bar, index) => bar === bars[index])).toBe(true);
    const labelsAfter = Array.from(result.container.querySelectorAll(".kcna-histogram-axis span"));
    expect(labelsAfter.every((label, index) => label === labels[index])).toBe(true);
    // The kept bars still follow the new counts.
    expect(tallest()).not.toBe(before);
  });

  it("keeps each translation row when the document is read again", () => {
    const [current, setCurrent] = createSignal<ArchiveDocumentResponse>(document_);
    const result = render(() => (
      <Reader
        document={current()}
        beside={undefined}
        besideLanguage={undefined}
        hrefFor={(id) => `/x/${id}`}
        onBeside={() => {}}
      />
    ));
    const row = result.container.querySelector(".kcna-translation");
    expect(row).not.toBeNull();

    setCurrent({
      ...document_,
      translations: document_.translations.map((translation) => ({ ...translation, title: "Bridge (revised)" })),
    });
    flush();

    expect(result.container.querySelector(".kcna-translation")).toBe(row);
    expect(row?.querySelector(".kcna-translation-title")?.textContent).toBe("Bridge (revised)");
  });
});

describe("archive notices", () => {
  beforeEach(() => {
    setLocaleSignal("en-US");
    setTexts(EN_US_DEFAULT_TEXTS);
  });
  afterEach(() => cleanup());

  it("reads a missing snapshot as a status and a real failure as an alert", () => {
    const state = render(() => <Notice kind="notInstalled" />);
    expect(state.container.querySelector("[role='status']")?.textContent).toContain("not installed");
    expect(state.container.querySelector("[role='alert']")).toBeNull();
    cleanup();
    const failure = render(() => <Notice kind="network" onRetry={() => {}} />);
    expect(failure.container.querySelector("[role='alert']")?.textContent).toContain("could not be reached");
    expect(failure.container.querySelector("button")?.textContent).toBe("Retry");
  });
});
