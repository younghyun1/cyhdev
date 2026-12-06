import { ApiContractError, type MinecraftSeedTileQuery } from "../generated";
import { decodeSeedTileBinary, SEED_TILE_CONTENT_TYPE, SEED_TILE_MAX_BYTES } from "../components/minecraft/seedTileBinary";
import { decodeSeedTilePng, SEED_PNG_MAX_BYTES } from "../components/minecraft/seedTilePng";
import type { SeedTileFailure } from "../components/minecraft/seedTiles";
import { apiFetch } from "./api";
import { errorCodeFromBody } from "./api_error_code";

/** The JSON error envelope is a few hundred bytes; a longer error body is not read. */
const ERROR_BODY_MAX_BYTES = 4096;

/** Binary success has a bounded decoder; errors retain the ordinary HTTP status contract. */
export async function readSeedTile(query: MinecraftSeedTileQuery, signal: AbortSignal) {
  return decodeSeedTileBinary(await readSeedBytes(query, signal, "/api/minecraft/map/seed-tile.bin", SEED_TILE_CONTENT_TYPE, SEED_TILE_MAX_BYTES));
}

export async function readSeedTilePng(query: MinecraftSeedTileQuery, signal: AbortSignal) {
  return decodeSeedTilePng(await readSeedBytes(query, signal, "/api/minecraft/map/seed-tile.png", "image/png", SEED_PNG_MAX_BYTES), signal);
}

/**
 * Keep the server's whole-second `Retry-After` so the tile store can pause for exactly that long, and the
 * error code that tells a deployment without a seed predictor from a busy or briefly unavailable one.
 */
async function seedTileFailure(response: Response): Promise<SeedTileFailure> {
  const header = response.headers.get("retry-after"), seconds = header !== null && /^\d{1,6}$/.test(header.trim()) ? Number(header.trim()) : null;
  // Only the JSON error envelope is read; any other body is released unread.
  const json = response.headers.get("content-type")?.split(";")[0]?.trim() === "application/json";
  if (!json) await response.body?.cancel();
  const errorCode = json ? errorCodeFromBody(await boundedErrorBody(response)) : null;
  const failure: SeedTileFailure = new ApiContractError(response.status, "Seed map is temporarily unavailable.");
  return Object.assign(failure, seconds === null ? {} : { retryAfterMs: seconds * 1000 }, errorCode === null ? {} : { errorCode });
}

/**
 * The error body as text when it fits in `ERROR_BODY_MAX_BYTES`, otherwise or on a read failure an empty string.
 * A body that stalls is ended by the request's own deadline, which aborts the read.
 */
async function boundedErrorBody(response: Response): Promise<string> {
  if (!response.body) return "";
  const reader = response.body.getReader(), bytes = new Uint8Array(ERROR_BODY_MAX_BYTES); let size = 0;
  try {
    for (;;) {
      const { done, value } = await reader.read(); if (done) break;
      if (value.length > bytes.length - size) { await reader.cancel(); return ""; }
      bytes.set(value, size); size += value.length;
    }
  } catch { return ""; } finally { reader.releaseLock(); }
  return new TextDecoder().decode(bytes.subarray(0, size));
}

async function readSeedBytes(query: MinecraftSeedTileQuery, signal: AbortSignal, endpoint: string, contentType: string, limit: number) {
  const response = await apiFetch(endpoint, { method: "POST", headers: { "Content-Type": "application/json", Accept: contentType }, body: JSON.stringify(query), signal });
  if (!response.ok) throw await seedTileFailure(response);
  if (response.headers.get("content-type")?.split(";")[0]?.trim() !== contentType || !response.body) { await response.body?.cancel(); throw new Error("Invalid seed tile response."); }
  // Fetch already decoded HTTP content encoding; this fixed buffer bounds decompressed bytes and chunk overhead.
  const reader = response.body.getReader(), bytes = new Uint8Array(limit); let size = 0;
  try {
    for (;;) {
      const { done, value } = await reader.read(); if (done) break;
      if (value.length > bytes.length - size) { await reader.cancel(); throw new Error("Seed tile response is too large."); }
      bytes.set(value, size); size += value.length;
    }
  } finally { reader.releaseLock(); }
  return bytes.buffer.slice(0, size);
}
