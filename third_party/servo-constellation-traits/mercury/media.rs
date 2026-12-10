/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: this file belongs to the media lane. Add variants (and the payload types they need) here
// only, never in another lane's file or in a shared enum.

use std::collections::HashMap;
use std::fmt;
use std::hash::Hash;

use embedder_traits::{MediaSessionEvent, MediaSessionPlaybackState};
use serde::{Deserialize, Serialize};
use strum::IntoStaticStr;

/// Messages from a script thread to the constellation for the `media` lane.
///
/// The lane covers MSE, EME, autoplay, capture and WebRTC. Empty until it adds its variants.
/// `Debug` prints only the variant name, never a payload.
#[derive(Deserialize, IntoStaticStr, Serialize)]
pub enum MediaScriptMsg {}

impl fmt::Debug for MediaScriptMsg {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let variant: &'static str = self.into();
        write!(formatter, "{variant}")
    }
}

/// Messages from the embedding layer to the constellation for the `media` lane.
///
/// The lane covers MSE, EME, autoplay, capture and WebRTC. Empty until it adds its variants.
/// `Debug` prints only the variant name, never a payload.
#[derive(IntoStaticStr)]
pub enum MediaEmbedderMsg {}

impl fmt::Debug for MediaEmbedderMsg {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let variant: &'static str = self.into();
        write!(formatter, "{variant}")
    }
}

/// The active media session of each web view, keyed by web view.
///
/// Upstream `servo-constellation` keeps one active session for all web views: the pipeline that
/// last sent a forwarded event. That makes an action from one web view reach another web view's
/// page. This map keeps the same last-sender state per web view instead.
pub struct MediaSessions<View, Pipeline> {
    active: HashMap<View, Pipeline>,
}

impl<View, Pipeline> Default for MediaSessions<View, Pipeline> {
    fn default() -> Self {
        Self {
            active: HashMap::new(),
        }
    }
}

impl<View: Copy + Eq + Hash, Pipeline: Copy + Eq> MediaSessions<View, Pipeline> {
    /// Record `event` from `pipeline` in `view`; returns whether the embedder should receive it.
    ///
    /// The filter is upstream's, applied to one web view at a time: a playback-state change other
    /// than `Playing` or `Paused` is dropped only when that web view already has a session. Every
    /// other event is forwarded and makes its sender the web view's session.
    pub fn note_event(
        &mut self,
        view: View,
        pipeline: Pipeline,
        event: &MediaSessionEvent,
    ) -> bool {
        let has_session = self.active.contains_key(&view);
        let dropped = has_session
            && matches!(
                event,
                MediaSessionEvent::PlaybackStateChange(state)
                    if !matches!(
                        state,
                        MediaSessionPlaybackState::Playing | MediaSessionPlaybackState::Paused
                    )
            );
        if dropped {
            return false;
        }
        self.active.insert(view, pipeline);
        true
    }

    /// The pipeline an action for `view` goes to, if the web view has a session.
    pub fn action_target(&self, view: View) -> Option<Pipeline> {
        self.active.get(&view).copied()
    }

    /// Forget a pipeline that closed, leaving every other web view's session.
    pub fn forget_pipeline(&mut self, pipeline: Pipeline) {
        self.active.retain(|_, active| *active != pipeline);
    }
}

#[cfg(test)]
mod media_session_tests {
    use embedder_traits::{MediaMetadata, MediaPositionState};

    use super::*;

    fn playback(state: MediaSessionPlaybackState) -> MediaSessionEvent {
        MediaSessionEvent::PlaybackStateChange(state)
    }

    fn playing() -> MediaSessionEvent {
        playback(MediaSessionPlaybackState::Playing)
    }

    fn paused() -> MediaSessionEvent {
        playback(MediaSessionPlaybackState::Paused)
    }

    fn none() -> MediaSessionEvent {
        playback(MediaSessionPlaybackState::None_)
    }

    fn metadata() -> MediaSessionEvent {
        MediaSessionEvent::SetMetadata(MediaMetadata::new("a title".to_owned()))
    }

    #[test]
    fn each_web_view_routes_actions_to_its_own_session() {
        let mut sessions = MediaSessions::default();
        assert!(sessions.note_event(1u32, 10u64, &playing()));
        assert!(sessions.note_event(2u32, 20u64, &playing()));
        assert_eq!(sessions.action_target(1), Some(10));
        assert_eq!(sessions.action_target(2), Some(20));
    }

    #[test]
    fn another_web_views_session_does_not_hide_this_views_first_event() {
        let mut sessions = MediaSessions::default();
        assert!(sessions.note_event(1u32, 10u64, &playing()));
        // Upstream has one session for all web views and would drop this event.
        assert!(sessions.note_event(2u32, 20u64, &none()));
        assert_eq!(sessions.action_target(2), Some(20));
    }

    #[test]
    fn a_non_playback_state_is_dropped_only_in_the_web_view_that_has_a_session() {
        let mut sessions = MediaSessions::default();
        assert!(sessions.note_event(1u32, 10u64, &playing()));
        assert!(!sessions.note_event(1u32, 10u64, &none()));
        assert!(sessions.note_event(2u32, 20u64, &none()));
        assert_eq!(sessions.action_target(1), Some(10));
        assert_eq!(sessions.action_target(2), Some(20));
    }

    #[test]
    fn paused_and_playing_are_never_dropped() {
        let mut sessions = MediaSessions::default();
        assert!(sessions.note_event(1u32, 10u64, &playing()));
        assert!(sessions.note_event(1u32, 10u64, &paused()));
    }

    #[test]
    fn metadata_and_position_make_their_sender_active() {
        let mut sessions = MediaSessions::default();
        assert!(sessions.note_event(1u32, 10u64, &metadata()));
        assert_eq!(sessions.action_target(1), Some(10));
        let position = MediaSessionEvent::SetPositionState(MediaPositionState::new(4.0, 1.0, 2.5));
        assert!(sessions.note_event(1u32, 11u64, &position));
        assert_eq!(sessions.action_target(1), Some(11));
    }

    #[test]
    fn a_new_document_replaces_the_web_views_previous_session() {
        let mut sessions = MediaSessions::default();
        assert!(sessions.note_event(1u32, 10u64, &playing()));
        assert!(sessions.note_event(1u32, 11u64, &metadata()));
        assert_eq!(sessions.action_target(1), Some(11));
    }

    #[test]
    fn forgetting_a_closed_pipeline_leaves_other_views_alone() {
        let mut sessions = MediaSessions::default();
        assert!(sessions.note_event(1u32, 10u64, &playing()));
        assert!(sessions.note_event(2u32, 20u64, &playing()));
        sessions.forget_pipeline(10);
        assert_eq!(sessions.action_target(1), None);
        assert_eq!(sessions.action_target(2), Some(20));
    }

    #[test]
    fn forgetting_an_old_pipeline_keeps_the_newer_one() {
        let mut sessions = MediaSessions::default();
        assert!(sessions.note_event(1u32, 10u64, &playing()));
        assert!(sessions.note_event(1u32, 11u64, &metadata()));
        sessions.forget_pipeline(10);
        assert_eq!(sessions.action_target(1), Some(11));
    }

    #[test]
    fn an_action_for_a_web_view_with_no_session_has_no_target() {
        let sessions = MediaSessions::<u32, u64>::default();
        assert_eq!(sessions.action_target(7), None);
    }
}
