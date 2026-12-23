// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! Backend-generic contract tests: every assertion is a sentence from `servo-media-webrtc`'s
//! `peer.rs`, not from the fake. A second backend runs [`contract`] with its own factory.

use std::sync::Arc;

use mercury_webrtc::datachannel::{DataChannelInit, DataChannelMessage, DataChannelState};
use mercury_webrtc::fake::{FakePeerBackend, RecordingObserver};
use mercury_webrtc::peer::{
    AnswerOptions, IceCandidateInit, IceTransportPolicy, MediaKind, OfferOptions, PeerBackend,
    PeerError, PeerObserver, RtcConfiguration, SignalingState, TransceiverInit,
};

fn fake() -> (Box<dyn PeerBackend>, Arc<RecordingObserver>) {
    let observer = Arc::new(RecordingObserver::default());
    (Box::new(FakePeerBackend::new(observer.clone())), observer)
}

fn assert_send<T: Send>() {}
fn assert_send_sync<T: Send + Sync + ?Sized>() {}

#[test]
fn the_backend_is_send_and_the_observer_is_send_sync() {
    assert_send::<Box<dyn PeerBackend>>();
    assert_send_sync::<dyn PeerObserver>();
}

/// The contract, as `peer.rs` documents it. Only the trait surface is used.
fn contract(factory: fn() -> (Box<dyn PeerBackend>, Arc<RecordingObserver>)) {
    // A fresh peer is stable.
    let (mut peer, _) = factory();
    assert_eq!(peer.signaling_state(), SignalingState::Stable);

    // createAnswer needs a remote offer.
    assert!(matches!(
        peer.create_answer(AnswerOptions::default()),
        Err(PeerError::InvalidState(_))
    ));

    // addIceCandidate needs a remote description.
    assert!(matches!(
        peer.add_ice_candidate(IceCandidateInit::default()),
        Err(PeerError::InvalidState(_))
    ));

    // An offer and an answer settle both ends to Stable.
    let (mut caller, _) = factory();
    let (mut callee, _) = factory();
    let offer = caller
        .create_offer(OfferOptions::default())
        .expect("an offer");
    caller
        .set_local_description(offer.clone())
        .expect("a local offer");
    assert_eq!(caller.signaling_state(), SignalingState::HaveLocalOffer);
    callee
        .set_remote_description(offer)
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

    // A data channel's info is what it was created with, and a send before it is open is
    // InvalidState.
    let channel = peer
        .create_data_channel(DataChannelInit {
            label: "chat".to_owned(),
            protocol: "json".to_owned(),
            ordered: false,
            max_retransmits: Some(2),
            negotiated: true,
            id: Some(5),
            ..Default::default()
        })
        .expect("a data channel");
    let info = peer.data_channel_info(channel).expect("the channel's info");
    assert_eq!(info.label, "chat");
    assert_eq!(info.protocol, "json");
    assert!(!info.ordered);
    assert_eq!(info.max_retransmits, Some(2));
    assert!(info.negotiated);
    assert_eq!(info.id, Some(5));
    assert!(matches!(
        peer.data_channel_state(channel),
        Some(DataChannelState::Connecting)
    ));
    assert!(matches!(
        peer.send_data_channel_message(channel, DataChannelMessage::Text("early".to_owned())),
        Err(PeerError::InvalidState(_))
    ));

    // close stops everything.
    peer.close();
    assert!(matches!(
        peer.create_offer(OfferOptions::default()),
        Err(PeerError::InvalidState(_))
    ));
    assert!(matches!(
        peer.add_transceiver(MediaKind::Audio.into(), TransceiverInit::default()),
        Err(PeerError::InvalidState(_))
    ));
    assert!(matches!(
        peer.get_stats(None),
        Err(PeerError::InvalidState(_))
    ));
}

#[test]
fn the_fake_satisfies_the_backend_contract() {
    contract(fake);
}

#[test]
fn dropping_a_backend_releases_its_observer() {
    let (peer, observer) = fake();
    let weak = Arc::downgrade(&observer);
    drop(observer);
    drop(peer);
    assert!(
        weak.upgrade().is_none(),
        "a dropped backend must release the observer"
    );
}

#[test]
fn the_default_configuration_fails_closed() {
    assert_eq!(
        RtcConfiguration::default().ice_transport_policy,
        IceTransportPolicy::Relay
    );
    assert_eq!(IceTransportPolicy::default(), IceTransportPolicy::Relay);
    assert_eq!(
        RtcConfiguration::permissive().ice_transport_policy,
        IceTransportPolicy::All
    );
}
