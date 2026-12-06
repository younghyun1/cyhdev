import { cleanup, render } from "@solidjs/testing-library";
import { Show, createSignal, flush } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type {
  ChatActor,
  LiveChatServerEvent,
  RtcParticipant,
} from "../dtos/responses/live_chat";
import { CallPanel } from "../components/call/CallPanel";
import type * as RtcServices from "../services/rtc";
import { RtcProvider, useRtc } from "../state/rtc";

interface FakeTrack {
  kind: "audio" | "video";
  enabled: boolean;
  stop: ReturnType<typeof vi.fn>;
}

interface FakePeer {
  close: ReturnType<typeof vi.fn>;
  resolveOffer: (() => void) | null;
  /** Report a connection state the way the browser does. */
  setConnectionState: (state: RTCPeerConnectionState) => void;
}

const harness = vi.hoisted(() => ({
  frames: [] as string[],
  setConnectionState: null as ((state: "open" | "closed") => void) | null,
  emit: null as ((event: LiveChatServerEvent) => void) | null,
  resolveMedia: null as ((stream: MediaStream) => void) | null,
  deferOffer: false,
  rejectAnswer: false,
  refuseAnswerFrames: false,
  peers: [] as FakePeer[],
  /** Every remote description applied, with the index of the peer it went to. */
  remoteDescriptions: [] as { peer: number; type: string; sdp: string }[],
}));

vi.mock("../state/live_chat_socket", async () => {
  const { createSignal } = await import("solid-js");
  const [connectionState, setConnectionState] = createSignal<"open" | "closed">("open");
  harness.setConnectionState = (state) => setConnectionState(state);
  const socket = {
    connectionState,
    isBinary: () => false,
    send: (frame: ArrayBuffer | string) => {
      const text = typeof frame === "string" ? frame : "binary";
      if (harness.refuseAnswerFrames && text.includes('"answer"')) return false;
      harness.frames.push(text);
      return true;
    },
    acquire: () => () => undefined,
    onEvent: (handler: (event: LiveChatServerEvent) => void) => {
      harness.emit = handler;
      return () => {
        harness.emit = null;
      };
    },
  };
  return { useLiveChatSocket: () => socket };
});

vi.mock("../services/rtc", async (importOriginal) => {
  const actual = await importOriginal<typeof RtcServices>();
  return {
    ...actual,
    applyCodecPreferences: () => undefined,
    requestUserMedia: () =>
      new Promise<MediaStream>((resolve) => {
        harness.resolveMedia = resolve;
      }),
    createPeerConnection: () => {
      const index = harness.peers.length;
      const connection = {
        onicecandidate: null,
        ontrack: null,
        onconnectionstatechange: null as (() => void) | null,
        connectionState: "new" as RTCPeerConnectionState,
        close: vi.fn(),
        addTrack: () => undefined,
        getTransceivers: () => [],
        createOffer: () =>
          new Promise<RTCSessionDescriptionInit>((resolve) => {
            const offer = { type: "offer" as const, sdp: "v=0" };
            if (!harness.deferOffer) return resolve(offer);
            peer.resolveOffer = () => resolve(offer);
          }),
        setLocalDescription: () => Promise.resolve(),
        createAnswer: () => Promise.resolve({ type: "answer" as const, sdp: "v=0" }),
        setRemoteDescription: (description: RTCSessionDescriptionInit) => {
          if (harness.rejectAnswer) return Promise.reject(new Error("answer rejected"));
          harness.remoteDescriptions.push({
            peer: index,
            type: description.type,
            sdp: description.sdp ?? "",
          });
          return Promise.resolve();
        },
      };
      const peer: FakePeer = {
        close: connection.close,
        resolveOffer: null,
        setConnectionState: (state) => {
          connection.connectionState = state;
          connection.onconnectionstatechange?.();
        },
      };
      harness.peers.push(peer);
      return connection as unknown as RTCPeerConnection;
    },
  };
});

function userActor(id: string): ChatActor {
  return {
    actor_key: { type: "user", value: id },
    sender_kind: 1,
    user_id: id,
    display_name: `user ${id}`,
    country_flag: null,
    user_profile_picture_url: null,
  };
}

function inCall(actor: ChatActor): RtcParticipant {
  return { actor, mic_on: true, cam_on: true };
}

function peerState(actor: ChatActor, phase: "joined" | "left"): LiveChatServerEvent {
  return { type: "rtc", kind: "peer_state", actor, phase, mic_on: true, cam_on: true };
}

function fakeStream(): { stream: MediaStream; tracks: FakeTrack[] } {
  const tracks: FakeTrack[] = [
    { kind: "audio", enabled: true, stop: vi.fn() },
    { kind: "video", enabled: true, stop: vi.fn() },
  ];
  const stream = {
    getTracks: () => tracks,
    getAudioTracks: () => tracks.filter((track) => track.kind === "audio"),
    getVideoTracks: () => tracks.filter((track) => track.kind === "video"),
  };
  return { stream: stream as unknown as MediaStream, tracks };
}

function renderRtc(): ReturnType<typeof useRtc> {
  let context: ReturnType<typeof useRtc> | undefined;
  const Probe = () => {
    context = useRtc();
    return null;
  };
  render(() => (
    <RtcProvider>
      <Probe />
    </RtcProvider>
  ));
  if (!context) throw new Error("RTC context was not provided");
  return context;
}

const framesOfKind = (kind: string) =>
  harness.frames.filter((frame) => frame.includes(`"${kind}"`));
const joinFrames = () => framesOfKind("join");
const leaveFrames = () => framesOfKind("leave");

/** Let the provider's async signal handlers run, then apply their writes. */
async function settle(): Promise<void> {
  for (let turn = 0; turn < 5; turn += 1) await Promise.resolve();
  flush();
}

/** Join up to the point where the join frame is sent and an answer is awaited. */
async function sendJoin(rtc: ReturnType<typeof useRtc>): Promise<FakeTrack[]> {
  const joining = rtc.joinCall();
  flush();
  const { stream, tracks } = fakeStream();
  harness.resolveMedia?.(stream);
  await joining;
  flush();
  expect(joinFrames()).toHaveLength(1);
  return tracks;
}

/** Join and apply the SFU's answer. */
async function connect(rtc: ReturnType<typeof useRtc>): Promise<FakeTrack[]> {
  const tracks = await sendJoin(rtc);
  harness.emit?.({ type: "rtc", kind: "answer", sdp: "v=0" });
  await settle();
  expect(rtc.callState()).toBe("in_call");
  return tracks;
}

function expectReleased(rtc: ReturnType<typeof useRtc>, tracks: FakeTrack[]): void {
  expect(rtc.callState()).toBe("idle");
  expect(rtc.localStream()).toBeNull();
  for (const track of tracks) expect(track.stop).toHaveBeenCalled();
  expect(harness.peers.at(-1)?.close).toHaveBeenCalled();
}

beforeEach(() => {
  harness.frames = [];
  harness.peers = [];
  harness.remoteDescriptions = [];
  harness.resolveMedia = null;
  harness.deferOffer = false;
  harness.rejectAnswer = false;
  harness.refuseAnswerFrames = false;
  harness.setConnectionState?.("open");
  flush();
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("call join race", () => {
  it("releases devices and never joins when Leave wins the camera prompt", async () => {
    const rtc = renderRtc();
    // Solid 2 applies signal writes at flush; a real click is a later task.
    const joining = rtc.joinCall();
    flush();
    expect(rtc.callState()).toBe("joining");
    rtc.leaveCall();
    flush();
    expect(rtc.callState()).toBe("idle");

    const { stream, tracks } = fakeStream();
    harness.resolveMedia?.(stream);
    await joining;
    flush();

    for (const track of tracks) expect(track.stop).toHaveBeenCalled();
    expect(harness.peers).toHaveLength(0);
    expect(joinFrames()).toHaveLength(0);
    expect(rtc.localStream()).toBeNull();
    expect(rtc.callState()).toBe("idle");
  });

  it("abandons the offer when the socket drops mid-join", async () => {
    harness.deferOffer = true;
    const rtc = renderRtc();
    const joining = rtc.joinCall();
    flush();
    const { stream, tracks } = fakeStream();
    harness.resolveMedia?.(stream);
    await vi.waitFor(() => expect(harness.peers).toHaveLength(1));
    flush();

    harness.setConnectionState?.("closed");
    flush();
    expect(rtc.callState()).toBe("idle");

    harness.peers[0]?.resolveOffer?.();
    await joining;
    flush();

    expect(harness.peers[0]?.close).toHaveBeenCalled();
    for (const track of tracks) expect(track.stop).toHaveBeenCalled();
    expect(joinFrames()).toHaveLength(0);
    expect(rtc.localStream()).toBeNull();
  });

  it("still joins when nothing interrupts the attempt", async () => {
    const rtc = renderRtc();
    const tracks = await sendJoin(rtc);

    expect(rtc.callState()).toBe("joining");
    for (const track of tracks) expect(track.stop).not.toHaveBeenCalled();
    rtc.leaveCall();
    flush();
    for (const track of tracks) expect(track.stop).toHaveBeenCalled();
  });
});

describe("call lifecycle", () => {
  it("enters the call when the SFU answers and leaves on request", async () => {
    const rtc = renderRtc();
    const tracks = await connect(rtc);
    expect(rtc.localStream()).not.toBeNull();
    expect(rtc.callError()).toBeNull();

    rtc.leaveCall();
    flush();
    expectReleased(rtc, tracks);
    expect(leaveFrames()).toHaveLength(1);
    expect(rtc.callError()).toBeNull();
  });

  it("ends the call and tells the SFU when the peer connection fails", async () => {
    const rtc = renderRtc();
    const tracks = await connect(rtc);

    harness.peers[0]?.setConnectionState("failed");
    flush();

    expectReleased(rtc, tracks);
    expect(leaveFrames()).toHaveLength(1);
    expect(rtc.callError()).not.toBeNull();
  });

  it("gives up a join the SFU never answers", async () => {
    vi.useFakeTimers();
    const rtc = renderRtc();
    const tracks = await sendJoin(rtc);

    vi.advanceTimersByTime(14_000);
    flush();
    expect(rtc.callState()).toBe("joining");

    vi.advanceTimersByTime(1_000);
    flush();
    expectReleased(rtc, tracks);
    expect(leaveFrames()).toHaveLength(1);
    expect(rtc.callError()).not.toBeNull();
  });

  it("does not time out a call that connected", async () => {
    vi.useFakeTimers();
    const rtc = renderRtc();
    await connect(rtc);

    vi.advanceTimersByTime(60_000);
    flush();
    expect(rtc.callState()).toBe("in_call");
  });

  it("ends the join when the SFU's answer cannot be applied", async () => {
    harness.rejectAnswer = true;
    const errors = vi.spyOn(console, "error").mockImplementation(() => undefined);
    const rtc = renderRtc();
    const tracks = await sendJoin(rtc);

    harness.emit?.({ type: "rtc", kind: "answer", sdp: "v=0" });
    await settle();

    expectReleased(rtc, tracks);
    expect(rtc.callError()).not.toBeNull();
    errors.mockRestore();
  });

  it("ends the call when the SFU reports that it dropped the peer", async () => {
    const rtc = renderRtc();
    const tracks = await connect(rtc);

    harness.emit?.({
      type: "rtc",
      kind: "error",
      code: "peer_dropped",
      message: "The call connection was lost.",
    });
    await settle();

    expectReleased(rtc, tracks);
    // Leave closes the participant record the SFU kept open.
    expect(leaveFrames()).toHaveLength(1);
    expect(rtc.callError()).toBe("The call connection was lost.");
  });

  it("ends the join when the same identity is already in the call elsewhere", async () => {
    const rtc = renderRtc();
    const tracks = await sendJoin(rtc);

    harness.emit?.({
      type: "rtc",
      kind: "error",
      code: "already_in_call",
      message: "You are already in this call from another tab or device.",
    });
    await settle();

    expectReleased(rtc, tracks);
    expect(rtc.callError()).toBe("You are already in this call from another tab or device.");
  });

  it("answers an SFU offer and stays in the call", async () => {
    const rtc = renderRtc();
    await connect(rtc);

    harness.emit?.({ type: "rtc", kind: "offer", sdp: "v=0" });
    await settle();

    expect(framesOfKind("answer")).toHaveLength(1);
    expect(rtc.callState()).toBe("in_call");
  });

  it("ends the call when its answer to an SFU offer cannot be sent", async () => {
    harness.refuseAnswerFrames = true;
    const rtc = renderRtc();
    const tracks = await connect(rtc);

    harness.emit?.({ type: "rtc", kind: "offer", sdp: "v=0" });
    await settle();

    expectReleased(rtc, tracks);
    expect(rtc.callError()).not.toBeNull();
  });

  it("keeps the call on an error that is not fatal", async () => {
    const rtc = renderRtc();
    await connect(rtc);

    harness.emit?.({
      type: "rtc",
      kind: "error",
      code: "account_deleted",
      message: "This account can no longer use live chat calls.",
    });
    await settle();

    expect(rtc.callState()).toBe("in_call");
    expect(rtc.callError()).toBe("This account can no longer use live chat calls.");
  });

  it("ignores an error about a call that already ended", async () => {
    const rtc = renderRtc();
    await connect(rtc);
    harness.peers[0]?.setConnectionState("failed");
    flush();
    const shown = rtc.callError();

    harness.emit?.({
      type: "rtc",
      kind: "error",
      code: "peer_dropped",
      message: "The call connection was lost.",
    });
    await settle();

    expect(rtc.callState()).toBe("idle");
    expect(rtc.callError()).toBe(shown);
    expect(leaveFrames()).toHaveLength(1);
  });
});

describe("call roster", () => {
  const self = userActor("self");
  const others = [userActor("a"), userActor("b")];

  it("shows a call this client is not in", async () => {
    const rtc = renderRtc();
    harness.emit?.({ type: "rtc", kind: "roster", participants: others.map(inCall) });
    await settle();

    expect(rtc.callState()).toBe("idle");
    expect(rtc.participantCount()).toBe(2);
  });

  it("keeps counting the people still in the call after leaving it", async () => {
    const rtc = renderRtc();
    harness.emit?.({ type: "hello", actor: self, recent_messages: [], connected_count: 3 });
    harness.emit?.({ type: "rtc", kind: "roster", participants: others.map(inCall) });
    await connect(rtc);
    harness.emit?.(peerState(self, "joined"));
    await settle();
    expect(rtc.participantCount()).toBe(3);

    rtc.leaveCall();
    flush();
    // Only the server's Left for this client changes the count.
    expect(rtc.participantCount()).toBe(3);
    harness.emit?.(peerState(self, "left"));
    await settle();
    expect(rtc.callState()).toBe("idle");
    expect(rtc.participantCount()).toBe(2);
  });

  it("keeps a participant's position when their state changes", async () => {
    const rtc = renderRtc();
    harness.emit?.({ type: "rtc", kind: "roster", participants: others.map(inCall) });
    const [first, second] = others;
    if (!first || !second) throw new Error("Two participants are required");
    harness.emit?.({
      type: "rtc",
      kind: "peer_state",
      actor: first,
      phase: "joined",
      mic_on: false,
      cam_on: true,
    });
    await settle();

    const tiles = rtc.remoteTiles();
    expect(tiles.map((tile) => tile.streamId)).toEqual(["user:a", "user:b"]);
    expect(tiles[0]?.participant.mic_on).toBe(false);

    // Someone new goes to the end.
    harness.emit?.(peerState(userActor("c"), "joined"));
    await settle();
    expect(rtc.remoteTiles().map((tile) => tile.streamId)).toEqual([
      "user:a",
      "user:b",
      "user:c",
    ]);
  });

  it("forgets the roster when the socket closes, in a call or not", async () => {
    const rtc = renderRtc();
    harness.emit?.({ type: "rtc", kind: "roster", participants: others.map(inCall) });
    await settle();
    expect(rtc.participantCount()).toBe(2);

    harness.setConnectionState?.("closed");
    flush();
    expect(rtc.participantCount()).toBe(0);
  });

  it("replaces the roster with the one a new connection sends", async () => {
    const rtc = renderRtc();
    harness.emit?.({ type: "rtc", kind: "roster", participants: others.map(inCall) });
    await settle();
    // A participant left while this client was not listening.
    harness.emit?.({ type: "rtc", kind: "roster", participants: [] });
    await settle();
    expect(rtc.participantCount()).toBe(0);
  });
});

describe("call panel ownership", () => {
  /** The provider with the call panel behind a switch, as a route change removes it. */
  function renderWithPanel(): {
    rtc: ReturnType<typeof useRtc>;
    removePanel: () => void;
  } {
    let context: ReturnType<typeof useRtc> | undefined;
    const [shown, setShown] = createSignal(true);
    const Probe = () => {
      context = useRtc();
      return null;
    };
    render(() => (
      <RtcProvider>
        <Probe />
        <Show when={shown()}>
          <CallPanel />
        </Show>
      </RtcProvider>
    ));
    if (!context) throw new Error("RTC context was not provided");
    return {
      rtc: context,
      removePanel: () => {
        setShown(false);
        flush();
      },
    };
  }

  it("leaves the call when the panel that controls it goes away", async () => {
    const { rtc, removePanel } = renderWithPanel();
    const tracks = await connect(rtc);

    removePanel();

    expectReleased(rtc, tracks);
    expect(leaveFrames()).toHaveLength(1);
  });

  it("sends nothing when the panel goes away outside a call", () => {
    const { rtc, removePanel } = renderWithPanel();

    removePanel();

    expect(rtc.callState()).toBe("idle");
    expect(harness.frames).toHaveLength(0);
  });
});

describe("replies to an earlier join", () => {
  /**
   * Lets the first join time out, then starts a second one up to its camera.
   * The pending join is wrapped: an async function would wait for a returned promise.
   */
  async function retryAfterTimeout(
    rtc: ReturnType<typeof useRtc>,
  ): Promise<{ retry: Promise<void> }> {
    await sendJoin(rtc);
    vi.advanceTimersByTime(15_000);
    flush();
    expect(rtc.callState()).toBe("idle");
    const retry = rtc.joinCall();
    flush();
    harness.resolveMedia?.(fakeStream().stream);
    await settle();
    return { retry };
  }

  it("waits for a timed-out join's late answer and never applies it", async () => {
    vi.useFakeTimers();
    const rtc = renderRtc();
    const { retry } = await retryAfterTimeout(rtc);
    // The server still owes the first join a reply, so the second waits.
    expect(joinFrames()).toHaveLength(1);
    expect(rtc.callState()).toBe("joining");

    harness.emit?.({ type: "rtc", kind: "answer", sdp: "first" });
    await retry;
    flush();
    expect(joinFrames()).toHaveLength(2);
    expect(rtc.callState()).toBe("joining");

    harness.emit?.({ type: "rtc", kind: "answer", sdp: "second" });
    await settle();
    expect(rtc.callState()).toBe("in_call");
    expect(harness.remoteDescriptions).toEqual([{ peer: 1, type: "answer", sdp: "second" }]);
  });

  it("does not end the next attempt with a timed-out join's late refusal", async () => {
    vi.useFakeTimers();
    const rtc = renderRtc();
    const { retry } = await retryAfterTimeout(rtc);

    harness.emit?.({
      type: "rtc",
      kind: "error",
      code: "persist_failed",
      message: "Call could not be started.",
    });
    await retry;
    flush();
    expect(joinFrames()).toHaveLength(2);
    expect(rtc.callState()).toBe("joining");
    expect(rtc.callError()).toBeNull();

    harness.emit?.({ type: "rtc", kind: "answer", sdp: "second" });
    await settle();
    expect(rtc.callState()).toBe("in_call");
  });

  it("sends the next join once the earlier reply is overdue", async () => {
    vi.useFakeTimers();
    const rtc = renderRtc();
    const { retry } = await retryAfterTimeout(rtc);
    expect(joinFrames()).toHaveLength(1);

    // A join the rate limit dropped is never answered.
    vi.advanceTimersByTime(15_000);
    await retry;
    flush();
    expect(joinFrames()).toHaveLength(2);
  });

  it("drops an answer that arrives before this attempt sent its join", async () => {
    harness.deferOffer = true;
    const rtc = renderRtc();
    const joining = rtc.joinCall();
    flush();
    harness.resolveMedia?.(fakeStream().stream);
    await vi.waitFor(() => expect(harness.peers).toHaveLength(1));
    flush();

    harness.emit?.({ type: "rtc", kind: "answer", sdp: "stray" });
    await settle();
    expect(rtc.callState()).toBe("joining");
    expect(harness.remoteDescriptions).toEqual([]);

    harness.peers[0]?.resolveOffer?.();
    await joining;
    flush();
    expect(joinFrames()).toHaveLength(1);
  });
});
