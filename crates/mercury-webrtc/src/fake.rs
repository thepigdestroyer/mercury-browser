// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! A fake peer backend: an in-memory, deterministic [`PeerBackend`] for tests.
//!
//! It implements the whole trait without a network, a codec or a thread: a call changes the
//! state, returns a value derived from it, and *queues* the observer notifications, which
//! [`FakePeerBackend::dispatch`] delivers afterwards (never from inside the method: see the
//! reentrancy contract in `peer.rs`). The SDP it
//! makes lists one `m=` line per transceiver (and one for data channels); candidates are the
//! documentation addresses of TEST-NET-1/2/3 and depend only on the configured policy and ICE
//! servers; stats carry a timestamp that increments by one second per call. So a test can assert
//! exactly what the DOM asked the backend to do, and the privacy policy (OD-9) can be tested
//! before a real backend exists: a relay-only configuration gathers no host candidate.
//!
//! [`RecordingObserver`] keeps every event in a `Mutex<Vec<FakeEvent>>` so a test can look at
//! them after driving the peer.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};

use servo_media_webrtc::datachannel::{
    DataChannelId, DataChannelInit, DataChannelMessage, DataChannelState,
};
use servo_media_webrtc::peer::{
    AnswerOptions, DataChannelInfo, IceCandidateInit, IceTransportPolicy, MediaKind,
    MediaKindOrTrack, OfferOptions, PeerBackend, PeerConnectionState, PeerDataChannelEvent,
    PeerError, PeerObserver, ReceivedTrack, RtcConfiguration, RtcStats, RtpParameters,
    SendEncoding, SenderId, TrackId, TransceiverDirection, TransceiverId, TransceiverInit,
};
use servo_media_webrtc::{
    GatheringState, IceConnectionState, SdpType, SessionDescription, SignalingState,
};

/// The state of one fake data channel (the public `DataChannelState` is not `Copy`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChannelState {
    Connecting,
    Open,
    Closed,
}

impl ChannelState {
    fn public(self) -> DataChannelState {
        match self {
            ChannelState::Connecting => DataChannelState::Connecting,
            ChannelState::Open => DataChannelState::Open,
            ChannelState::Closed => DataChannelState::Closed,
        }
    }
}

struct FakeDataChannel {
    info: DataChannelInfo,
    state: ChannelState,
    /// The lengths of the messages sent, in order (the message itself goes to the observer).
    sent: Vec<usize>,
    /// The lengths of the messages received from the far side.
    received: Vec<usize>,
}

struct FakeTransceiver {
    mid: String,
    kind: MediaKind,
    direction: TransceiverDirection,
    encodings: Vec<SendEncoding>,
    sender: SenderId,
    stopped: bool,
    remote_track: Option<TrackId>,
}

struct FakeSender {
    transceiver: TransceiverId,
    track: Option<TrackId>,
    stream_ids: Vec<String>,
    parameters: Option<RtpParameters>,
}

/// An in-memory [`PeerBackend`] for tests.
///
/// It never calls the observer from inside a method: every notification goes into a queue
/// that [`FakePeerBackend::dispatch`] (or [`dispatch_shared`]) delivers afterwards. That is
/// what a real backend's engine threads do, and it lets a callback call back into the peer.
pub struct FakePeerBackend {
    /// `None` once the peer is closed or dropped: the observer is released then, and no
    /// notification can reach it.
    observer: Option<Arc<dyn PeerObserver>>,
    /// Notifications queued by the methods, delivered by [`FakePeerBackend::dispatch`].
    pending: VecDeque<Notification>,
    configuration: RtcConfiguration,
    local_description: Option<SessionDescription>,
    remote_description: Option<SessionDescription>,
    signaling_state: SignalingState,
    gathering_state: GatheringState,
    ice_connection_state: IceConnectionState,
    connection_state: PeerConnectionState,
    transceivers: Vec<FakeTransceiver>,
    senders: Vec<FakeSender>,
    data_channels: BTreeMap<DataChannelId, FakeDataChannel>,
    next_data_channel: DataChannelId,
    next_track: u64,
    stats_timestamp: f64,
    packets_sent: u64,
    bytes_sent: u64,
    closed: bool,
}

impl FakePeerBackend {
    pub fn new(observer: Arc<dyn PeerObserver>) -> Self {
        FakePeerBackend {
            observer: Some(observer),
            pending: VecDeque::new(),
            configuration: RtcConfiguration::default(),
            local_description: None,
            remote_description: None,
            signaling_state: SignalingState::Stable,
            gathering_state: GatheringState::New,
            ice_connection_state: IceConnectionState::New,
            connection_state: PeerConnectionState::New,
            transceivers: Vec::new(),
            senders: Vec::new(),
            data_channels: BTreeMap::new(),
            next_data_channel: 0,
            next_track: 1000,
            stats_timestamp: 0.0,
            packets_sent: 0,
            bytes_sent: 0,
            closed: false,
        }
    }

    /// The last configuration given to [`PeerBackend::set_configuration`].
    pub fn configuration(&self) -> &RtcConfiguration {
        &self.configuration
    }

    pub fn transceiver_count(&self) -> usize {
        self.transceivers.len()
    }

    /// The send encodings a transceiver was created with.
    pub fn transceiver_encodings(&self, transceiver: TransceiverId) -> Option<&[SendEncoding]> {
        self.transceivers
            .get(transceiver.0)
            .map(|transceiver| transceiver.encodings.as_slice())
    }

    pub fn is_transceiver_stopped(&self, transceiver: TransceiverId) -> Option<bool> {
        self.transceivers
            .get(transceiver.0)
            .map(|transceiver| transceiver.stopped)
    }

    pub fn sender_track(&self, sender: SenderId) -> Option<TrackId> {
        self.senders.get(sender.0).and_then(|sender| sender.track)
    }

    /// The stream ids [`PeerBackend::add_track`] was given.
    pub fn sender_stream_ids(&self, sender: SenderId) -> Option<&[String]> {
        self.senders
            .get(sender.0)
            .map(|sender| sender.stream_ids.as_slice())
    }

    /// The last parameters [`PeerBackend::set_sender_parameters`] was given.
    pub fn sender_parameters(&self, sender: SenderId) -> Option<&RtpParameters> {
        self.senders
            .get(sender.0)
            .and_then(|sender| sender.parameters.as_ref())
    }

    pub fn sent_lengths(&self, channel: DataChannelId) -> Option<&[usize]> {
        self.data_channels
            .get(&channel)
            .map(|channel| channel.sent.as_slice())
    }

    /// Plays the far side: a remote track arrives on a new transceiver (or on the receiver of
    /// the first one of the same kind that has none yet) and the observer hears
    /// [`PeerObserver::on_track`].
    pub fn simulate_remote_track(&mut self, kind: MediaKind, streams: &[&str]) -> TransceiverId {
        let track = TrackId::new(self.next_track, kind);
        self.next_track += 1;
        let streams: Vec<String> = streams.iter().map(|stream| (*stream).to_owned()).collect();

        let existing = self
            .transceivers
            .iter()
            .position(|transceiver| transceiver.kind == kind && transceiver.remote_track.is_none());
        let transceiver = match existing {
            Some(index) => {
                self.transceivers[index].remote_track = Some(track);
                TransceiverId(index)
            }
            None => {
                let index = self.transceivers.len();
                let mid = index.to_string();
                self.transceivers.push(FakeTransceiver {
                    mid,
                    kind,
                    direction: TransceiverDirection::RecvOnly,
                    encodings: Vec::new(),
                    sender: SenderId(index),
                    stopped: false,
                    remote_track: Some(track),
                });
                self.senders.push(FakeSender {
                    transceiver: TransceiverId(index),
                    track: None,
                    stream_ids: Vec::new(),
                    parameters: None,
                });
                TransceiverId(index)
            }
        };
        self.notify(Notification::Track(ReceivedTrack {
            transceiver,
            track,
            streams,
        }));
        transceiver
    }

    /// Plays the far side: a data channel arrives with the given parameters (the id comes
    /// from `init.id`, or the next free one), and the observer hears
    /// [`PeerObserver::on_data_channel`].
    pub fn simulate_incoming_data_channel(&mut self, init: DataChannelInit) -> DataChannelId {
        let id = init
            .id
            .map(DataChannelId::from)
            .unwrap_or(self.next_data_channel);
        self.next_data_channel = self.next_data_channel.max(id + 1);
        let mut info = DataChannelInfo::from(init);
        info.id = info.id.or_else(|| u16::try_from(id).ok());
        self.data_channels.insert(
            id,
            FakeDataChannel {
                info,
                state: ChannelState::Connecting,
                sent: Vec::new(),
                received: Vec::new(),
            },
        );
        self.notify(Notification::DataChannel(id));
        id
    }

    /// Plays the far side: a message arrives on a channel.
    pub fn simulate_incoming_message(
        &mut self,
        channel: DataChannelId,
        message: DataChannelMessage,
    ) {
        let length = message_length(&message);
        if let Some(fake) = self.data_channels.get_mut(&channel) {
            fake.received.push(length);
        }
        self.notify(Notification::DataChannelEvent(
            channel,
            PeerDataChannelEvent::Message(message),
        ));
    }

    fn notify(&mut self, notification: Notification) {
        self.pending.push_back(notification);
    }

    /// Deliver every queued observer notification, in order.
    ///
    /// A test calls this after the methods it wants to observe; the fake never delivers
    /// from inside a method. A callback delivered here cannot re-enter *this* peer (the
    /// `&mut self` borrow is live), which is the contract's point; [`dispatch_shared`]
    /// covers the re-entrant case.
    pub fn dispatch(&mut self) {
        let Some(observer) = self.observer.clone() else {
            return;
        };
        while let Some(notification) = self.pending.pop_front() {
            notification.deliver(&*observer);
        }
    }

    /// Plays the far side: the connection fails.
    pub fn simulate_connection_failure(&mut self) {
        self.set_connection_state(PeerConnectionState::Failed);
        self.set_ice_connection_state(IceConnectionState::Failed);
    }

    fn ensure_open(&self) -> Result<(), PeerError> {
        if self.closed {
            return Err(PeerError::invalid_state("the peer connection is closed"));
        }
        Ok(())
    }

    fn set_signaling_state(&mut self, state: SignalingState) {
        if self.signaling_state != state {
            self.signaling_state = state;
            self.notify(Notification::SignalingState(state));
        }
    }

    fn set_ice_connection_state(&mut self, state: IceConnectionState) {
        if self.ice_connection_state != state {
            self.ice_connection_state = state;
            self.notify(Notification::IceConnectionState(state));
        }
    }

    fn set_connection_state(&mut self, state: PeerConnectionState) {
        if self.connection_state != state {
            self.connection_state = state;
            self.notify(Notification::ConnectionState(state));
        }
    }

    fn negotiation_needed(&mut self) {
        if self.signaling_state == SignalingState::Stable {
            self.notify(Notification::NegotiationNeeded);
        }
    }

    fn connected(&mut self) {
        self.set_ice_connection_state(IceConnectionState::Connected);
        self.set_connection_state(PeerConnectionState::Connected);
        self.open_channels();
    }

    fn open_channels(&mut self) {
        let connecting: Vec<DataChannelId> = self
            .data_channels
            .iter()
            .filter(|(_, channel)| channel.state == ChannelState::Connecting)
            .map(|(id, _)| *id)
            .collect();
        for id in connecting {
            if let Some(channel) = self.data_channels.get_mut(&id) {
                channel.state = ChannelState::Open;
            }
            self.notify(Notification::DataChannelEvent(
                id,
                PeerDataChannelEvent::Open,
            ));
        }
    }

    fn gather(&mut self) {
        if self.gathering_state != GatheringState::New {
            return;
        }
        self.gathering_state = GatheringState::Gathering;
        self.notify(Notification::IceGatheringState(GatheringState::Gathering));

        let has_stun = self.configuration.ice_servers.iter().any(|server| {
            server
                .urls
                .iter()
                .any(|url| url.starts_with("stun:") || url.starts_with("stuns:"))
        });
        let has_turn = self.configuration.ice_servers.iter().any(|server| {
            server
                .urls
                .iter()
                .any(|url| url.starts_with("turn:") || url.starts_with("turns:"))
        });

        let mut candidates = Vec::new();
        if self.configuration.ice_transport_policy == IceTransportPolicy::All {
            candidates.push("candidate:1 1 udp 2130706431 192.0.2.1 50000 typ host".to_owned());
        }
        if has_stun {
            candidates.push(
                "candidate:2 1 udp 1694498815 198.51.100.1 50001 typ srflx raddr 192.0.2.1 rport 50000"
                    .to_owned(),
            );
        }
        if has_turn {
            candidates.push(
                "candidate:3 1 udp 16777215 203.0.113.1 50002 typ relay raddr 0.0.0.0 rport 0"
                    .to_owned(),
            );
        }
        for candidate in candidates {
            self.notify(Notification::IceCandidate(IceCandidateInit {
                candidate,
                sdp_mid: Some("0".to_owned()),
                sdp_mline_index: Some(0),
                username_fragment: None,
            }));
        }

        self.gathering_state = GatheringState::Complete;
        self.notify(Notification::IceGatheringState(GatheringState::Complete));
    }

    fn sdp(&self, type_: SdpType) -> SessionDescription {
        let mut sdp = String::from("v=0\r\no=- 0 0 IN IP4 127.0.0.1\r\ns=-\r\nt=0 0\r\n");
        for transceiver in &self.transceivers {
            let media = match transceiver.kind {
                MediaKind::Audio => "audio",
                MediaKind::Video => "video",
            };
            let direction = match transceiver.direction {
                TransceiverDirection::SendRecv => "sendrecv",
                TransceiverDirection::SendOnly => "sendonly",
                TransceiverDirection::RecvOnly => "recvonly",
                TransceiverDirection::Inactive => "inactive",
                TransceiverDirection::Stopped => "inactive",
            };
            sdp.push_str(&format!(
                "m={media} 9 UDP/TLS/RTP/SAVPF 96\r\nc=IN IP4 0.0.0.0\r\na=mid:{}\r\na={direction}\r\n",
                transceiver.mid
            ));
        }
        if !self.data_channels.is_empty() {
            sdp.push_str(
                "m=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\nc=IN IP4 0.0.0.0\r\na=mid:data\r\n",
            );
        }
        SessionDescription { type_, sdp }
    }
}

impl PeerBackend for FakePeerBackend {
    fn set_configuration(&mut self, configuration: RtcConfiguration) -> Result<(), PeerError> {
        self.ensure_open()?;
        self.configuration = configuration;
        Ok(())
    }

    fn create_offer(&mut self, _options: OfferOptions) -> Result<SessionDescription, PeerError> {
        self.ensure_open()?;
        if self.signaling_state == SignalingState::HaveRemoteOffer {
            return Err(PeerError::invalid_state(
                "an offer is pending: createAnswer is required",
            ));
        }
        Ok(self.sdp(SdpType::Offer))
    }

    fn create_answer(&mut self, _options: AnswerOptions) -> Result<SessionDescription, PeerError> {
        self.ensure_open()?;
        match &self.remote_description {
            Some(description)
                if matches!(description.type_, SdpType::Offer | SdpType::Pranswer) =>
            {
                Ok(self.sdp(SdpType::Answer))
            }
            _ => Err(PeerError::invalid_state(
                "createAnswer without a remote offer",
            )),
        }
    }

    fn set_local_description(&mut self, description: SessionDescription) -> Result<(), PeerError> {
        self.ensure_open()?;
        match description.type_ {
            SdpType::Offer => {
                self.local_description = Some(description);
                self.set_signaling_state(SignalingState::HaveLocalOffer);
                self.gather();
            }
            SdpType::Answer => {
                self.local_description = Some(description);
                self.set_signaling_state(SignalingState::Stable);
                self.connected();
            }
            SdpType::Pranswer => {
                self.local_description = Some(description);
                self.set_signaling_state(SignalingState::HaveLocalPranswer);
            }
            SdpType::Rollback => {
                self.local_description = None;
                self.set_signaling_state(SignalingState::Stable);
            }
        }
        Ok(())
    }

    fn set_remote_description(&mut self, description: SessionDescription) -> Result<(), PeerError> {
        self.ensure_open()?;
        match description.type_ {
            SdpType::Offer => {
                let has_data = description.sdp.contains("m=application");
                self.remote_description = Some(description);
                self.set_signaling_state(SignalingState::HaveRemoteOffer);
                if has_data && self.data_channels.is_empty() {
                    self.simulate_incoming_data_channel(DataChannelInit {
                        label: "remote".to_owned(),
                        ..Default::default()
                    });
                }
            }
            SdpType::Answer => {
                self.remote_description = Some(description);
                self.set_signaling_state(SignalingState::Stable);
                self.connected();
            }
            SdpType::Pranswer => {
                self.remote_description = Some(description);
                self.set_signaling_state(SignalingState::HaveRemotePranswer);
            }
            SdpType::Rollback => {
                self.remote_description = None;
                self.set_signaling_state(SignalingState::Stable);
            }
        }
        Ok(())
    }

    fn add_ice_candidate(&mut self, candidate: IceCandidateInit) -> Result<(), PeerError> {
        self.ensure_open()?;
        if self.remote_description.is_none() {
            return Err(PeerError::invalid_state(
                "addIceCandidate before setRemoteDescription",
            ));
        }
        if candidate.candidate.is_empty() {
            self.connected();
        } else {
            self.set_ice_connection_state(IceConnectionState::Checking);
            if self.connection_state == PeerConnectionState::New {
                self.set_connection_state(PeerConnectionState::Connecting);
            }
        }
        Ok(())
    }

    fn restart_ice(&mut self) -> Result<(), PeerError> {
        self.ensure_open()?;
        self.gathering_state = GatheringState::New;
        self.notify(Notification::IceGatheringState(GatheringState::New));
        self.negotiation_needed();
        Ok(())
    }

    fn add_transceiver(
        &mut self,
        media: MediaKindOrTrack,
        init: TransceiverInit,
    ) -> Result<TransceiverId, PeerError> {
        self.ensure_open()?;
        let index = self.transceivers.len();
        let mid = index.to_string();
        let kind = media.kind();
        self.transceivers.push(FakeTransceiver {
            mid,
            kind,
            direction: init.direction,
            encodings: init.send_encodings,
            sender: SenderId(index),
            stopped: false,
            remote_track: None,
        });
        self.senders.push(FakeSender {
            transceiver: TransceiverId(index),
            track: media.track(),
            stream_ids: Vec::new(),
            parameters: None,
        });
        self.negotiation_needed();
        Ok(TransceiverId(index))
    }

    fn add_track(&mut self, track: TrackId, stream_ids: &[String]) -> Result<SenderId, PeerError> {
        self.ensure_open()?;
        let transceiver = self.add_transceiver(
            MediaKindOrTrack::Track(track),
            TransceiverInit {
                direction: TransceiverDirection::SendOnly,
                send_encodings: Vec::new(),
            },
        )?;
        let sender = SenderId(transceiver.0);
        if let Some(fake) = self.senders.get_mut(sender.0) {
            fake.stream_ids = stream_ids.to_vec();
        }
        Ok(sender)
    }

    fn remove_track(&mut self, sender: SenderId) -> Result<(), PeerError> {
        self.ensure_open()?;
        let Some(fake) = self.senders.get_mut(sender.0) else {
            return Err(PeerError::invalid_state("unknown sender"));
        };
        fake.track = None;
        let transceiver = fake.transceiver;
        if let Some(fake) = self.transceivers.get_mut(transceiver.0) {
            fake.direction = match fake.direction {
                TransceiverDirection::SendRecv => TransceiverDirection::RecvOnly,
                TransceiverDirection::SendOnly => TransceiverDirection::Inactive,
                other => other,
            };
        }
        Ok(())
    }

    fn replace_track(&mut self, sender: SenderId, track: Option<TrackId>) -> Result<(), PeerError> {
        self.ensure_open()?;
        let Some(fake) = self.senders.get_mut(sender.0) else {
            return Err(PeerError::invalid_state("unknown sender"));
        };
        fake.track = track;
        Ok(())
    }

    fn set_sender_parameters(
        &mut self,
        sender: SenderId,
        parameters: RtpParameters,
    ) -> Result<(), PeerError> {
        self.ensure_open()?;
        let Some(fake) = self.senders.get_mut(sender.0) else {
            return Err(PeerError::invalid_state("unknown sender"));
        };
        fake.parameters = Some(parameters);
        Ok(())
    }

    fn set_transceiver_direction(
        &mut self,
        transceiver: TransceiverId,
        direction: TransceiverDirection,
    ) -> Result<(), PeerError> {
        self.ensure_open()?;
        let Some(fake) = self.transceivers.get_mut(transceiver.0) else {
            return Err(PeerError::invalid_state("unknown transceiver"));
        };
        fake.direction = direction;
        self.negotiation_needed();
        Ok(())
    }

    fn stop_transceiver(&mut self, transceiver: TransceiverId) -> Result<(), PeerError> {
        self.ensure_open()?;
        let Some(fake) = self.transceivers.get_mut(transceiver.0) else {
            return Err(PeerError::invalid_state("unknown transceiver"));
        };
        fake.direction = TransceiverDirection::Stopped;
        fake.stopped = true;
        let sender = fake.sender;
        if let Some(fake) = self.senders.get_mut(sender.0) {
            fake.track = None;
        }
        self.negotiation_needed();
        Ok(())
    }

    fn create_data_channel(&mut self, init: DataChannelInit) -> Result<DataChannelId, PeerError> {
        self.ensure_open()?;
        let id = init
            .id
            .map(DataChannelId::from)
            .unwrap_or(self.next_data_channel);
        self.next_data_channel = self.next_data_channel.max(id + 1);
        self.data_channels.insert(
            id,
            FakeDataChannel {
                info: DataChannelInfo::from(init),
                state: ChannelState::Connecting,
                sent: Vec::new(),
                received: Vec::new(),
            },
        );
        self.negotiation_needed();
        Ok(id)
    }

    fn close_data_channel(&mut self, channel: DataChannelId) -> Result<(), PeerError> {
        self.ensure_open()?;
        let Some(fake) = self.data_channels.get_mut(&channel) else {
            return Err(PeerError::invalid_state("unknown data channel"));
        };
        if fake.state != ChannelState::Closed {
            fake.state = ChannelState::Closed;
            self.notify(Notification::DataChannelEvent(
                channel,
                PeerDataChannelEvent::Closed,
            ));
        }
        Ok(())
    }

    fn send_data_channel_message(
        &mut self,
        channel: DataChannelId,
        message: DataChannelMessage,
    ) -> Result<(), PeerError> {
        self.ensure_open()?;
        let length = message_length(&message);
        {
            let Some(fake) = self.data_channels.get_mut(&channel) else {
                return Err(PeerError::invalid_state("unknown data channel"));
            };
            if fake.state != ChannelState::Open {
                return Err(PeerError::invalid_state("the data channel is not open"));
            }
            fake.sent.push(length);
        }
        self.packets_sent += 1;
        self.bytes_sent += length as u64;
        self.notify(Notification::DataChannelEvent(
            channel,
            PeerDataChannelEvent::Message(message),
        ));
        Ok(())
    }

    fn get_stats(&mut self, selector: Option<TrackId>) -> Result<Vec<RtcStats>, PeerError> {
        self.ensure_open()?;
        self.stats_timestamp += 1.0;
        let timestamp = self.stats_timestamp;
        let opened = self
            .data_channels
            .values()
            .filter(|channel| channel.state != ChannelState::Connecting)
            .count();
        let closed = self
            .data_channels
            .values()
            .filter(|channel| channel.state == ChannelState::Closed)
            .count();
        let mut report = vec![
            RtcStats::new("peer", timestamp, "peer-connection")
                .with("dataChannelsOpened", opened)
                .with("dataChannelsClosed", closed),
        ];
        for (index, sender) in self.senders.iter().enumerate() {
            let Some(track) = sender.track else {
                continue;
            };
            if selector.is_some_and(|selected| selected != track) {
                continue;
            }
            let mid = self
                .transceivers
                .get(sender.transceiver.0)
                .map(|transceiver| transceiver.mid.clone())
                .unwrap_or_default();
            report.push(
                RtcStats::new(format!("sender-{index}"), timestamp, "outbound-rtp")
                    .with("kind", kind_name(track.kind()))
                    .with("trackIdentifier", track.id() as usize)
                    .with("mid", mid)
                    .with("packetsSent", self.packets_sent)
                    .with("bytesSent", self.bytes_sent),
            );
        }
        if selector.is_none() {
            for (id, channel) in &self.data_channels {
                report.push(
                    RtcStats::new(format!("data-{id}"), timestamp, "data-channel")
                        .with("label", channel.info.label.clone())
                        .with("messagesSent", channel.sent.len())
                        .with("messagesReceived", channel.received.len()),
                );
            }
        }
        Ok(report)
    }

    fn local_description(&self) -> Option<&SessionDescription> {
        self.local_description.as_ref()
    }

    fn remote_description(&self) -> Option<&SessionDescription> {
        self.remote_description.as_ref()
    }

    fn signaling_state(&self) -> SignalingState {
        self.signaling_state
    }

    fn ice_gathering_state(&self) -> GatheringState {
        self.gathering_state
    }

    fn ice_connection_state(&self) -> IceConnectionState {
        self.ice_connection_state
    }

    fn connection_state(&self) -> PeerConnectionState {
        self.connection_state
    }

    fn transceiver_mid(&self, transceiver: TransceiverId) -> Option<String> {
        self.transceivers
            .get(transceiver.0)
            .map(|transceiver| transceiver.mid.clone())
    }

    fn data_channel_state(&self, channel: DataChannelId) -> Option<DataChannelState> {
        self.data_channels
            .get(&channel)
            .map(|channel| channel.state.public())
    }

    fn data_channel_info(&self, channel: DataChannelId) -> Option<DataChannelInfo> {
        self.data_channels
            .get(&channel)
            .map(|channel| channel.info.clone())
    }

    fn close(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        self.signaling_state = SignalingState::Closed;
        self.gathering_state = GatheringState::Complete;
        self.ice_connection_state = IceConnectionState::Closed;
        self.connection_state = PeerConnectionState::Closed;
        // The contract's hard stop: undelivered notifications are dropped and the
        // observer is released, so nothing can call it after close returns.
        self.pending.clear();
        self.observer = None;
    }
}

impl Drop for FakePeerBackend {
    fn drop(&mut self) {
        // Dropping without close is close without the notifications: the queued events are
        // discarded and the observer reference is released with this field.
        self.closed = true;
        self.pending.clear();
        self.observer = None;
    }
}

/// Deliver queued notifications for a peer shared behind a `Mutex`, releasing the lock
/// around every callback so a callback may call back into the peer.
///
/// What a callback queues is delivered after it returns, never re-entrantly; the loop
/// drains the queue until it is empty (or the peer is closed and has dropped the observer).
/// A callback that queues forever would spin forever: that is the test's responsibility.
pub fn dispatch_shared(peer: &Arc<Mutex<FakePeerBackend>>) {
    loop {
        let (observer, notifications) = {
            let mut peer = peer.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let notifications: Vec<Notification> = peer.pending.drain(..).collect();
            (peer.observer.clone(), notifications)
        };
        let Some(observer) = observer else {
            return;
        };
        if notifications.is_empty() {
            return;
        }
        for notification in notifications {
            notification.deliver(&*observer);
        }
    }
}

/// One observer call waiting in [`FakePeerBackend::pending`].
enum Notification {
    NegotiationNeeded,
    IceCandidate(IceCandidateInit),
    Track(ReceivedTrack),
    DataChannel(DataChannelId),
    SignalingState(SignalingState),
    IceGatheringState(GatheringState),
    IceConnectionState(IceConnectionState),
    ConnectionState(PeerConnectionState),
    DataChannelEvent(DataChannelId, PeerDataChannelEvent),
}

impl Notification {
    fn deliver(self, observer: &dyn PeerObserver) {
        match self {
            Notification::NegotiationNeeded => observer.on_negotiation_needed(),
            Notification::IceCandidate(candidate) => observer.on_ice_candidate(candidate),
            Notification::Track(track) => observer.on_track(track),
            Notification::DataChannel(channel) => observer.on_data_channel(channel),
            Notification::SignalingState(state) => observer.on_signaling_state_change(state),
            Notification::IceGatheringState(state) => observer.on_ice_gathering_state_change(state),
            Notification::IceConnectionState(state) => {
                observer.on_ice_connection_state_change(state)
            }
            Notification::ConnectionState(state) => observer.on_connection_state_change(state),
            Notification::DataChannelEvent(channel, event) => {
                observer.on_data_channel_event(channel, event)
            }
        }
    }
}

fn message_length(message: &DataChannelMessage) -> usize {
    match message {
        DataChannelMessage::Text(text) => text.len(),
        DataChannelMessage::Binary(bytes) => bytes.len(),
    }
}

fn kind_name(kind: MediaKind) -> &'static str {
    match kind {
        MediaKind::Audio => "audio",
        MediaKind::Video => "video",
    }
}

/// One event the observer was told about, in the order the backend sent it.
#[derive(Clone, Debug, PartialEq)]
pub enum FakeEvent {
    NegotiationNeeded,
    IceCandidate(IceCandidateInit),
    IceCandidateError(String),
    Track(ReceivedTrack),
    DataChannel(DataChannelId),
    SignalingState(SignalingState),
    IceGatheringState(GatheringState),
    IceConnectionState(IceConnectionState),
    ConnectionState(PeerConnectionState),
    DataChannelEvent(DataChannelId, RecordedChannelEvent),
}

/// A [`PeerDataChannelEvent`] flattened into comparable data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecordedChannelEvent {
    Open,
    Text(String),
    Binary(usize),
    Closing,
    Closed,
    Error(String),
}

/// A [`PeerObserver`] that records every event, for tests.
#[derive(Debug, Default)]
pub struct RecordingObserver {
    events: Mutex<Vec<FakeEvent>>,
}

impl RecordingObserver {
    fn guard(&self) -> MutexGuard<'_, Vec<FakeEvent>> {
        self.events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn push(&self, event: FakeEvent) {
        self.guard().push(event);
    }

    /// Everything recorded so far, leaving the recorder empty.
    pub fn take(&self) -> Vec<FakeEvent> {
        std::mem::take(&mut *self.guard())
    }

    /// Everything recorded so far, keeping it.
    pub fn snapshot(&self) -> Vec<FakeEvent> {
        self.guard().clone()
    }

    pub fn count(&self, matches: impl Fn(&FakeEvent) -> bool) -> usize {
        self.guard().iter().filter(|event| matches(event)).count()
    }
}

impl PeerObserver for RecordingObserver {
    fn on_negotiation_needed(&self) {
        self.push(FakeEvent::NegotiationNeeded);
    }

    fn on_ice_candidate(&self, candidate: IceCandidateInit) {
        self.push(FakeEvent::IceCandidate(candidate));
    }

    fn on_track(&self, track: ReceivedTrack) {
        self.push(FakeEvent::Track(track));
    }

    fn on_data_channel(&self, channel: DataChannelId) {
        self.push(FakeEvent::DataChannel(channel));
    }

    fn on_ice_candidate_error(&self, error: PeerError) {
        self.push(FakeEvent::IceCandidateError(error.to_string()));
    }

    fn on_signaling_state_change(&self, state: SignalingState) {
        self.push(FakeEvent::SignalingState(state));
    }

    fn on_ice_gathering_state_change(&self, state: GatheringState) {
        self.push(FakeEvent::IceGatheringState(state));
    }

    fn on_ice_connection_state_change(&self, state: IceConnectionState) {
        self.push(FakeEvent::IceConnectionState(state));
    }

    fn on_connection_state_change(&self, state: PeerConnectionState) {
        self.push(FakeEvent::ConnectionState(state));
    }

    fn on_data_channel_event(&self, channel: DataChannelId, event: PeerDataChannelEvent) {
        let event = match event {
            PeerDataChannelEvent::Open => RecordedChannelEvent::Open,
            PeerDataChannelEvent::Message(DataChannelMessage::Text(text)) => {
                RecordedChannelEvent::Text(text)
            }
            PeerDataChannelEvent::Message(DataChannelMessage::Binary(bytes)) => {
                RecordedChannelEvent::Binary(bytes.len())
            }
            PeerDataChannelEvent::Closing => RecordedChannelEvent::Closing,
            PeerDataChannelEvent::Closed => RecordedChannelEvent::Closed,
            PeerDataChannelEvent::Error(error) => RecordedChannelEvent::Error(error.to_string()),
        };
        self.push(FakeEvent::DataChannelEvent(channel, event));
    }
}
