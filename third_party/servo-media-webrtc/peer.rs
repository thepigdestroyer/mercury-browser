// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
// Mercury: (MED-2) this file is new. It is the backend-neutral peer connection
// interface the WebRTC DOM is written against; nothing here names libwebrtc or
// GStreamer. See `MERCURY.md` and `.superpowers/sdd/plans/med-2-plan.md`.

//! The backend-neutral peer connection interface (Mercury, lane MED-2).
//!
//! `servo-media-webrtc`'s original [`crate::WebRtcControllerBackend`] is the 2013 stream model:
//! one STUN server, `add_stream`, no transceivers, senders, receivers, encodings or stats. The
//! WebRTC DOM needs unified plan, so it is written against [`PeerBackend`] instead:
//!
//! | backend | where | platforms |
//! |---|---|---|
//! | libwebrtc | `crates/mercury-webrtc` | Apple Silicon (the prebuilt is arm64 only) |
//! | GStreamer `webrtcbin` | `crates/mercury-webrtc` | everywhere GStreamer runs, the Intel Mac in particular |
//! | fake | `crates/mercury-webrtc`'s `fake` module | tests, every platform |
//!
//! The DOM never sees a backend type: it holds a `Box<dyn PeerBackend>` from
//! `servo_media::Backend::create_peer` and receives everything else through [`PeerObserver`].
//!
//! **Privacy defaults (OD-9, decided by the browser layer, expressed here).** [`RtcConfiguration`]
//! carries the ICE servers, the credentials and the transport policy, so the policy that decides
//! them ("host candidates only after a camera or microphone grant", "relay only when a proxy is
//! configured") is applied before a backend is constructed and can be tested against the fake.
//! A backend must not add host candidates on its own: with [`IceTransportPolicy::Relay`] it
//! gathers relay candidates only. [`RtcConfiguration::default`] is relay-only, so a
//! zero-configuration peer fails closed; the browser layer chooses
//! [`RtcConfiguration::permissive`] only after a capture grant with no proxy.

use std::collections::BTreeMap;
use std::fmt;

// Re-exported: these appear in the trait's signatures, so a backend only needs this module.
pub use crate::datachannel::{
    DataChannelId, DataChannelInit, DataChannelMessage, DataChannelState,
};
pub use crate::{
    BundlePolicy, GatheringState, IceConnectionState, SdpType, SessionDescription, SignalingState,
};

/// Anything a peer connection operation can fail with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PeerError {
    /// The operation is not allowed in the peer connection's current state (the WebRTC spec's
    /// `InvalidStateError`): an answer before an offer, a candidate before a remote description,
    /// a message on a channel that is not open.
    InvalidState(String),
    /// This backend cannot do it: a libwebrtc build without a codec, a GStreamer version without
    /// a feature, a codec removed by the H.264/H.265 filter (OD-17).
    NotSupported(String),
    /// The backend failed.
    Backend(String),
}

impl PeerError {
    pub fn invalid_state(what: impl Into<String>) -> Self {
        PeerError::InvalidState(what.into())
    }

    pub fn not_supported(what: impl Into<String>) -> Self {
        PeerError::NotSupported(what.into())
    }

    pub fn backend(what: impl Into<String>) -> Self {
        PeerError::Backend(what.into())
    }
}

impl fmt::Display for PeerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PeerError::InvalidState(what) => write!(f, "invalid state: {what}"),
            PeerError::NotSupported(what) => write!(f, "not supported: {what}"),
            PeerError::Backend(what) => write!(f, "backend error: {what}"),
        }
    }
}

impl std::error::Error for PeerError {}

/// The kind of media a track or a transceiver carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MediaKind {
    Audio,
    Video,
}

/// A handle to one media track.
///
/// The peer trait is backend-neutral: a backend never learns what a track is made of. The
/// bridge that owns the media (a GStreamer `appsrc`/`appsink` pair, a libwebrtc native source)
/// allocates the id, keeps the mapping id -> media, and resolves it on both sides of the trait:
/// outgoing in [`PeerBackend::add_track`] and [`PeerBackend::replace_track`], incoming in
/// [`PeerObserver::on_track`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TrackId {
    id: u64,
    kind: MediaKind,
}

impl TrackId {
    pub const fn new(id: u64, kind: MediaKind) -> Self {
        TrackId { id, kind }
    }

    pub const fn id(self) -> u64 {
        self.id
    }

    pub const fn kind(self) -> MediaKind {
        self.kind
    }
}

/// A transceiver, as the backend numbers it. It is stable for the peer connection's lifetime.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TransceiverId(pub usize);

/// A sender, as the backend numbers it. One per transceiver today (unified plan).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SenderId(pub usize);

/// A receiver, as the backend numbers it. One per transceiver today (unified plan).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ReceiverId(pub usize);

/// The direction of a transceiver.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TransceiverDirection {
    #[default]
    SendRecv,
    SendOnly,
    RecvOnly,
    Inactive,
    Stopped,
}

impl TransceiverDirection {
    pub fn is_sending(self) -> bool {
        matches!(
            self,
            TransceiverDirection::SendRecv | TransceiverDirection::SendOnly
        )
    }

    pub fn is_receiving(self) -> bool {
        matches!(
            self,
            TransceiverDirection::SendRecv | TransceiverDirection::RecvOnly
        )
    }
}

/// What a transceiver is created from: a kind alone (`addTransceiver("video")`) or a track.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MediaKindOrTrack {
    Kind(MediaKind),
    Track(TrackId),
}

impl MediaKindOrTrack {
    pub fn kind(self) -> MediaKind {
        match self {
            MediaKindOrTrack::Kind(kind) => kind,
            MediaKindOrTrack::Track(track) => track.kind(),
        }
    }

    pub fn track(self) -> Option<TrackId> {
        match self {
            MediaKindOrTrack::Kind(_) => None,
            MediaKindOrTrack::Track(track) => Some(track),
        }
    }
}

impl From<MediaKind> for MediaKindOrTrack {
    fn from(kind: MediaKind) -> Self {
        MediaKindOrTrack::Kind(kind)
    }
}

impl From<TrackId> for MediaKindOrTrack {
    fn from(track: TrackId) -> Self {
        MediaKindOrTrack::Track(track)
    }
}

/// One encoding of a sender: the fields `RTCRtpEncodingParameters` and
/// `RTCRtpSendParameters` need for simulcast and SVC.
#[derive(Clone, Debug, PartialEq)]
pub struct SendEncoding {
    /// The simulcast layer id (`RTCRtpEncodingParameters.rid`).
    pub rid: Option<String>,
    pub active: bool,
    pub max_bitrate: Option<u64>,
    pub max_framerate: Option<f64>,
    pub scale_resolution_down_by: Option<f64>,
    /// The WebRTC-SVC mode name (`L1T3`, `L3T3_KEY`, ...).
    pub scalability_mode: Option<String>,
}

impl Default for SendEncoding {
    fn default() -> Self {
        SendEncoding {
            rid: None,
            active: true,
            max_bitrate: None,
            max_framerate: None,
            scale_resolution_down_by: None,
            scalability_mode: None,
        }
    }
}

/// `RTCRtpTransceiverInit`.
#[derive(Clone, Debug, Default)]
pub struct TransceiverInit {
    pub direction: TransceiverDirection,
    pub send_encodings: Vec<SendEncoding>,
}

/// Which direction a sender should prefer when bitrate is short.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DegradationPreference {
    #[default]
    Balanced,
    MaintainFramerate,
    MaintainResolution,
}

/// `RTCRtpSendParameters`, as much as the DOM sets.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RtpParameters {
    pub transaction_id: Option<String>,
    pub encodings: Vec<SendEncoding>,
    pub degradation_preference: DegradationPreference,
}

/// One ICE server: a STUN URL, or a TURN URL with its credentials.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IceServer {
    pub urls: Vec<String>,
    pub username: Option<String>,
    pub credential: Option<String>,
}

/// `RTCIceTransportPolicy`.
///
/// [`Default`] is [`Relay`](IceTransportPolicy::Relay): a configuration that says nothing
/// fails closed and never gathers a host candidate (OD-9).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IceTransportPolicy {
    /// Host, server-reflexive and relay candidates. Only after a capture grant and with no
    /// proxy configured (OD-9); see [`RtcConfiguration::permissive`].
    All,
    /// Relay candidates only. The default, and what a proxy forces (OD-9).
    #[default]
    Relay,
}

/// `RTCConfiguration`.
///
/// [`Default`] is fail-closed (OD-9): no ICE servers and [`IceTransportPolicy::Relay`], so
/// a zero-configuration peer gathers no host candidate. A browser that has a camera or
/// microphone grant and no proxy builds [`RtcConfiguration::permissive`] instead.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RtcConfiguration {
    pub ice_servers: Vec<IceServer>,
    pub ice_transport_policy: IceTransportPolicy,
    pub bundle_policy: BundlePolicy,
}

impl Default for RtcConfiguration {
    fn default() -> Self {
        RtcConfiguration {
            ice_servers: Vec::new(),
            ice_transport_policy: IceTransportPolicy::Relay,
            bundle_policy: BundlePolicy::Balanced,
        }
    }
}

impl RtcConfiguration {
    /// The permissive configuration: [`IceTransportPolicy::All`], so host, server-reflexive
    /// and relay candidates are gathered. Only for a peer with a capture grant and no proxy
    /// (OD-9); [`Default`] is the fail-closed one.
    pub fn permissive() -> Self {
        RtcConfiguration {
            ice_transport_policy: IceTransportPolicy::All,
            ..RtcConfiguration::default()
        }
    }
}

/// `RTCIceCandidateInit`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IceCandidateInit {
    pub candidate: String,
    pub sdp_mid: Option<String>,
    pub sdp_mline_index: Option<u16>,
    pub username_fragment: Option<String>,
}

/// `RTCOfferOptions`.
#[derive(Clone, Copy, Debug)]
pub struct OfferOptions {
    pub ice_restart: bool,
    pub voice_activity_detection: bool,
}

impl Default for OfferOptions {
    fn default() -> Self {
        OfferOptions {
            ice_restart: false,
            voice_activity_detection: true,
        }
    }
}

/// `RTCAnswerOptions`.
#[derive(Clone, Copy, Debug)]
pub struct AnswerOptions {
    pub voice_activity_detection: bool,
}

impl Default for AnswerOptions {
    fn default() -> Self {
        AnswerOptions {
            voice_activity_detection: true,
        }
    }
}

/// `RTCPeerConnectionState`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PeerConnectionState {
    #[default]
    New,
    Connecting,
    Connected,
    Disconnected,
    Failed,
    Closed,
}

/// One value of a stats record. The DOM turns each into the right `RTCStats` member type.
#[derive(Clone, Debug, PartialEq)]
pub enum RtcStatsValue {
    Bool(bool),
    Unsigned(u64),
    Signed(i64),
    Double(f64),
    Text(String),
}

impl From<bool> for RtcStatsValue {
    fn from(value: bool) -> Self {
        RtcStatsValue::Bool(value)
    }
}

impl From<u64> for RtcStatsValue {
    fn from(value: u64) -> Self {
        RtcStatsValue::Unsigned(value)
    }
}

impl From<usize> for RtcStatsValue {
    fn from(value: usize) -> Self {
        RtcStatsValue::Unsigned(value as u64)
    }
}

impl From<i64> for RtcStatsValue {
    fn from(value: i64) -> Self {
        RtcStatsValue::Signed(value)
    }
}

impl From<f64> for RtcStatsValue {
    fn from(value: f64) -> Self {
        RtcStatsValue::Double(value)
    }
}

impl From<&str> for RtcStatsValue {
    fn from(value: &str) -> Self {
        RtcStatsValue::Text(value.to_owned())
    }
}

impl From<String> for RtcStatsValue {
    fn from(value: String) -> Self {
        RtcStatsValue::Text(value)
    }
}

/// One entry of `RTCStatsReport`: the spec's `id`, `timestamp` and `type`, plus the
/// type-specific members as a map. libwebrtc's `RTCStatsReport` maps one to one.
#[derive(Clone, Debug, PartialEq)]
pub struct RtcStats {
    pub id: String,
    pub timestamp: f64,
    pub type_name: String,
    pub values: BTreeMap<String, RtcStatsValue>,
}

impl RtcStats {
    pub fn new(id: impl Into<String>, timestamp: f64, type_name: impl Into<String>) -> Self {
        RtcStats {
            id: id.into(),
            timestamp,
            type_name: type_name.into(),
            values: BTreeMap::new(),
        }
    }

    pub fn with(mut self, member: impl Into<String>, value: impl Into<RtcStatsValue>) -> Self {
        self.values.insert(member.into(), value.into());
        self
    }
}

/// A remote track that arrived: the transceiver it belongs to, its handle and the stream ids
/// the sender put it in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReceivedTrack {
    pub transceiver: TransceiverId,
    pub track: TrackId,
    pub streams: Vec<String>,
}

/// Data channel events, as the observer gets them.
#[derive(Debug)]
pub enum PeerDataChannelEvent {
    Open,
    Message(DataChannelMessage),
    Closing,
    Closed,
    Error(PeerError),
}

/// The parameters of a data channel, as `RTCDataChannel` exposes them: what the creator
/// asked for (`RTCDataChannelInit`) or what the far side negotiated when the channel
/// arrived through [`PeerObserver::on_data_channel`].
///
/// `id` is the stream id: `None` until the backend assigns or negotiates one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DataChannelInfo {
    pub label: String,
    pub protocol: String,
    pub ordered: bool,
    pub max_retransmits: Option<u16>,
    pub max_packet_life_time: Option<u16>,
    pub negotiated: bool,
    pub id: Option<u16>,
}

impl From<DataChannelInit> for DataChannelInfo {
    fn from(init: DataChannelInit) -> Self {
        DataChannelInfo {
            label: init.label,
            protocol: init.protocol,
            ordered: init.ordered,
            max_retransmits: init.max_retransmits,
            max_packet_life_time: init.max_packet_life_time,
            negotiated: init.negotiated,
            id: init.id,
        }
    }
}

/// Peer connection events.
///
/// **Threading and reentrancy.** A backend calls these from its own threads, never
/// synchronously from inside a [`PeerBackend`] `&mut self` method, [`PeerBackend::close`]
/// included. A callback may therefore call back into the peer connection (the DOM's
/// implementation only queues a task on the script thread, the `GenericCallback` pattern,
/// but a test or an embedder may re-enter): the backend must have released its own borrow
/// and any lock a callback would take before it invokes one. A callback that re-enters sees
/// the state the method that queued it had already committed; events a callback causes are
/// delivered after it returns, never nested inside it.
///
/// `on_negotiation_needed`, `on_ice_candidate`, `on_track` and `on_data_channel` have no
/// default: a backend that silently dropped one would leave the DOM waiting forever. The
/// state-change notifications default to nothing.
pub trait PeerObserver: Send + Sync {
    fn on_negotiation_needed(&self);
    fn on_ice_candidate(&self, candidate: IceCandidateInit);
    fn on_track(&self, track: ReceivedTrack);
    fn on_data_channel(&self, channel: DataChannelId);

    fn on_ice_candidate_error(&self, _error: PeerError) {}
    fn on_signaling_state_change(&self, _state: SignalingState) {}
    fn on_ice_gathering_state_change(&self, _state: GatheringState) {}
    fn on_ice_connection_state_change(&self, _state: IceConnectionState) {}
    fn on_connection_state_change(&self, _state: PeerConnectionState) {}
    fn on_data_channel_event(&self, _channel: DataChannelId, _event: PeerDataChannelEvent) {}
}

/// One peer connection, as the DOM uses it.
///
/// The trait is object-safe (`Box<dyn PeerBackend>`) and backend-neutral: no libwebrtc or
/// GStreamer type appears in it. A backend owns the engine's threads; the methods may block
/// on them, and every asynchronous result arrives through the [`PeerObserver`] the backend
/// was constructed with.
///
/// **Ownership and teardown.** The backend owns its engine threads and the observer
/// references it and its threads hold. [`close`](PeerBackend::close) stops the engine and
/// *waits*: when it returns, the engine threads have stopped, no observer call is running,
/// and no observer call will follow - the backend drops the notifications it had not
/// delivered yet. Dropping the backend without calling `close` does the same cleanup:
/// it stops and joins the threads, releases every observer reference (so a `Weak` to the
/// observer is dead afterwards), and makes no observer call once the drop has begun.
/// The observer may itself own the peer connection (a DOM observer does), so a backend
/// must never keep an observer reference in a cycle that outlives the engine.
///
/// `PeerBackend` is `Send` because it is created and used on the script thread; the
/// [`PeerObserver`] is `Send + Sync` because the engine threads share it.
pub trait PeerBackend: Send {
    // Configuration and negotiation.

    /// `setConfiguration`: ICE servers (with TURN credentials), transport policy, bundle
    /// policy. The browser layer applies OD-9 before calling this.
    fn set_configuration(&mut self, configuration: RtcConfiguration) -> Result<(), PeerError>;

    /// `createOffer`. Doesn't change the signalling state; `set_local_description` does.
    fn create_offer(&mut self, options: OfferOptions) -> Result<SessionDescription, PeerError>;

    /// `createAnswer`. Needs a remote offer.
    fn create_answer(&mut self, options: AnswerOptions) -> Result<SessionDescription, PeerError>;

    /// `setLocalDescription`. Starts ICE gathering for an offer.
    fn set_local_description(&mut self, description: SessionDescription) -> Result<(), PeerError>;

    /// `setRemoteDescription`. A remote offer makes the next `create_answer` the one.
    fn set_remote_description(&mut self, description: SessionDescription) -> Result<(), PeerError>;

    /// `addIceCandidate`. An empty candidate string ends the remote candidates.
    fn add_ice_candidate(&mut self, candidate: IceCandidateInit) -> Result<(), PeerError>;

    /// `restartIce`.
    fn restart_ice(&mut self) -> Result<(), PeerError>;

    // Media.

    /// `addTransceiver`.
    fn add_transceiver(
        &mut self,
        media: MediaKindOrTrack,
        init: TransceiverInit,
    ) -> Result<TransceiverId, PeerError>;

    /// `addTrack`.
    fn add_track(&mut self, track: TrackId, stream_ids: &[String]) -> Result<SenderId, PeerError>;

    /// `removeTrack`.
    fn remove_track(&mut self, sender: SenderId) -> Result<(), PeerError>;

    /// `sender.replaceTrack(None)` detaches the track.
    fn replace_track(&mut self, sender: SenderId, track: Option<TrackId>) -> Result<(), PeerError>;

    /// `sender.setParameters`.
    fn set_sender_parameters(
        &mut self,
        sender: SenderId,
        parameters: RtpParameters,
    ) -> Result<(), PeerError>;

    /// `transceiver.setDirection`.
    fn set_transceiver_direction(
        &mut self,
        transceiver: TransceiverId,
        direction: TransceiverDirection,
    ) -> Result<(), PeerError>;

    /// `transceiver.stop`.
    fn stop_transceiver(&mut self, transceiver: TransceiverId) -> Result<(), PeerError>;

    // Data channels.

    /// `createDataChannel`.
    fn create_data_channel(&mut self, init: DataChannelInit) -> Result<DataChannelId, PeerError>;

    /// `RTCDataChannel.close`.
    fn close_data_channel(&mut self, channel: DataChannelId) -> Result<(), PeerError>;

    /// `RTCDataChannel.send`.
    fn send_data_channel_message(
        &mut self,
        channel: DataChannelId,
        message: DataChannelMessage,
    ) -> Result<(), PeerError>;

    // Inspection.

    /// `getStats(selector)`: every record, or the records of one track.
    fn get_stats(&mut self, selector: Option<TrackId>) -> Result<Vec<RtcStats>, PeerError>;

    /// `localDescription` (what was set, not the current one after negotiation).
    fn local_description(&self) -> Option<&SessionDescription>;

    /// `remoteDescription`.
    fn remote_description(&self) -> Option<&SessionDescription>;

    /// `signalingState`.
    fn signaling_state(&self) -> SignalingState;

    /// `iceGatheringState`.
    fn ice_gathering_state(&self) -> GatheringState;

    /// `iceConnectionState`.
    fn ice_connection_state(&self) -> IceConnectionState;

    /// `connectionState`.
    fn connection_state(&self) -> PeerConnectionState;

    /// The `mid` the backend gave a transceiver, once it has one.
    fn transceiver_mid(&self, transceiver: TransceiverId) -> Option<String>;

    /// `RTCDataChannel.readyState`.
    fn data_channel_state(&self, channel: DataChannelId) -> Option<DataChannelState>;

    /// `RTCDataChannel`'s constructor parameters - label, protocol, ordering and
    /// reliability, negotiated flag and stream id - for a locally created or an incoming
    /// channel. `None` for an unknown channel.
    fn data_channel_info(&self, channel: DataChannelId) -> Option<DataChannelInfo>;

    // Teardown.

    /// `close`. Stops the engine and waits for it (see the trait's ownership notes): no
    /// observer call runs after it returns, and undelivered notifications are dropped.
    fn close(&mut self);
}
