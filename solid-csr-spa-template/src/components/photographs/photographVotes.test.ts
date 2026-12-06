import { describe, expect, it } from "vitest";
import { type OptimisticVote, applyVote, isRescinding } from "./photographVotes";

const none: OptimisticVote = { up: 3, down: 1, vs: 2 };

describe("optimistic photograph votes", () => {
  it("casts a first vote", () => {
    expect(applyVote(none, true)).toEqual({ up: 4, down: 1, vs: 0 });
    expect(applyVote(none, false)).toEqual({ up: 3, down: 2, vs: 1 });
    expect(isRescinding(none, true)).toBe(false);
  });

  it("takes back a vote pressed twice", () => {
    const up = applyVote(none, true);
    expect(isRescinding(up, true)).toBe(true);
    expect(applyVote(up, true)).toEqual(none);
    const down = applyVote(none, false);
    expect(isRescinding(down, false)).toBe(true);
    expect(applyVote(down, false)).toEqual(none);
  });

  it("switches direction by moving one vote across", () => {
    const up = applyVote(none, true);
    expect(isRescinding(up, false)).toBe(false);
    expect(applyVote(up, false)).toEqual({ up: 3, down: 2, vs: 1 });
    expect(applyVote(applyVote(none, false), true)).toEqual({ up: 4, down: 1, vs: 0 });
  });
});
