import {
  type Accessor,
  type ParentComponent,
  createContext,
  createEffect,
  createMemo,
  createSignal,
  onCleanup,
  untrack,
  useContext,
} from "solid-js";
import type { RtcClientSignal } from "../dtos/requests/live_chat";
import type {
  ChatActor,
  RtcParticipant,
  RtcServerSignal,
} from "../dtos/responses/live_chat";
import {
  actorStreamId,
  applyCodecPreferences,
  createPeerConnection,
  encodeRtcClientFrame,
  iceCandidateToSignal,
  requestUserMedia,
  signalToIceInit,
} from "../services/rtc";
import { useLiveChatSocket } from "./live_chat_socket";
import { t } from "./i18n";

export type CallState = "idle" | "joining" | "in_call";

export interface RemoteTile {
  streamId: string;
  participant: RtcParticipant;
  stream: MediaStream | null;
}

interface RtcContextValue {
  callState: Accessor<CallState>;
  callError: Accessor<string | null>;
  localStream: Accessor<MediaStream | null>;
  micOn: Accessor<boolean>;
  camOn: Accessor<boolean>;
  selfActor: Accessor<ChatActor | null>;
  remoteTiles: Accessor<RemoteTile[]>;
  participantCount: Accessor<number>;
  joinCall: () => Promise<void>;
  leaveCall: () => void;
  toggleMic: () => void;
  toggleCamera: () => void;
}

/**
 * Where the local call stands. The peer connection, the local media, and the
 * join deadline exist exactly while a phase carries them, so they cannot
 * disagree with the state the interface shows, and leaving a phase is the one
 * place that releases them.
 */
type CallPhase =
  | { kind: "idle" }
  // Waiting for the camera and microphone. Not timed: the permission prompt
  // is the user's to answer.
  | { kind: "acquiring"; attempt: number }
  // Building and sending the offer, then waiting for the SFU's answer.
  | {
      kind: "negotiating";
      attempt: number;
      peer: RTCPeerConnection;
      stream: MediaStream;
      deadline: number;
    }
  | { kind: "connected"; peer: RTCPeerConnection; stream: MediaStream };

const RtcContext = createContext<RtcContextValue>();

// Longest a join may wait between asking for the offer and applying the SFU's
// answer. Nothing else ends that wait when the join frame was dropped by the
// server's rate limit or its answer was lost.
const NEGOTIATION_TIMEOUT_MS = 15_000;

// Longest a new join waits for the server's reply to an earlier join on this
// socket. A join the rate limit dropped gets no reply at all.
const EARLIER_JOIN_REPLY_TIMEOUT_MS = 15_000;

// Error codes the server sends in reply to a join, in place of an answer.
const JOIN_REPLY_ERROR_CODES = new Set([
  "rtc_disabled",
  "rtc_unavailable",
  "room_full",
  "sdp_failed",
  "persist_failed",
  "banned",
  "duplicate_join",
  "already_in_call",
  "account_deleted",
  // The answer itself did not fit a signaling frame.
  "sdp_too_large",
]);

// Error codes that end the local call.
const FATAL_RTC_ERROR_CODES = new Set([
  "rtc_disabled",
  "rtc_unavailable",
  "room_full",
  "sdp_failed",
  "persist_failed",
  "banned",
  // The SFU dropped this connection's peer: its media failed or it stopped
  // reading signals.
  "peer_dropped",
  // The server already holds a call for this connection.
  "duplicate_join",
  // Another connection with the same identity is in the call: a second tab of
  // one account, or another guest behind the same address.
  "already_in_call",
  // The SFU could not fit an offer or answer into a signaling frame.
  "sdp_too_large",
]);

function callStateOf(phase: CallPhase): CallState {
  switch (phase.kind) {
    case "idle":
      return "idle";
    case "acquiring":
    case "negotiating":
      return "joining";
    case "connected":
      return "in_call";
  }
}

function streamIdOf(actor: ChatActor): string {
  return actorStreamId(actor.actor_key);
}

function stopTracks(stream: MediaStream): void {
  for (const track of stream.getTracks()) track.stop();
}

function closePeer(peer: RTCPeerConnection): void {
  peer.onicecandidate = null;
  peer.ontrack = null;
  peer.onconnectionstatechange = null;
  peer.close();
}

/**
 * Owns the WebRTC peer connection and call state. Signaling rides the shared
 * live-chat socket. Perfect-negotiation-lite: the client offers once on join
 * and only answers SFU offers thereafter.
 */
export const RtcProvider: ParentComponent = (props) => {
  const socket = useLiveChatSocket();

  // A join reads the phase straight after every await, and Solid applies
  // signal writes at flush, so the plain variable is the source of truth and
  // the signal mirrors it for rendering.
  let phase: CallPhase = { kind: "idle" };
  // Numbers each join so a stale attempt recognizes that it was replaced.
  let attempts = 0;
  // The attempt whose join the server has not replied to yet. The server reads
  // one socket's signals in order and replies to every join it receives with
  // one answer or one error, so the next such reply belongs to this attempt,
  // even after the attempt ended. A join sent after a timeout would otherwise
  // be handed the late reply to the one before it.
  let unanswered: number | null = null;
  // Joins waiting for that reply before they send their own.
  const replyWaiters = new Set<() => void>();
  const [phaseView, setPhaseView] = createSignal<CallPhase>(phase);
  const [callError, setCallError] = createSignal<string | null>(null);
  const [micOn, setMicOn] = createSignal(true);
  const [camOn, setCamOn] = createSignal(true);
  const [selfActor, setSelfActor] = createSignal<ChatActor | null>(null);
  const [roster, setRoster] = createSignal<RtcParticipant[]>([]);
  const [remoteStreams, setRemoteStreams] = createSignal<
    Record<string, MediaStream>
  >({});

  const callState = createMemo(() => callStateOf(phaseView()));
  const localStream = createMemo(() => {
    const current = phaseView();
    return current.kind === "negotiating" || current.kind === "connected"
      ? current.stream
      : null;
  });

  // Read through a call: TypeScript would otherwise keep a narrowing of
  // `phase` across awaits and calls that replace it.
  const currentPhase = (): CallPhase => phase;

  const transition = (next: CallPhase) => {
    phase = next;
    setPhaseView(next);
  };

  const activePeer = (): RTCPeerConnection | null => {
    const current = currentPhase();
    return current.kind === "negotiating" || current.kind === "connected"
      ? current.peer
      : null;
  };

  const activeStream = (): MediaStream | null => {
    const current = currentPhase();
    return current.kind === "negotiating" || current.kind === "connected"
      ? current.stream
      : null;
  };

  const remoteTiles = createMemo<RemoteTile[]>(() => {
    const self = selfActor();
    const selfId = self ? streamIdOf(self) : null;
    const streams = remoteStreams();
    return roster()
      .filter((participant) => streamIdOf(participant.actor) !== selfId)
      .map((participant) => {
        const streamId = streamIdOf(participant.actor);
        return { streamId, participant, stream: streams[streamId] ?? null };
      });
  });

  const participantCount = createMemo(() => roster().length);

  /** Marks the outstanding join as replied to and releases waiting joins. */
  const settleJoin = () => {
    unanswered = null;
    for (const wake of [...replyWaiters]) wake();
  };

  /**
   * Resolves once no earlier join awaits its reply, or after
   * EARLIER_JOIN_REPLY_TIMEOUT_MS, when that join is taken as dropped.
   */
  const earlierJoinReplied = (): Promise<void> => {
    const awaited = unanswered;
    if (awaited === null) return Promise.resolve();
    return new Promise((resolve) => {
      const wake = () => {
        window.clearTimeout(timer);
        replyWaiters.delete(wake);
        resolve();
      };
      const timer = window.setTimeout(() => {
        if (unanswered === awaited) unanswered = null;
        wake();
      }, EARLIER_JOIN_REPLY_TIMEOUT_MS);
      replyWaiters.add(wake);
    });
  };

  /**
   * Takes the reply to the outstanding join and says whether it belongs to the
   * attempt still negotiating. A reply to an attempt that already ended is
   * consumed here and must not touch the current one.
   */
  const takeJoinReply = (): boolean => {
    const answered = unanswered;
    if (answered === null) return false;
    settleJoin();
    const current = currentPhase();
    return current.kind === "negotiating" && current.attempt === answered;
  };

  const sendRtc = (signal: RtcClientSignal): boolean => {
    if (socket.isBinary()) {
      return socket.send(encodeRtcClientFrame(signal));
    }
    return socket.send(JSON.stringify({ type: "rtc", ...signal }));
  };

  /**
   * Stops the deadline, tells the SFU, closes the peer, and releases the
   * camera and microphone. Returns false when there was no call to leave.
   *
   * The SFU is told whenever a join may have reached it, including when the
   * call ended on a failure. Leave is idempotent there, and it is what closes
   * the participant record of a peer the SFU dropped while the socket stayed
   * open. `notifyServer` is false only when there is nobody to tell.
   *
   * It writes no signal, so the provider's own teardown can call it: Solid
   * refuses writes from a component's `onCleanup`, and nothing reads the
   * interface state of a provider that is going away.
   */
  const release = (notifyServer: boolean): boolean => {
    const ending = currentPhase();
    if (ending.kind === "idle") return false;
    if (ending.kind === "negotiating") window.clearTimeout(ending.deadline);
    if (ending.kind === "negotiating" || ending.kind === "connected") {
      if (notifyServer) sendRtc({ kind: "leave" });
      closePeer(ending.peer);
      stopTracks(ending.stream);
    }
    // A join still waiting for the camera compares its attempt with this
    // phase and stops the tracks it receives.
    phase = { kind: "idle" };
    return true;
  };

  /**
   * The only way back to idle while the provider lives: release the call,
   * then show the idle state. `error` is what the interface shows
   * afterwards; null clears it.
   */
  const end = (error: string | null, notifyServer = true) => {
    if (!release(notifyServer)) return;
    transition({ kind: "idle" });
    // The roster is not cleared: it describes the room, which other people
    // may still be in, and the server keeps it current on every connection.
    setRemoteStreams({});
    setMicOn(true);
    setCamOn(true);
    setCallError(error);
  };

  const upsertParticipant = (participant: RtcParticipant) => {
    const key = streamIdOf(participant.actor);
    setRoster((prev) => {
      // Replace in place: re-appending an updated entry would move someone
      // who only toggled the microphone to the end of the grid.
      const index = prev.findIndex((item) => streamIdOf(item.actor) === key);
      if (index === -1) return [...prev, participant];
      const next = [...prev];
      next[index] = participant;
      return next;
    });
  };

  const removeParticipant = (actor: ChatActor) => {
    const key = streamIdOf(actor);
    setRoster((prev) => prev.filter((item) => streamIdOf(item.actor) !== key));
    setRemoteStreams((prev) => {
      if (!(key in prev)) return prev;
      const next = { ...prev };
      delete next[key];
      return next;
    });
  };

  const applyAnswer = async (sdp: string) => {
    const negotiating = currentPhase();
    if (negotiating.kind !== "negotiating") return;
    try {
      await negotiating.peer.setRemoteDescription({ type: "answer", sdp });
    } catch (err) {
      console.error("Failed to apply SFU answer:", err);
      // Without the answer no media can flow, so the join is over.
      if (currentPhase() === negotiating) end(t("call.start_failed"));
      return;
    }
    // Leave, a socket drop, or the deadline may have ended the join meanwhile.
    if (currentPhase() !== negotiating) return;
    window.clearTimeout(negotiating.deadline);
    transition({
      kind: "connected",
      peer: negotiating.peer,
      stream: negotiating.stream,
    });
  };

  const answerOffer = async (sdp: string) => {
    const peer = activePeer();
    if (!peer) return;
    let answer: RTCSessionDescriptionInit;
    try {
      await peer.setRemoteDescription({ type: "offer", sdp });
      answer = await peer.createAnswer();
      await peer.setLocalDescription(answer);
    } catch (err) {
      console.error("Failed to answer SFU renegotiation offer:", err);
      return;
    }
    if (activePeer() !== peer) return;
    let sent = false;
    try {
      sent = sendRtc({ kind: "answer", sdp: answer.sdp ?? "" });
    } catch (err) {
      // The binary encoder refuses an answer that does not fit a frame.
      console.error("Failed to send the answer to an SFU offer:", err);
    }
    // An answer that cannot be sent stalls negotiation for good: the SFU
    // would re-offer and get the same answer. End the call instead.
    if (!sent) end(t("call.connection_failed"));
  };

  const handleRtcSignal = async (signal: RtcServerSignal) => {
    switch (signal.kind) {
      case "answer":
        // The server answers only joins. An answer with no join outstanding,
        // or for an attempt that ended, carries another peer's parameters.
        if (takeJoinReply()) await applyAnswer(signal.sdp);
        break;
      case "offer":
        await answerOffer(signal.sdp);
        break;
      case "ice": {
        const peer = activePeer();
        if (!peer) return;
        try {
          await peer.addIceCandidate(signalToIceInit(signal));
        } catch (err) {
          console.error("Failed to add remote ICE candidate:", err);
        }
        break;
      }
      case "peer_state":
        if (signal.phase === "left") {
          removeParticipant(signal.actor);
        } else {
          upsertParticipant({
            actor: signal.actor,
            mic_on: signal.mic_on,
            cam_on: signal.cam_on,
          });
        }
        break;
      case "roster":
        setRoster(signal.participants);
        break;
      case "error":
        // A refused join from an attempt that already ended must neither end
        // a newer attempt nor replace the reason already shown.
        if (
          unanswered !== null &&
          JOIN_REPLY_ERROR_CODES.has(signal.code) &&
          !takeJoinReply()
        ) {
          return;
        }
        // The server only reports errors about a join it received. One that
        // arrives in any other phase is about a call this client already
        // ended, and must neither end a newer attempt nor replace the reason
        // already shown.
        if (!activePeer()) return;
        if (FATAL_RTC_ERROR_CODES.has(signal.code)) {
          end(signal.message);
        } else {
          setCallError(signal.message);
        }
        break;
    }
  };

  const joinCall = async () => {
    if (currentPhase().kind !== "idle") return;
    attempts += 1;
    const attempt = attempts;
    // False once Leave, a socket drop, a fatal error, or the deadline moved
    // the call on: the attempt must then not publish media or touch state.
    const stillIn = (kind: "acquiring" | "negotiating") => {
      const current = currentPhase();
      return current.kind === kind && current.attempt === attempt;
    };
    setCallError(null);
    transition({ kind: "acquiring", attempt });

    let stream: MediaStream;
    try {
      stream = await requestUserMedia();
    } catch (err) {
      if (!stillIn("acquiring")) return;
      console.error("getUserMedia failed:", err);
      end(t("call.permission_denied"));
      return;
    }
    // An earlier join on this socket that ended before its reply arrived
    // still gets one; the new join is sent only after it, so that reply is
    // not mistaken for this attempt's.
    await earlierJoinReplied();
    if (!stillIn("acquiring")) {
      // The camera prompt resolved after Leave or a reset; release the devices.
      stopTracks(stream);
      return;
    }
    setMicOn(true);
    setCamOn(true);

    const peer = createPeerConnection();
    peer.onicecandidate = (event) => {
      if (event.candidate) {
        sendRtc(iceCandidateToSignal(event.candidate));
      }
    };
    peer.ontrack = (event) => {
      const remote = event.streams[0];
      if (!remote) return;
      setRemoteStreams((prev) => ({ ...prev, [remote.id]: remote }));
    };
    peer.onconnectionstatechange = () => {
      // Terminal: the protocol has no ICE restart, and the SFU tears its side
      // down when it sees the same failure. Keeping the call would leave the
      // camera on and the interface claiming a call that carries nothing.
      if (peer.connectionState === "failed" && activePeer() === peer) {
        end(t("call.connection_failed"));
      }
    };

    for (const track of stream.getTracks()) {
      peer.addTrack(track, stream);
    }
    applyCodecPreferences(peer);

    // From here the phase owns the peer and the stream, so `end` releases
    // both whatever interrupts the attempt. The deadline starts only now: the
    // permission prompt above is not part of it.
    const deadline = window.setTimeout(() => {
      if (stillIn("negotiating")) end(t("call.start_failed"));
    }, NEGOTIATION_TIMEOUT_MS);
    transition({ kind: "negotiating", attempt, peer, stream, deadline });

    try {
      const offer = await peer.createOffer();
      if (!stillIn("negotiating")) return;
      await peer.setLocalDescription(offer);
      if (!stillIn("negotiating")) return;
      const sent = sendRtc({
        kind: "join",
        sdp: offer.sdp ?? "",
        want_audio: true,
        want_video: true,
      });
      // Nothing reached the server, so there is nothing to tell it.
      if (!sent) {
        end(t("call.not_connected"), false);
        return;
      }
      unanswered = attempt;
    } catch (err) {
      if (!stillIn("negotiating")) return;
      console.error("Failed to create call offer:", err);
      end(t("call.start_failed"), false);
    }
  };

  const leaveCall = () => end(null);

  const toggleMic = () => {
    const stream = activeStream();
    if (!stream) return;
    const next = !micOn();
    for (const track of stream.getAudioTracks()) track.enabled = next;
    setMicOn(next);
    sendRtc({ kind: "media_state", mic_on: next, cam_on: camOn() });
  };

  const toggleCamera = () => {
    const stream = activeStream();
    if (!stream) return;
    const next = !camOn();
    for (const track of stream.getVideoTracks()) track.enabled = next;
    setCamOn(next);
    sendRtc({ kind: "media_state", mic_on: micOn(), cam_on: next });
  };

  const dispose = socket.onEvent((event) =>
    untrack(() => {
      if (event.type === "hello") {
        setSelfActor(event.actor);
        return;
      }
      if (event.type === "rtc") void handleRtcSignal(event);
    }),
  );
  onCleanup(dispose);

  createEffect(
    () => socket.connectionState(),
    (state) => {
      if (state !== "closed" && state !== "error") return;
      // Replies to joins on the old socket will never arrive.
      settleJoin();
      // A dropped socket took the SFU peer with it, and there is nobody to tell.
      end(null, false);
      // Without a socket the roster can no longer follow the room. The next
      // connection starts from the roster the server sends after its hello.
      setRoster([]);
    },
  );

  // Both steps write no signal, which Solid refuses from a component's cleanup:
  // settleJoin wakes any join still waiting for an earlier reply so it can see
  // the call is gone, and release ends the call itself.
  onCleanup(() => {
    settleJoin();
    release(true);
  });

  const value: RtcContextValue = {
    callState,
    callError,
    localStream,
    micOn,
    camOn,
    selfActor,
    remoteTiles,
    participantCount,
    joinCall,
    leaveCall,
    toggleMic,
    toggleCamera,
  };

  return <RtcContext value={value}>{props.children}</RtcContext>;
};

export function useRtc(): RtcContextValue {
  // Throws ContextNotFoundError when used outside RtcProvider.
  return useContext(RtcContext);
}
