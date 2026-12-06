/**
 * Capture times are the camera's wall clock. EXIF carries no time zone, and
 * the server stores the reading as if it were UTC, so the value is not an
 * instant: converting it to the viewer's zone would show a 14:03 photograph as
 * 23:03 in Seoul and 06:03 in Los Angeles. These helpers read it back in UTC,
 * which gives every viewer the time on the camera.
 *
 * A photograph without a capture time falls back to its upload time, which is
 * a real instant and keeps the viewer's zone.
 */

interface DatedPhotograph {
  readonly photograph_shot_at?: string | null;
  readonly photograph_created_at: string;
}

/** The month a photograph is filed under: a sortable key and a heading. */
export interface PhotographMonth {
  /** `YYYY-MM` with a zero-based month; consistent, so text order is date order. */
  readonly key: string;
  readonly label: string;
}

/** The capture time as the camera showed it, in the given locale's format. */
export function formatCaptureTime(shotAt: string, locale: string): string {
  return new Date(shotAt).toLocaleString(locale, { timeZone: "UTC" });
}

export function photographMonth(
  photograph: DatedPhotograph,
  locale: string,
): PhotographMonth {
  const shotAt = photograph.photograph_shot_at;
  const wallClock = shotAt !== null && shotAt !== undefined;
  const date = new Date(wallClock ? shotAt : photograph.photograph_created_at);
  const year = wallClock ? date.getUTCFullYear() : date.getFullYear();
  const month = wallClock ? date.getUTCMonth() : date.getMonth();
  return {
    key: `${year}-${String(month).padStart(2, "0")}`,
    label: date.toLocaleDateString(locale, {
      year: "numeric",
      month: "long",
      ...(wallClock ? { timeZone: "UTC" } : {}),
    }),
  };
}
