//! Measures the SFU's renegotiation offer against the signaling frame.
//!
//! An offer that does not fit cannot be delivered, so the accepted room size
//! is bounded by the largest offer. The offer for a subscriber carries two
//! media sections for every other participant.

use std::net::{Ipv4Addr, UdpSocket};
use std::sync::Arc;

use rtc::media_stream::MediaStreamTrack;
use rtc::rtp_transceiver::rtp_sender::{
    RTCRtpCodec, RTCRtpCodingParameters, RTCRtpEncodingParameters, RTCRtpRtxParameters,
    RtpCodecKind,
};
use uuid::Uuid;
use webrtc::media_stream::track_local::TrackLocal;
use webrtc::media_stream::track_local::static_rtp::TrackLocalStaticRTP;
use webrtc::peer_connection::PeerConnection;

use super::config::{MAX_ROOM_PARTICIPANTS, RtcConfig};
use super::engine::RtcEngine;
use super::peer::RtcPeerEventHandler;
use crate::features::live_chat::{
    api::binary_codec::encode_server_event, domain::rtc::RtcServerSignal,
    service::cache::LiveChatServerEvent,
};

/// Bytes left in the frame for what the measurement cannot produce: the ICE
/// candidate lines the SFU adds once it has gathered its host candidate.
const REQUIRED_HEADROOM_BYTES: usize = 1024;

/// An engine with the production codec and interceptor setup on a free
/// loopback port, so the test cannot collide with a running backend.
async fn engine() -> anyhow::Result<RtcEngine> {
    let probe = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
    let udp_port_start = probe.local_addr()?.port();
    drop(probe);
    RtcEngine::new(RtcConfig {
        enabled: true,
        public_ip: "127.0.0.1".to_owned(),
        udp_port_start,
        max_participants: 4,
        turn: None,
    })
    .await
}

fn coding(ssrc: u32, rtx_ssrc: Option<u32>, codec: RTCRtpCodec) -> RTCRtpEncodingParameters {
    RTCRtpEncodingParameters {
        rtp_coding_parameters: RTCRtpCodingParameters {
            ssrc: Some(ssrc),
            rtx: rtx_ssrc.map(|ssrc| RTCRtpRtxParameters { ssrc }),
            ..Default::default()
        },
        active: true,
        codec,
        ..Default::default()
    }
}

fn opus() -> RTCRtpCodec {
    RTCRtpCodec {
        mime_type: "audio/opus".to_owned(),
        clock_rate: 48_000,
        channels: 2,
        sdp_fmtp_line: "minptime=10;useinbandfec=1".to_owned(),
        rtcp_feedback: vec![],
    }
}

/// The registered video codec with the longest description.
fn h264() -> RTCRtpCodec {
    RTCRtpCodec {
        mime_type: "video/H264".to_owned(),
        clock_rate: 90_000,
        channels: 0,
        sdp_fmtp_line: "level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=42001f"
            .to_owned(),
        rtcp_feedback: vec![],
    }
}

/// Add one publisher's audio and video as the SFU names them when it forwards
/// a track: the stream id of a signed-in actor, the longer of the two actor
/// forms, and track ids that carry the participant row. Video has a
/// retransmission stream, which doubles its `ssrc` lines.
async fn add_publisher(connection: &Arc<dyn PeerConnection>, index: u32) -> anyhow::Result<()> {
    let stream_id = format!("user:{}", Uuid::now_v7());
    let participant_id = Uuid::now_v7();
    let base_ssrc = 10_000 + index * 10;
    let tracks = [
        (
            "audio",
            RtpCodecKind::Audio,
            coding(base_ssrc, None, opus()),
        ),
        (
            "video",
            RtpCodecKind::Video,
            coding(base_ssrc + 1, Some(base_ssrc + 2), h264()),
        ),
    ];
    for (suffix, kind, coding) in tracks {
        let track_id = format!("{stream_id}:{participant_id}:{suffix}");
        let track = MediaStreamTrack::new(
            stream_id.clone(),
            track_id.clone(),
            track_id,
            kind,
            vec![coding],
        );
        let local: Arc<dyn TrackLocal> = Arc::new(TrackLocalStaticRTP::new(track));
        if let Err(error) = connection.add_track(local).await {
            return Err(anyhow::anyhow!("add_track failed: {error}"));
        }
    }
    Ok(())
}

/// The offer the SFU sends one subscriber in a room of `participants`.
///
/// The subscriber joins first, offering every codec the SFU registers, so its
/// own two sections are as long as any browser can make them. Then the other
/// participants' tracks are added and the SFU renegotiates.
async fn renegotiation_offer(engine: &RtcEngine, participants: usize) -> anyhow::Result<String> {
    let failed = |step: &'static str| move |error| anyhow::anyhow!("{step} failed: {error}");
    let subscriber = engine
        .new_peer_connection(RtcPeerEventHandler::new())
        .await?;
    for kind in [RtpCodecKind::Audio, RtpCodecKind::Video] {
        subscriber
            .add_transceiver_from_kind(kind, None)
            .await
            .map_err(failed("add_transceiver_from_kind"))?;
    }
    let join_offer = subscriber
        .create_offer(None)
        .await
        .map_err(failed("join offer"))?;

    let sfu = engine
        .new_peer_connection(RtcPeerEventHandler::new())
        .await?;
    sfu.set_remote_description(join_offer)
        .await
        .map_err(failed("set_remote_description"))?;
    let answer = sfu
        .create_answer(None)
        .await
        .map_err(failed("join answer"))?;
    sfu.set_local_description(answer)
        .await
        .map_err(failed("set_local_description"))?;

    for index in 1..u32::try_from(participants)? {
        add_publisher(&sfu, index).await?;
    }
    let offer = sfu
        .create_offer(None)
        .await
        .map_err(failed("renegotiation offer"))?;
    sfu.close().await.map_err(failed("close"))?;
    subscriber.close().await.map_err(failed("close"))?;
    Ok(offer.sdp)
}

fn offer_frame(sdp: String) -> anyhow::Result<Vec<u8>> {
    encode_server_event(&LiveChatServerEvent::Rtc(RtcServerSignal::Offer { sdp }))
}

#[tokio::test]
async fn the_largest_accepted_room_fits_a_signaling_frame() -> anyhow::Result<()> {
    let engine = engine().await?;
    for participants in [2, 8, 16, MAX_ROOM_PARTICIPANTS] {
        let sdp = renegotiation_offer(&engine, participants).await?;
        println!("participants={participants} offer_bytes={}", sdp.len());
        // The limit of one length-prefixed string in the binary protocol.
        let limit = usize::from(u16::MAX) - 1;
        assert!(
            sdp.len() + REQUIRED_HEADROOM_BYTES <= limit,
            "the offer for {participants} participants is {} bytes; lower MAX_ROOM_PARTICIPANTS",
            sdp.len()
        );
        assert!(offer_frame(sdp).is_ok());
    }
    Ok(())
}

#[tokio::test]
async fn an_offer_beyond_the_frame_is_refused_by_the_codec() -> anyhow::Result<()> {
    let engine = engine().await?;
    // Twice the accepted room is far past the limit under any codec mix.
    let sdp = renegotiation_offer(&engine, 2 * MAX_ROOM_PARTICIPANTS).await?;
    assert!(sdp.len() > usize::from(u16::MAX));
    assert!(offer_frame(sdp).is_err());
    Ok(())
}
