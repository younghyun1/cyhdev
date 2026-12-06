import { cleanup, render } from "@solidjs/testing-library";
import { flush } from "solid-js";
import { afterEach, describe, expect, it, vi } from "vitest";
import { CallPanel } from "../components/call/CallPanel";
import type { RemoteTile } from "../state/rtc";

const state = vi.hoisted(() => ({
  setTiles: null as ((tiles: RemoteTile[]) => void) | null,
}));

vi.mock("../state/rtc", async () => {
  const { createSignal } = await import("solid-js");
  const [tiles, setTiles] = createSignal<RemoteTile[]>([]);
  state.setTiles = (next) => setTiles(next);
  const rtc = {
    callState: () => "in_call",
    callError: () => null,
    localStream: () => null,
    micOn: () => true,
    camOn: () => true,
    selfActor: () => null,
    remoteTiles: tiles,
    participantCount: () => tiles().length,
    joinCall: () => Promise.resolve(),
    leaveCall: () => undefined,
    toggleMic: () => undefined,
    toggleCamera: () => undefined,
  };
  return { useRtc: () => rtc };
});

// One stream object per participant, as the peer connection keeps them.
const streams = new Map<string, MediaStream>();

/** A fresh row object each time, as the provider's tile list produces. */
function tile(id: string, micOn = true): RemoteTile {
  const streamId = `user:${id}`;
  let stream = streams.get(streamId);
  if (!stream) {
    stream = { id: streamId } as unknown as MediaStream;
    streams.set(streamId, stream);
  }
  return {
    streamId,
    stream,
    participant: {
      actor: {
        actor_key: { type: "user", value: id },
        sender_kind: 1,
        user_id: id,
        display_name: `participant ${id}`,
        country_flag: null,
        user_profile_picture_url: null,
      },
      mic_on: micOn,
      cam_on: true,
    },
  };
}

function show(tiles: RemoteTile[]): HTMLVideoElement[] {
  state.setTiles?.(tiles);
  flush();
  return [...document.querySelectorAll("video")];
}

const labels = () =>
  [...document.querySelectorAll("[title^='participant']")].map((node) =>
    node.getAttribute("title"),
  );

describe("call panel tiles", () => {
  afterEach(() => {
    cleanup();
    state.setTiles?.([]);
    flush();
  });

  it("keeps every video element when one participant's state changes", () => {
    render(() => <CallPanel />);
    const before = show([tile("a"), tile("b")]);
    expect(before).toHaveLength(2);
    expect(document.querySelectorAll("[aria-label]")).toHaveLength(0);

    const after = show([tile("a", false), tile("b")]);

    expect(after).toHaveLength(2);
    expect(after[0]).toBe(before[0]);
    expect(after[1]).toBe(before[1]);
    expect(labels()).toEqual(["participant a", "participant b"]);
    // The change itself still reaches the tile: the muted marker appears.
    expect(document.querySelectorAll("[aria-label]")).toHaveLength(1);
  });

  it("keeps the remaining tiles when someone joins or leaves", () => {
    render(() => <CallPanel />);
    const [first, second] = show([tile("a"), tile("b")]);

    const joined = show([tile("a"), tile("b"), tile("c")]);
    expect(joined).toHaveLength(3);
    expect(joined[0]).toBe(first);
    expect(joined[1]).toBe(second);

    const left = show([tile("b"), tile("c")]);
    expect(left).toHaveLength(2);
    expect(left[0]).toBe(second);
    expect(left[1]).toBe(joined[2]);
  });
});
