// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Web platform features: the engine's media state, and where its commands go.

use crate::TabId;

/// What the engine last said about a page's media: from Servo's media session, which every
/// `<audio>` and `<video>` element reports to, whether or not the page uses the Media Session API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MediaPlaybackState {
    #[default]
    None,
    Playing,
    Paused,
}

/// The page's media metadata. Servo reports no artwork.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MediaMetadata {
    pub title: String,
    pub artist: String,
    pub album: String,
}

/// Seconds as the engine reported them. Compared bit for bit, so an infinite or NaN duration
/// still equals itself.
#[derive(Debug, Clone, Copy)]
pub struct MediaPosition {
    duration: f64,
    playback_rate: f64,
    position: f64,
}

impl MediaPosition {
    pub const fn new(duration: f64, playback_rate: f64, position: f64) -> Self {
        Self {
            duration,
            playback_rate,
            position,
        }
    }

    pub const fn duration(&self) -> f64 {
        self.duration
    }

    pub const fn playback_rate(&self) -> f64 {
        self.playback_rate
    }

    pub const fn position(&self) -> f64 {
        self.position
    }

    fn bits(&self) -> [u64; 3] {
        [
            self.duration.to_bits(),
            self.playback_rate.to_bits(),
            self.position.to_bits(),
        ]
    }
}

impl PartialEq for MediaPosition {
    fn eq(&self, other: &Self) -> bool {
        self.bits() == other.bits()
    }
}

impl Eq for MediaPosition {}

/// What a look into the page's top-level document found: media elements that are playing
/// (in the document, its open shadow roots, and elements outside the document that played
/// since the first probe), how many of those are neither muted nor at volume 0, whether the
/// page has places the probe cannot look into (frames), and whether the fullscreen element is
/// (or holds a playing) video.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MediaProbe {
    pub playing: u32,
    pub audible: u32,
    pub unseen: bool,
    pub fullscreen_video: bool,
}

/// A Media Session action, as media keys and the system's Now Playing controls send them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaSessionAction {
    Play,
    Pause,
    PreviousTrack,
    NextTrack,
    SeekBackward,
    SeekForward,
    Stop,
}

/// One tab in the browser's media controls: a tab whose media is playing, as the panel lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaOverviewEntry {
    pub tab_id: TabId,
    /// The page's media title when it gave one, else the page's title.
    pub title: String,
    /// The site the tab shows, as the address bar names it ("example.com"); empty if unknown.
    pub site: String,
    /// The tab's media can be heard: playing, not muted, and not shown to be silent.
    pub audible: bool,
    /// The user muted the tab.
    pub muted: bool,
}

/// The tab strip's sound indicator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabAudio {
    Silent,
    Playing,
    /// The user muted the tab; shown whether or not it plays, so it can be unmuted.
    Muted,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MediaState {
    playback: MediaPlaybackState,
    metadata: Option<MediaMetadata>,
    position: Option<MediaPosition>,
    probe: Option<MediaProbe>,
    /// Media of the current document has played. Until then a `Paused` is either GStreamer
    /// preparing an element or the previous document's elements being torn down (Servo does not
    /// say which document an event comes from), and neither is a session to show.
    played: bool,
}

impl MediaState {
    pub const fn playback(&self) -> MediaPlaybackState {
        self.playback
    }

    pub fn metadata(&self) -> Option<&MediaMetadata> {
        self.metadata.as_ref()
    }

    pub const fn position(&self) -> Option<MediaPosition> {
        self.position
    }

    pub const fn probe(&self) -> Option<MediaProbe> {
        self.probe
    }

    pub const fn is_playing(&self) -> bool {
        matches!(self.playback, MediaPlaybackState::Playing)
    }

    /// Playing, and not shown to be silenced. Only a probe that found playing media, all of it
    /// muted, and nowhere else media could be (no frames), makes playing media silent: a tab
    /// that makes sound must never hide, so anything the probe cannot account for counts as
    /// audible, as does media not probed yet.
    pub fn is_audible(&self) -> bool {
        self.is_playing()
            && self
                .probe
                .is_none_or(|probe| probe.playing == 0 || probe.audible > 0 || probe.unseen)
    }

    /// Playing, with a probe that heard it: an audible element, or nothing playing in sight
    /// (the sound is in a frame or elsewhere out of reach). Unlike `is_audible`, frames alone
    /// are no evidence, so a muted background video never takes the media keys.
    pub fn has_audible_evidence(&self) -> bool {
        self.is_playing()
            && self
                .probe
                .is_some_and(|probe| probe.audible > 0 || probe.playing == 0)
    }

    pub fn plays_fullscreen_video(&self) -> bool {
        self.is_playing() && self.probe.is_some_and(|probe| probe.fullscreen_video)
    }

    pub(crate) fn set_playback(&mut self, playback: MediaPlaybackState) {
        match playback {
            MediaPlaybackState::None => *self = Self::default(),
            MediaPlaybackState::Playing => {
                self.playback = playback;
                self.played = true;
            }
            MediaPlaybackState::Paused if self.played => self.playback = playback,
            MediaPlaybackState::Paused => {}
        }
    }

    pub(crate) fn set_metadata(&mut self, metadata: MediaMetadata) {
        self.metadata = Some(metadata);
    }

    pub(crate) fn set_position(&mut self, position: MediaPosition) {
        self.position = Some(position);
    }

    pub(crate) fn set_probe(&mut self, probe: MediaProbe) {
        self.probe = Some(probe);
    }
}

#[cfg(test)]
mod tests {
    use crate::{BrowserEvent, BrowserState, MediaMetadata, MediaPlaybackState, TabId};

    const TAB: TabId = TabId::new(7);

    fn state_playing() -> BrowserState {
        let mut state = BrowserState::default();
        state.apply(BrowserEvent::AddressChanged {
            url: "https://song.test/watch/1".to_owned(),
        });
        state.apply(BrowserEvent::PageTitleChanged {
            title: Some("A song - song.test".to_owned()),
        });
        state.apply(BrowserEvent::MediaPlaybackChanged {
            state: MediaPlaybackState::Playing,
        });
        state
    }

    #[test]
    fn a_playing_tab_is_listed_with_the_page_title_when_media_gives_none() {
        let entry = state_playing()
            .media_overview_entry(TAB)
            .expect("a playing tab is listed");
        assert_eq!(entry.tab_id, TAB);
        assert_eq!(entry.title, "A song - song.test");
        assert_eq!(entry.site, "song.test");
        assert!(entry.audible && !entry.muted);
    }

    #[test]
    fn the_media_title_wins_over_the_page_title_and_blank_ones_do_not() {
        let mut state = state_playing();
        let metadata = |title: &str| BrowserEvent::MediaMetadataChanged {
            metadata: MediaMetadata {
                title: title.to_owned(),
                artist: "An artist".to_owned(),
                album: String::new(),
            },
        };
        state.apply(metadata("The media title"));
        assert_eq!(
            state.media_overview_entry(TAB).map(|entry| entry.title),
            Some("The media title".to_owned())
        );
        state.apply(metadata("   "));
        assert_eq!(
            state.media_overview_entry(TAB).map(|entry| entry.title),
            Some("A song - song.test".to_owned())
        );
    }

    #[test]
    fn a_muted_tab_is_listed_as_muted_and_not_audible() {
        let mut state = state_playing();
        state.apply(BrowserEvent::MediaProbed {
            probe: crate::MediaProbe {
                playing: 1,
                audible: 1,
                unseen: false,
                fullscreen_video: false,
            },
        });
        state.set_audio_muted(true);

        let entry = state.media_overview_entry(TAB).expect("still listed");
        assert!(entry.muted);
        assert!(!entry.audible, "a muted tab makes no sound");
    }

    #[test]
    fn a_paused_or_stopped_tab_is_not_listed() {
        let mut state = state_playing();
        state.apply(BrowserEvent::MediaPlaybackChanged {
            state: MediaPlaybackState::Paused,
        });
        assert_eq!(state.media_overview_entry(TAB), None);

        let mut state = state_playing();
        state.apply(BrowserEvent::MediaPlaybackChanged {
            state: MediaPlaybackState::None,
        });
        assert_eq!(state.media_overview_entry(TAB), None);
    }
}
