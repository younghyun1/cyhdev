import { cleanup, render, screen, waitFor } from "@solidjs/testing-library";
import { createMemo } from "solid-js";
import { afterEach, expect, it, vi } from "vitest";
import { createChartPalette } from "../components/chartPalette";

afterEach(() => {
  cleanup();
  const root = document.documentElement;
  root.className = "";
  root.removeAttribute("data-accent");
  root.style.removeProperty("--accent");
  root.style.removeProperty("--site-header-height");
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

const stubMatchMedia = () => {
  const removeEventListener = vi.fn();
  vi.stubGlobal("matchMedia", () => ({ addEventListener: vi.fn(), removeEventListener }));
  return removeEventListener;
};

const Probe = (props: { onBuild?: () => void }) => {
  const palette = createChartPalette();
  // Stands in for a chart's options, which are rebuilt whenever the palette changes.
  const series = createMemo(() => {
    props.onBuild?.();
    return palette().series;
  });
  return <output>{series()}</output>;
};

it("resolves updated CSS tokens after a theme change and disconnects on cleanup", async () => {
  const disconnect = vi.spyOn(MutationObserver.prototype, "disconnect");
  const removeEventListener = stubMatchMedia();
  document.documentElement.style.setProperty("--accent", "#b45309");
  render(() => <Probe />);
  await waitFor(() => expect(screen.getByText("#b45309")).not.toBeNull());
  document.documentElement.style.setProperty("--accent", "#fbbf24");
  document.documentElement.classList.add("dark");
  await waitFor(() => expect(screen.getByText("#fbbf24")).not.toBeNull());
  cleanup();
  expect(disconnect).toHaveBeenCalled();
  expect(removeEventListener).toHaveBeenCalledWith("change", expect.any(Function));
});

it("follows an accent preset, which changes only the data-accent attribute", async () => {
  stubMatchMedia();
  // The preset's value comes from a stylesheet rule keyed on the attribute, so
  // the computed style changes while the class and the style attribute do not.
  let accent = "#b45309";
  vi.spyOn(window, "getComputedStyle").mockImplementation(
    () =>
      ({
        getPropertyValue: (name: string) => (name === "--accent" ? accent : ""),
      }) as CSSStyleDeclaration,
  );
  render(() => <Probe />);
  await waitFor(() => expect(screen.getByText("#b45309")).not.toBeNull());
  accent = "#0f766e";
  document.documentElement.setAttribute("data-accent", "lagoon");
  await waitFor(() => expect(screen.getByText("#0f766e")).not.toBeNull());
  accent = "#b45309";
  document.documentElement.removeAttribute("data-accent");
  await waitFor(() => expect(screen.getByText("#b45309")).not.toBeNull());
});

it("follows a custom accent, which changes only inline custom properties", async () => {
  stubMatchMedia();
  document.documentElement.style.setProperty("--accent", "#b45309");
  render(() => <Probe />);
  await waitFor(() => expect(screen.getByText("#b45309")).not.toBeNull());
  document.documentElement.style.setProperty("--accent", "#0a5ac8");
  await waitFor(() => expect(screen.getByText("#0a5ac8")).not.toBeNull());
});

it("does not rebuild for a style change that leaves the tokens equal", async () => {
  stubMatchMedia();
  document.documentElement.style.setProperty("--accent", "#b45309");
  const onBuild = vi.fn();
  render(() => <Probe onBuild={onBuild} />);
  await waitFor(() => expect(screen.getByText("#b45309")).not.toBeNull());
  const builds = onBuild.mock.calls.length;
  const observed = vi.fn();
  const witness = new MutationObserver(observed);
  witness.observe(document.documentElement, { attributes: true, attributeFilter: ["style"] });
  // The measured bar heights are written to the same attribute on every resize.
  document.documentElement.style.setProperty("--site-header-height", "57px");
  await waitFor(() => expect(observed).toHaveBeenCalled());
  await Promise.resolve();
  witness.disconnect();
  expect(onBuild.mock.calls.length).toBe(builds);
  expect(screen.getByText("#b45309")).not.toBeNull();
});
