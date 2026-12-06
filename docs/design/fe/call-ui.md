# Live Chat RTC: call UI and state

The call feature reuses the existing live-chat WebSocket for signaling and adds a WebRTC peer connection plus a video grid to the chat panel.

## Shared socket
`LiveChatPanel` previously owned the WebSocket locally. The connection is lifted into a `LiveChatSocketContext` that owns the single `/ws/live-chat` socket, exposes `send(frame)` and a subscribe API, and is consumed by both `LiveChatPanel` (chat) and `RtcContext` (calls). One socket carries both chat and signaling frames; the binary protocol distinguishes them by opcode.

## RtcContext (`src/state/rtc.tsx`)
Global SolidJS context owning call state: the call phase, a map of remote streams keyed by actor key, the roster, and the local mic/camera flags. Actions: `joinCall()`, `leaveCall()`, `toggleMic()`, `toggleCamera()`.

The local call is one value, the call phase, and the `RTCPeerConnection`, the local `MediaStream` from `getUserMedia` (audio + video), and the join deadline exist only inside the phase that uses them:

| Phase | Holds | Shown as | Leaves when |
| --- | --- | --- | --- |
| idle | nothing | Join call | the user joins |
| acquiring | the attempt number | Joining | the camera prompt is answered, or Leave |
| negotiating | peer connection, local stream, 15-second deadline | Joining | the SFU's answer is applied, or anything in the list below |
| connected | peer connection, local stream | in call | anything in the list below |

One function returns to idle. It stops the deadline, sends Leave when a join may have reached the SFU, closes the peer connection, stops the local tracks, and sets or clears the error line. It runs on Leave, on a fatal signaling error (see the error list in the [SFU design](../../architecture/be/rtc-sfu.md)), when the socket closes, when the peer connection reports `failed` (the protocol has no ICE restart), when the SFU's answer cannot be applied, and when the deadline passes without an answer. The camera prompt is not timed. A signaling error that arrives while no peer connection exists is about a call that already ended and is ignored.

The server reads one socket's signals in order and replies to every join it receives with exactly one answer or one refusal, so the provider remembers the attempt whose join has no reply yet. A reply that arrives after its attempt ended, because the deadline passed or the user left, is consumed without touching the current call, and a new join on the same socket is sent only after that reply, or after 15 seconds when the rate limit dropped the old join and no reply will come. Otherwise a retry after a slow server could be handed the late answer or refusal of the attempt before it; the binary protocol carries no attempt number to tell them apart.

The phase lives in a plain variable mirrored into a signal: a join checks the phase after every await, and Solid 2 applies signal writes at flush, so the signal alone could not be read back.

Negotiation is perfect-negotiation-lite: the client offers once on join; afterward it only answers SFU offers. ICE candidates are trickled both ways. Remote tracks are routed to the right tile via `event.streams[0].id` (the SFU sets `stream_id` to the publisher's actor key). Mute and camera toggles flip `track.enabled` locally and send a MediaState signal; they do not renegotiate.

## Services
- `src/services/rtc.ts`: builds the `RTCPeerConnection`, orders codec preferences (AV1 > H265 > VP9 > VP8, Opus for audio) via `setCodecPreferences` where supported, requests media with sane constraints, and serializes/parses ICE candidates to the signal shapes.
- `src/services/live_chat_binary.ts`: extended with the RTC opcodes, encoders, and decoders, kept symmetric with the Rust codec.

## Components (`src/components/call/`)
- `CallPanel`: the video grid plus control bar, rendered above the message list in `LiveChatPanel` "full" mode when a call is active; a compact "call active (N)" pill otherwise. Remote tiles are keyed by the participant's stream id and the roster updates entries in place, so a mute, a join, or a leave neither remounts anyone else's `<video>` (which would interrupt their audio and video) nor moves a tile.
- `VideoTile`: one participant; a `<video>` bound to the remote `MediaStream`, falling back to the `UserBadge` profile picture when the camera is off, with mic-muted and speaking indicators.
- `CallControls`: join/leave, mute, camera toggle.

## Call ownership
A call belongs to the full chat panel on `/live-chat`. `CallPanel` holds the only call controls and the only media elements, so it ends the call when it unmounts: leaving the page sends Leave, closes the peer connection, and releases the camera and microphone. `RtcProvider` stays at the application shell so that the compact panel on other pages can show how many people are in the call, but a call never continues there. Before this rule the outcome depended on the destination: a page with a chat panel kept the socket, and with it a call that had no controls and no remote audio, while any other page dropped the call 400 ms later when the socket's grace period ran out.

Keeping a call alive across pages would need the provider to hold its own socket lease from join to the end of the call, and the shell to render persistent controls and audio.

## Styling
All call styles live in `src/styles/pageStyles.ts` (the project's single style source, Tailwind semantic strings), consistent with the rest of the app.

## DTOs and tests
RTC signal shapes for the JSON fallback live under `src/dtos/requests|responses/live_chat/rtc.ts`. Vitest covers the new binary opcode roundtrips (extending `src/__tests__/live_chat_binary.test.ts`) and the codec-preference ordering.

See `docs/architecture/be/rtc-sfu.md` for the wire protocol.
