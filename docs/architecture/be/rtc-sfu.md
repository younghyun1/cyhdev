# Live Chat RTC: in-process SFU design

The audio/video layer is a Selective Forwarding Unit running inside the Axum binary on top of `rtc`/`webrtc` 0.21. Each browser holds one `RTCPeerConnection` to the SFU: it publishes its microphone and camera and subscribes to every other participant's tracks. Media uses DTLS-SRTP between each browser and the SFU; the SFU decrypts and re-encrypts transport packets while forwarding encoded media without transcoding.

Runtime ownership follows the backend feature boundary: persistence-independent signaling values live in `features/live_chat/domain/rtc.rs`; JSON signal serialization and the binary codec live in `features/live_chat/api`; the bounded chat cache and WebRTC engine, peer, publication, room, and coordinator live in `features/live_chat/service`.

## Topology
One room (`room_key = "main"` today; the registry is keyed by `room_key` to allow more). A room is an `RtcRoom` holding a registry of `RtcPeer` keyed by the WS `connection_id`. The room is created on the first join (which opens a `live_chat_calls` row) and removed when the last peer leaves (which closes the row). State is bounded: no idle rooms persist.

A room admits one peer per actor key. Stream ids, PeerState, and the roster all identify a participant by actor, so two peers under one key would share a tile and a media stream on every other client, and either one leaving would remove both there. A join reserves the actor's key together with its participant slot and releases both together on leave, teardown, and every failed join; a second join under a held key is refused with `already_in_call`. One account in two tabs has one key, and so do all guests behind one address (a guest key is the keyed hash of the address), so only one of them can be in the call; the others can sign in. A connection that died without closing keeps its key until the SFU sees its media fail or the WebSocket idle timeout ends it, so a rejoin from a new connection can be refused for up to a minute. Giving participants their own id on the wire would lift the restriction, but needs a binary protocol version and a coordinated deploy.

## Forwarding model
Each publication has a bounded 512-packet RTP broadcast channel and creates a distinct `TrackLocalStaticRTP` for each subscriber; the library binds each local track to one connection. Stream IDs remain actor-based to group audio and video in the browser. Forwarding starts after the subscriber answers negotiation. Cost is O(publishers x subscribers) packet copies; participants are capped by `RTC_MAX_PARTICIPANTS` (1 to 24, default 16; see [Room size](#room-size)) and each subscription map has a hard bound of two tracks per admitted participant.

Each published track has an ingress budget, a token bucket over packets and bytes that holds one second of its rate: 8 Mbit/s and 2,000 packets per second for video, 1 Mbit/s and 500 packets per second for audio. A packet above the budget is dropped before fan-out and counted in a warning at most every five seconds. The transport library bounds how many received packets it queues per track but not how fast they arrive, and every forwarded packet is encrypted and sent once per other participant, so without the budget one publisher decides how much work the server does for the room. The rates sit well above what a browser sends: the page requests 720p at 30 frames per second and sets no bitrate, so Chromium and Safari cap the stream at 2.5 Mbit/s and Firefox at 2.5 Mbit/s for 720p (5 Mbit/s for 1080p), their pacers release a keyframe at no more than 2.5 times the target (6.25 Mbit/s), and Opus cannot exceed 510 kbit/s in 400 packets per second. The reasoning and the constants are in `service/rtc/ingress_limit.rs`. A client that sets a higher bitrate itself would be clipped; this application does not.

The final interceptor retains only PLI/FIR keyframe requests and marks them `DeliverToApplication`, as required by RTC 0.21. Default interceptors process reports and transport feedback first. The SFU relays keyframe requests upstream with a per-publication 500 ms throttle. Teardown closes publication tasks explicitly, removes subscriber senders and deduplication entries, then renegotiates; ordinary leave/rejoin and WebSocket reconnect must both restore fresh media.

## Signaling
Signaling rides the existing `/ws/live-chat` socket; there is no separate route. Frames extend the binary protocol; the JSON fallback mirrors them via serde.

Client to server (`CLIENT_RTC = 0x05`, then a sub-opcode):

| sub-op | name | payload |
| --- | --- | --- |
| 0x01 | Join | u8 want_audio, u8 want_video, string sdp (offer) |
| 0x02 | Answer | string sdp |
| 0x03 | Ice | string candidate, optional string sdp_mid, optional u16 sdp_mline_index |
| 0x04 | Leave | (empty) |
| 0x05 | MediaState | u8 mic_on, u8 cam_on |

Server to client (`SERVER_RTC = 0x90`, then a sub-opcode):

| sub-op | name | payload | delivery |
| --- | --- | --- | --- |
| 0x01 | Answer | string sdp | unicast |
| 0x02 | Offer | string sdp | unicast |
| 0x03 | Ice | candidate, optional mid, optional mline | unicast |
| 0x04 | PeerState | actor, u8 phase (0 left / 1 joined), u8 mic_on, u8 cam_on | broadcast |
| 0x05 | Roster | u8 count, then [actor, u8 mic_on, u8 cam_on] | unicast: after every Hello, and on join |
| 0x06 | Error | string code, string message | unicast |

Unicast signals reach one connection through that connection's `out_tx` mpsc (the existing writer task drains it); the RTC service emits `RtcServerSignal` values on a per-peer channel and a relay task in `ws/rtc.rs` encodes and forwards them. PeerState goes through `cache.broadcast` as `LiveChatServerEvent::Rtc(...)`, so non-call clients also follow the call. Broadcasts only carry changes, so every connection also receives the current Roster as its second frame, right after Hello, and again after the Hello that resynchronizes a lagged broadcast receiver. The roster is sent whether or not the connection is in the call and even when it is empty: a client that connects during a call shows it at once, one that left keeps counting the people still in it, and one that reconnects drops participants whose departure it missed. The connection subscribes to broadcasts before the snapshot is taken, so a change made after the snapshot is delivered after the Roster frame and applies on top of it. The browser clears its roster when the socket closes. `LIVE_CHAT_MAX_FRAME_BYTES` is raised to 64 KiB because SDP exceeds the old 2 KiB cap; chat messages remain capped at 300 chars separately.

## Room size
The signaling frame bounds the room. An SFU offer to a subscriber carries two media sections for every other participant, and it travels as one length-prefixed string of at most 65,534 bytes in the binary protocol. The library lists only the forwarded track's own codec in each of those sections, so their size comes from the identifiers: the stream id (`user:<uuid>`) and track id (`user:<uuid>:<uuid>:video`) are repeated on the `msid` line and on four `ssrc` lines per stream, and video has a retransmission stream as well.

`service/rtc/sdp_size_tests.rs` builds that offer with the production engine: a subscriber that offered every registered codec, and publishers with signed-in ids, Opus, and H264 with retransmission, the longest forms of each. Measured on 2026-12-06 with rtc 0.21.2:

| Participants | Offer bytes |
| --- | --- |
| 2 | 5,783 |
| 8 | 21,391 |
| 16 | 42,223 |
| 20 | 52,639 |
| 24 | 63,054 |
| 25 | 65,659 |

Each participant adds about 2,600 bytes, so 24 is the largest room whose offer fits, and `RTC_MAX_PARTICIPANTS` accepts 1 to 24. A value outside that range is logged and replaced by the default of 16. It accepted up to 64 before; a room that large could not renegotiate at all. The test fails if the offer for 24 participants comes within 1 KiB of the limit, which is the room left for the ICE candidate lines a live SFU adds.

The browser's answer is smaller, because sections it only receives carry no `ssrc` lines: Chromium answered a 37,793-byte offer for 16 participants with 19,570 bytes and a 77,890-byte offer for 32 with 40,339, about half in each case. The 64 KiB inbound frame cap therefore holds wherever the offer fits.

Trimming the registered codecs to the ones the browser orders (Opus; AV1, VP9, VP8, H264) was measured and not adopted. It shortens only the subscriber's own two sections, by a few kilobytes in total, and would cost a browser that shares only a removed codec. Rooms above 24 would need shorter stream and track ids or a wider length prefix, and both change the binary protocol.

A session description that still fails to encode is not skipped. The relay sends the client `sdp_too_large` and tears the peer down, and the browser ends its call if it cannot send its own answer; a skipped description used to leave the SFU re-offering the same SDP at every stale-offer timeout.

## Negotiation flow
1. Client sends Join with an offer. The SFU creates the peer, registers `on_track`/`on_ice_candidate`, sets the remote offer, adds existing publishers' local tracks, creates and sets the answer, and replies Answer. It then sends the Roster and broadcasts PeerState(joined).
2. When the new peer's tracks arrive (`on_track`), the SFU builds their `TrackLocalStaticRTP`, adds it to every other peer, and renegotiates each by sending an SFU Offer; those peers reply Answer.
3. Leave (or disconnect) removes the peer's tracks from others, renegotiates them, closes the `RTCPeerConnection`, records the participant leave, and broadcasts PeerState(left). The SFU is the only offerer for steps 2 and 3, so there is no glare. When the SFU already began tearing the peer down on its own task (`peer_dropped`, a full signal queue, `sdp_too_large`), the connection's Leave waits, for at most five seconds, until that teardown has given back the slot and actor key; a Join that follows on the same connection would otherwise be refused with `already_in_call`.

Per-peer renegotiation is coalesced by the peer's negotiation state to prevent overlapping offers, and an answer that arrives with no outstanding SFU offer is ignored. Mute/camera toggles never renegotiate; they only flip `track.enabled` client-side and emit MediaState for other clients' UI.

No participant can stall another. Unicast signals are queued with `try_send`; a full 64-signal queue means the client stopped reading, so that peer is torn down in memory (as on connection failure). Its participant row closes when the client leaves, which a current browser does as soon as it is told, or when the socket ends.

## Errors
Error is unicast and carries a code and an English message. `rtc_disabled`, `rtc_unavailable`, `room_full`, `banned`, `persist_failed`, and `sdp_failed` refuse a join. `already_in_call` refuses a join when another connection with the same actor key is in the call or joining. `duplicate_join` answers a Join on a connection that already holds a live peer; it used to be ignored, which left a client that expected an answer waiting. `peer_dropped` tells a client that the SFU tore its peer down while the WebSocket stays open: the Left broadcast names an actor, not a connection, so the client cannot learn it from that. The room queues `peer_dropped` on the peer's signal queue before the teardown; a queue that overflowed cannot take it, so the connection also replies `peer_dropped` to the next answer, candidate, or media-state signal that arrives for a dead peer and closes the participant row at that point. `sdp_too_large` ends a call whose offer or answer does not fit a signaling frame (see [Room size](#room-size)). `account_deleted` rejects call signals from a deleted account.

The browser treats every code except `account_deleted` as the end of its local call: it closes its peer connection, releases the camera and microphone, and sends Leave. Leave is idempotent, so it is harmless after a refused join and is what closes the participant row after `peer_dropped`. Fan-out and teardown renegotiate each subscriber in its own task, so the departing peer's slot release and Left broadcast never wait on other peers, and every socket write is bounded by the connection writer's 10-second send timeout.

## ICE / network
Each peer connection owns a UDP socket allocated from the bounded range starting at `RTC_UDP_PORT_START`, with `RTC_MAX_PARTICIPANTS` ports. `SettingEngineBuilder::with_nat_1to1_ips([RTC_PUBLIC_IP], Host).build()` configures the public host candidate using the rtc/webrtc 0.21 builder API. Deployment must expose the configured UDP range. External STUN/TURN is unnecessary for a public-IP server; optional `RTC_TURN_*` can be configured as a relay fallback for symmetric-NAT clients.

Browser-supplied candidates pass `service/rtc/ice_policy.rs` before reaching the ICE agent, both when trickled and as `a=candidate` lines inside offers and answers: at most 32 per peer, literal IP addresses only, and only globally routable ones unless `RTC_PUBLIC_IP` is itself loopback or private (local development). mDNS `.local` names are always dropped. This does not affect connectivity: browsers have no ICE servers and gather host candidates only, while the browser, as the controlling agent, sends checks to the SFU's advertised host candidate and the SFU learns the NAT-mapped address as a peer-reflexive candidate from those authenticated checks. Unfiltered candidates would only make the SFU probe its own network or multicast groups, and resolving mDNS names would query the server's LAN.

## Persistence
`live_chat_calls` (`live_chat_call_id` UUIDv7 PK, `room_key`, `call_started_at`, `call_ended_at`) and `live_chat_call_participants` (`live_chat_call_participant_id` PK, `live_chat_call_id` FK, nullable `user_id`/`guest_ip`, `participant_sender_kind`, `participant_display_name`, join/leave timestamps, `participant_had_audio`/`participant_had_video`) mirror the `live_chat_messages` conventions: table-prefixed columns, identity CHECK, indexed ID/sortable columns. No media is recorded.

## Safety
Bans (`live_chat_bans`) are checked at join and reject RTC the same way they reject chat. The participant cap rejects overflow. The connection inherits the existing auth/ban/rate middleware on the WS upgrade.
