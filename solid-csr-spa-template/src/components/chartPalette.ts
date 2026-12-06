import { createSignal, onSettled } from "solid-js";

type ChartPalette = {
  readonly bg: string;
  readonly border: string;
  readonly font: string;
  readonly series: string;
  readonly fill: string;
};

const samePalette = (first: ChartPalette, second: ChartPalette): boolean =>
  first.bg === second.bg &&
  first.border === second.border &&
  first.font === second.font &&
  first.series === second.series &&
  first.fill === second.fill;

/** Resolve CSS tokens once per appearance change, not once per streamed data point. */
export function createChartPalette() {
  const readPalette = (): ChartPalette => {
    const styles = getComputedStyle(document.documentElement);
    const token = (name: string) => styles.getPropertyValue(name).trim();
    return {
      bg: token("--surface"),
      border: token("--line"),
      font: token("--ink-muted"),
      series: token("--accent"),
      fill: token("--accent-soft"),
    };
  };
  // Equal tokens are not a change. The root style attribute also carries the
  // measured bar heights, which are rewritten on every resize, and a chart
  // must not rebuild its options for those.
  const [palette, setPalette] = createSignal(readPalette(), { equals: samePalette });
  onSettled(() => {
    // The theme changes the root class, an accent preset changes data-accent,
    // and a custom accent changes inline custom properties alone. Reading after
    // the attribute changes keeps the canvas from lagging one choice behind.
    const observer = new MutationObserver(() => setPalette(readPalette()));
    observer.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["class", "data-accent", "style"],
    });
    const mobile = window.matchMedia("(max-width: 767px)");
    const update = () => setPalette(readPalette());
    mobile.addEventListener("change", update);
    setPalette(readPalette());
    return () => {
      observer.disconnect();
      mobile.removeEventListener("change", update);
    };
  });
  return palette;
}
