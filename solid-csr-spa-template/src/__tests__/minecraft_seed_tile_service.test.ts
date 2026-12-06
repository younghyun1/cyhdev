import { afterEach, describe, expect, it, vi } from "vitest";
import { ApiContractError } from "../generated";
import { readSeedTile } from "../services/minecraft_seed_tile";

const transport = vi.hoisted(() => ({ fetch: vi.fn() }));
vi.mock("../services/api", () => ({ apiFetch: transport.fetch }));

const query = { world: "minecraft:overworld", tile_x: 0, tile_z: 0, level: 0, y: 64 };
async function failure(status: number, retryAfter?: string): Promise<unknown> {
  transport.fetch.mockResolvedValueOnce(new Response("{}", { status, headers: retryAfter === undefined ? {} : { "Retry-After": retryAfter } }));
  return readSeedTile(query, new AbortController().signal).then(() => null, (cause: unknown) => cause);
}

describe("Minecraft seed tile transport", () => {
  afterEach(() => { transport.fetch.mockReset(); });

  it("keeps the status and the whole-second retry hint of a rejected tile", async () => {
    const busy = await failure(429, "1");
    expect(busy).toBeInstanceOf(ApiContractError);
    expect(busy).toMatchObject({ status: 429, retryAfterMs: 1000, message: "Seed map is temporarily unavailable." });
    expect(await failure(503, " 12 ")).toMatchObject({ status: 503, retryAfterMs: 12_000 });
  });

  it("reports no hint when the header is absent or not a count of seconds", async () => {
    for (const header of [undefined, "", "soon", "-1", "1.5", "Wed, 21 Oct 2026 07:28:00 GMT"]) {
      const cause = await failure(429, header);
      expect(cause).toBeInstanceOf(ApiContractError);
      expect(cause).not.toHaveProperty("retryAfterMs");
    }
  });
});
