// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The fake backend's behaviour tests: what the fake does beyond the contract, plus the
//! contract's reentrancy, ownership and OD-9 cases where they need the fake's knobs.
//! Backend-agnostic assertions live in `tests/contract.rs`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

use mercury_webrtc::datachannel::{
    DataChannelId, DataChannelInit, DataChannelMessage, DataChannelState,
};
use mercury_webrtc::fake::{
    FakeEvent, FakePeerBackend, RecordedChannelEvent, RecordingObserver, dispatch_shared,
};
use mercury_webrtc::peer::{
    AnswerOptions, DegradationPreference, IceCandidateInit, IceConnectionState, IceServer,
    IceTransportPolicy, MediaKind, OfferOptions, PeerBackend, PeerConnectionState, PeerError,
    PeerObserver, ReceivedTrack, RtcConfiguration, RtcStatsValue, RtpParameters, SdpType,
    SendEncoding, SessionDescription, SignalingState, TrackId, TransceiverDirection,
    TransceiverInit,
};

fn peer() -> (FakePeerBackend, Arc<RecordingObserver>) {
    let observer = Arc::new(RecordingObserver::default());
    (FakePeerBackend::new(observer.clone()), observer)
}

#[test]
fn the_trait_is_object_safe() {
    let observer = Arc::new(RecordingObserver::default());
    let mut peer: Box<dyn PeerBackend> = Box::new(FakePeerBackend::new(observer));
    assert_eq!(peer.signaling_state(), SignalingState::Stable);

    let transceiver = peer
        .add_transceiver(MediaKind::Audio.into(), TransceiverInit::default())
        .expect("a transceiver can be added");
    assert_eq!(peer.transceiver_mid(transceiver).as_deref(), Some("0"));

    peer.close();
    assert_eq!(peer.connection_state(), PeerConnectionState::Closed);
}

#[test]
fn an_offer_and_an_answer_settle_to_stable() {
    let (mut caller, _) = peer();
    let (mut callee, _) = peer();

    let offer = caller
        .create_offer(OfferOptions::default())
        .expect("an offer");
    caller
        .set_local_description(offer.clone())
        .expect("a local offer");
    assert_eq!(caller.signaling_state(), SignalingState::HaveLocalOffer);

    callee
        .set_remote_description(offer.clone())
        .expect("a remote offer");
    assert_eq!(callee.signaling_state(), SignalingState::HaveRemoteOffer);

    let answer = callee
        .create_answer(AnswerOptions::default())
        .expect("an answer");
    callee
        .set_local_description(answer.clone())
        .expect("a local answer");
    caller
        .set_remote_description(answer)
        .expect("a remote answer");

    assert_eq!(caller.signaling_state(), SignalingState::Stable);
    assert_eq!(callee.signaling_state(), SignalingState::Stable);
    assert_eq!(caller.connection_state(), PeerConnectionState::Connected);
    assert_eq!(callee.connection_state(), PeerConnectionState::Connected);
    assert_eq!(caller.local_description(), Some(&offer));
    assert_eq!(callee.remote_description(), Some(&offer));
}

#[test]
fn an_answer_without_an_offer_is_refused() {
    let (mut peer, _) = peer();
    assert!(matches!(
        peer.create_answer(AnswerOptions::default()),
        Err(PeerError::InvalidState(_))
    ));
}

#[test]
fn a_transceiver_carries_its_encodings_and_mid() {
    let (mut peer, observer) = peer();
    let encodings = vec![
        SendEncoding {
            rid: Some("h".to_owned()),
            max_bitrate: Some(1_500_000),
            ..Default::default()
        },
        SendEncoding {
            rid: Some("q".to_owned()),
            scale_resolution_down_by: Some(2.0),
            ..Default::default()
        },
    ];
    let transceiver = peer
        .add_transceiver(
            MediaKind::Video.into(),
            TransceiverInit {
                direction: TransceiverDirection::SendOnly,
                send_encodings: encodings,
            },
        )
        .expect("a video transceiver");

    assert_eq!(peer.transceiver_mid(transceiver).as_deref(), Some("0"));
    let recorded = peer
        .transceiver_encodings(transceiver)
        .expect("the encodings");
    assert_eq!(recorded.len(), 2);
    assert_eq!(recorded[1].rid.as_deref(), Some("q"));
    peer.dispatch();
    assert_eq!(
        observer.count(|event| matches!(event, FakeEvent::NegotiationNeeded)),
        1
    );
}

#[test]
fn a_track_keeps_its_stream_ids_and_can_be_replaced() {
    let (mut peer, _) = peer();
    let track = TrackId::new(7, MediaKind::Audio);
    let sender = peer
        .add_track(track, &["stream-1".to_owned()])
        .expect("a sender");

    assert_eq!(peer.sender_track(sender), Some(track));
    assert_eq!(
        peer.sender_stream_ids(sender),
        Some(&["stream-1".to_owned()][..])
    );

    peer.replace_track(sender, None).expect("a detach");
    assert_eq!(peer.sender_track(sender), None);
}

#[test]
fn sender_parameters_are_kept() {
    let (mut peer, _) = peer();
    let sender = peer
        .add_track(TrackId::new(1, MediaKind::Video), &[])
        .expect("a sender");
    let parameters = RtpParameters {
        transaction_id: Some("t".to_owned()),
        encodings: vec![SendEncoding {
            max_bitrate: Some(500_000),
            ..Default::default()
        }],
        degradation_preference: DegradationPreference::MaintainResolution,
    };

    peer.set_sender_parameters(sender, parameters.clone())
        .expect("setParameters");
    assert_eq!(peer.sender_parameters(sender), Some(&parameters));
}

#[test]
fn a_data_channel_opens_after_negotiation_and_round_trips_a_message() {
    let (mut peer, observer) = peer();
    let channel = peer
        .create_data_channel(DataChannelInit {
            label: "chat".to_owned(),
            ..Default::default()
        })
        .expect("a data channel");
    assert!(matches!(
        peer.data_channel_state(channel),
        Some(DataChannelState::Connecting)
    ));

    let offer = peer
        .create_offer(OfferOptions::default())
        .expect("an offer");
    peer.set_local_description(offer).expect("a local offer");
    peer.set_remote_description(SessionDescription {
        type_: SdpType::Answer,
        sdp: String::new(),
    })
    .expect("a remote answer");

    assert!(matches!(
        peer.data_channel_state(channel),
        Some(DataChannelState::Open)
    ));
    peer.send_data_channel_message(channel, DataChannelMessage::Text("hello".to_owned()))
        .expect("a message");
    peer.dispatch();
    assert_eq!(
        observer.snapshot().last(),
        Some(&FakeEvent::DataChannelEvent(
            channel,
            RecordedChannelEvent::Text("hello".to_owned())
        ))
    );
    assert_eq!(peer.sent_lengths(channel), Some(&[5usize][..]));
}

#[test]
fn an_incoming_data_channel_exposes_its_metadata() {
    let (mut peer, _) = peer();
    let channel = peer.simulate_incoming_data_channel(DataChannelInit {
        label: "chat".to_owned(),
        protocol: "json".to_owned(),
        ordered: false,
        max_retransmits: Some(3),
        negotiated: true,
        id: Some(7),
        ..Default::default()
    });
    assert_eq!(channel, 7);

    let info = peer.data_channel_info(channel).expect("the channel's info");
    assert_eq!(info.label, "chat");
    assert_eq!(info.protocol, "json");
    assert!(!info.ordered);
    assert_eq!(info.max_retransmits, Some(3));
    assert!(info.negotiated);
    assert_eq!(info.id, Some(7));
    assert_eq!(peer.data_channel_info(99), None);
}

#[test]
fn relay_only_gathers_no_host_candidate() {
    let (mut peer, observer) = peer();
    peer.set_configuration(RtcConfiguration {
        ice_servers: vec![IceServer {
            urls: vec!["turn:turn.example:3478".to_owned()],
            username: Some("user".to_owned()),
            credential: Some("pass".to_owned()),
        }],
        ice_transport_policy: IceTransportPolicy::Relay,
        ..Default::default()
    })
    .expect("a relay configuration");
    assert_eq!(
        peer.configuration().ice_transport_policy,
        IceTransportPolicy::Relay
    );

    let offer = peer
        .create_offer(OfferOptions::default())
        .expect("an offer");
    peer.set_local_description(offer).expect("a local offer");
    peer.dispatch();

    let candidates: Vec<String> = observer
        .snapshot()
        .into_iter()
        .filter_map(|event| match event {
            FakeEvent::IceCandidate(candidate) => Some(candidate.candidate),
            _ => None,
        })
        .collect();
    assert_eq!(candidates.len(), 1);
    assert!(candidates[0].contains("typ relay"));
    assert!(
        !candidates
            .iter()
            .any(|candidate| candidate.contains("typ host"))
    );
}

#[test]
fn the_zero_configuration_gathers_no_host_candidate() {
    let (mut peer, observer) = peer();
    assert_eq!(
        peer.configuration().ice_transport_policy,
        IceTransportPolicy::Relay
    );

    let offer = peer
        .create_offer(OfferOptions::default())
        .expect("an offer");
    peer.set_local_description(offer).expect("a local offer");
    peer.dispatch();

    assert!(
        !observer
            .snapshot()
            .into_iter()
            .any(|event| matches!(event, FakeEvent::IceCandidate(candidate)
                if candidate.candidate.contains("typ host"))),
        "a zero-configuration peer must never gather a host candidate"
    );
}

#[test]
fn the_permissive_policy_gathers_host_and_server_reflexive_candidates() {
    let (mut peer, observer) = peer();
    peer.set_configuration(RtcConfiguration {
        ice_servers: vec![IceServer {
            urls: vec!["stun:stun.example:3478".to_owned()],
            ..Default::default()
        }],
        ..RtcConfiguration::permissive()
    })
    .expect("a STUN configuration");

    let offer = peer
        .create_offer(OfferOptions::default())
        .expect("an offer");
    peer.set_local_description(offer).expect("a local offer");
    peer.dispatch();

    let candidates: Vec<String> = observer
        .snapshot()
        .into_iter()
        .filter_map(|event| match event {
            FakeEvent::IceCandidate(candidate) => Some(candidate.candidate),
            _ => None,
        })
        .collect();
    assert_eq!(candidates.len(), 2);
    assert!(candidates[0].contains("typ host"));
    assert!(candidates[1].contains("typ srflx"));
}

#[test]
fn stats_are_non_empty_and_can_be_selected_by_track() {
    let (mut peer, _) = peer();
    let track = TrackId::new(3, MediaKind::Video);
    peer.add_track(track, &[]).expect("a sender");

    let first = peer.get_stats(None).expect("stats");
    assert!(first.iter().any(|stat| stat.type_name == "outbound-rtp"));
    let second = peer.get_stats(None).expect("stats again");
    assert!(second[0].timestamp > first[0].timestamp);

    let selected = peer.get_stats(Some(track)).expect("selected stats");
    assert!(selected.iter().all(|stat| {
        stat.type_name != "outbound-rtp"
            || stat.values.get("trackIdentifier") == Some(&RtcStatsValue::Unsigned(3))
    }));

    let missing = peer
        .get_stats(Some(TrackId::new(99, MediaKind::Audio)))
        .expect("stats of a track that has no sender");
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].type_name, "peer-connection");
}

#[test]
fn incoming_tracks_and_channels_reach_the_observer() {
    let (mut peer, observer) = peer();
    let transceiver = peer.simulate_remote_track(MediaKind::Video, &["camera"]);
    peer.dispatch();
    assert!(
        observer
            .snapshot()
            .contains(&FakeEvent::Track(ReceivedTrack {
                transceiver,
                track: TrackId::new(1000, MediaKind::Video),
                streams: vec!["camera".to_owned()],
            }))
    );

    let channel = peer.simulate_incoming_data_channel(DataChannelInit {
        label: "remote-chat".to_owned(),
        ..Default::default()
    });
    peer.dispatch();
    assert!(
        observer
            .snapshot()
            .contains(&FakeEvent::DataChannel(channel))
    );
}

#[test]
fn a_candidate_needs_a_remote_description_and_moves_the_ice_state() {
    let (mut peer, _) = peer();
    assert!(peer.add_ice_candidate(IceCandidateInit::default()).is_err());

    let offer = peer
        .create_offer(OfferOptions::default())
        .expect("an offer");
    peer.set_remote_description(offer).expect("a remote offer");

    peer.add_ice_candidate(IceCandidateInit {
        candidate: "candidate:1 1 udp 1 192.0.2.1 1 typ host".to_owned(),
        ..Default::default()
    })
    .expect("a candidate");
    assert_eq!(peer.ice_connection_state(), IceConnectionState::Checking);

    peer.add_ice_candidate(IceCandidateInit::default())
        .expect("end of candidates");
    assert_eq!(peer.ice_connection_state(), IceConnectionState::Connected);
}

#[test]
fn a_stopped_transceiver_sends_nothing() {
    let (mut peer, _) = peer();
    let transceiver = peer
        .add_transceiver(MediaKind::Audio.into(), TransceiverInit::default())
        .expect("a transceiver");
    peer.stop_transceiver(transceiver).expect("a stop");
    assert_eq!(peer.is_transceiver_stopped(transceiver), Some(true));
}

#[test]
fn a_closed_peer_refuses_everything() {
    let (mut peer, _) = peer();
    peer.close();
    assert!(peer.create_offer(OfferOptions::default()).is_err());
    assert!(
        peer.add_transceiver(MediaKind::Audio.into(), TransceiverInit::default())
            .is_err()
    );
    assert!(peer.get_stats(None).is_err());
}

#[test]
fn close_is_silent_and_releases_the_observer() {
    let (observer, calls) = SharedObserver::new();
    let observer = Arc::new(observer);
    let weak = Arc::downgrade(&observer);
    let mut peer = FakePeerBackend::new(observer);

    peer.add_transceiver(MediaKind::Audio.into(), TransceiverInit::default())
        .expect("a transceiver");
    peer.close();
    peer.dispatch();

    assert!(
        weak.upgrade().is_none(),
        "close must release the backend's observer reference"
    );
    assert!(
        calls.lock().unwrap().is_empty(),
        "notifications queued before close must be dropped, not delivered after it"
    );
}

#[test]
fn dropping_without_close_releases_the_observer() {
    let observer = Arc::new(RecordingObserver::default());
    let weak = Arc::downgrade(&observer);
    let mut peer = FakePeerBackend::new(observer);
    peer.add_transceiver(MediaKind::Audio.into(), TransceiverInit::default())
        .expect("a transceiver");

    drop(peer);

    assert!(
        weak.upgrade().is_none(),
        "dropping must release the backend's observer reference"
    );
}

/// Calls back into the peer from `on_negotiation_needed`, once.
struct SharedObserver {
    calls: Arc<Mutex<Vec<String>>>,
    peer: Mutex<Option<Weak<Mutex<FakePeerBackend>>>>,
    reentered: AtomicBool,
}

impl SharedObserver {
    fn new() -> (Self, Arc<Mutex<Vec<String>>>) {
        let calls = Arc::new(Mutex::new(Vec::new()));
        (
            SharedObserver {
                calls: calls.clone(),
                peer: Mutex::new(None),
                reentered: AtomicBool::new(false),
            },
            calls,
        )
    }
}

impl PeerObserver for SharedObserver {
    fn on_negotiation_needed(&self) {
        self.calls
            .lock()
            .unwrap()
            .push("negotiation-needed".to_owned());
        if self.reentered.swap(true, Ordering::SeqCst) {
            return;
        }
        let peer = self.peer.lock().unwrap().clone();
        let Some(peer) = peer.and_then(|weak| weak.upgrade()) else {
            return;
        };
        peer.lock()
            .unwrap()
            .add_transceiver(MediaKind::Audio.into(), TransceiverInit::default())
            .expect("a re-entrant transceiver");
    }

    fn on_ice_candidate(&self, candidate: IceCandidateInit) {
        self.calls
            .lock()
            .unwrap()
            .push(format!("ice:{}", candidate.candidate));
    }

    fn on_track(&self, track: ReceivedTrack) {
        self.calls
            .lock()
            .unwrap()
            .push(format!("track:{}", track.track.id()));
    }

    fn on_data_channel(&self, channel: DataChannelId) {
        self.calls
            .lock()
            .unwrap()
            .push(format!("channel:{channel}"));
    }
}

#[test]
fn a_callback_can_call_back_into_the_peer() {
    let (observer, calls) = SharedObserver::new();
    let observer = Arc::new(observer);
    let peer = Arc::new(Mutex::new(FakePeerBackend::new(observer.clone())));
    *observer.peer.lock().unwrap() = Some(Arc::downgrade(&peer));

    peer.lock()
        .unwrap()
        .add_transceiver(MediaKind::Audio.into(), TransceiverInit::default())
        .expect("a transceiver");
    // The callback re-enters; if the fake delivered from inside a `&mut self` method (or
    // held the lock while calling) this would deadlock or panic instead of finishing.
    dispatch_shared(&peer);

    assert_eq!(
        calls.lock().unwrap().as_slice(),
        ["negotiation-needed", "negotiation-needed"]
    );
    assert_eq!(peer.lock().unwrap().transceiver_count(), 2);
}
