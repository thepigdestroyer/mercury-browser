// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! What the downloads list shows for each download: its status line, its progress bar and the
//! buttons it offers.

use super::format::{amount, is_unsafe_to_open, progress_line};
use super::model::{Item, ItemState};

/// No progress bar.
pub(crate) const NO_BAR: f32 = -1.0;
/// A bar without a known size.
pub(crate) const INDETERMINATE_BAR: f32 = 2.0;

/// The buttons a download offers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Actions {
    pub(crate) open: bool,
    pub(crate) show: bool,
    pub(crate) cancel: bool,
    pub(crate) resume: bool,
    pub(crate) retry: bool,
    pub(crate) remove: bool,
    /// Keep a dangerous download (the warning is answered).
    pub(crate) keep: bool,
    /// Discard it and delete its file.
    pub(crate) discard: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ItemView {
    pub(crate) guid: String,
    pub(crate) name: String,
    pub(crate) status: String,
    /// 0 to 1, `NO_BAR` or `INDETERMINATE_BAR`.
    pub(crate) progress: f32,
    pub(crate) failed: bool,
    /// Shown in the warning colour: a dangerous download awaiting an answer.
    pub(crate) warning: bool,
    /// The file can be dragged out of the list (set by the caller, which can see the disk).
    pub(crate) can_drag: bool,
    pub(crate) actions: Actions,
}

pub(crate) fn item_view(item: &Item) -> ItemView {
    let fraction = || match item.total {
        Some(total) if total > 0 => (item.received.min(total) as f64 / total as f64) as f32,
        _ => INDETERMINATE_BAR,
    };
    // A dangerous download that is no longer running is only kept or discarded; its Open and
    // Remove wait for Keep.
    if let Some(danger) = &item.danger
        && !item.is_active()
    {
        let status = match danger {
            mercury_downloads::safety::Danger::Executable => {
                "Dangerous file: it can run code".to_owned()
            }
            mercury_downloads::safety::Danger::Listed(reason) => {
                format!("May be dangerous: {reason}")
            }
        };
        return ItemView {
            guid: item.guid.clone(),
            name: item.file_name.clone(),
            status,
            progress: NO_BAR,
            failed: false,
            warning: true,
            can_drag: false,
            actions: Actions {
                keep: true,
                discard: true,
                show: item.file_exists && item.target_path.is_some(),
                ..Actions::default()
            },
        };
    }
    let (status, progress, actions) = match item.state {
        ItemState::Starting => (
            "Starting…".to_owned(),
            INDETERMINATE_BAR,
            Actions {
                cancel: true,
                ..Actions::default()
            },
        ),
        ItemState::InProgress => (
            progress_line(item.received, item.total, item.bytes_per_second),
            fraction(),
            Actions {
                cancel: true,
                ..Actions::default()
            },
        ),
        ItemState::Complete if item.file_exists => {
            let mut status = mercury_downloads::format_bytes(item.received);
            if let Some(host) = url::Url::parse(&item.url)
                .ok()
                .and_then(|url| url.host_str().map(str::to_owned))
            {
                status.push_str(" — ");
                status.push_str(&host);
            }
            let executable = item.target_path.as_deref().is_some_and(is_unsafe_to_open);
            (
                status,
                NO_BAR,
                Actions {
                    open: !executable,
                    show: true,
                    remove: true,
                    ..Actions::default()
                },
            )
        }
        ItemState::Complete => (
            "Moved, changed or deleted".to_owned(),
            NO_BAR,
            retry_or_remove(item.can_retry),
        ),
        ItemState::Cancelled => (
            "Cancelled".to_owned(),
            NO_BAR,
            retry_or_remove(item.can_retry),
        ),
        ItemState::Interrupted { resumable: true } => (
            format!("Interrupted — {}", amount(item.received, item.total)),
            match fraction() {
                INDETERMINATE_BAR => NO_BAR,
                fraction => fraction,
            },
            Actions {
                resume: true,
                cancel: true,
                remove: true,
                ..Actions::default()
            },
        ),
        ItemState::Interrupted { resumable: false } => (
            match &item.error {
                // A note (a download that could not start) is its own sentence.
                Some(error) if !item.can_retry => error.clone(),
                Some(error) => format!("Failed — {error}"),
                None => "Failed".to_owned(),
            },
            NO_BAR,
            retry_or_remove(item.can_retry),
        ),
    };
    let mut status = status;
    if item.insecure {
        status.push_str(" · from an insecure site");
    }
    ItemView {
        guid: item.guid.clone(),
        name: item.file_name.clone(),
        status,
        progress,
        failed: item.state == ItemState::Interrupted { resumable: false },
        warning: false,
        can_drag: false,
        actions,
    }
}

fn retry_or_remove(can_retry: bool) -> Actions {
    Actions {
        retry: can_retry,
        remove: true,
        ..Actions::default()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Instant;

    use mercury_downloads::{DownloadEvent, DownloadId};
    use mercury_store::{DownloadRecord, DownloadRecordId, DownloadState};

    use super::*;
    use crate::downloads::model::{DownloadList, NewItem};

    fn list_with(state: DownloadState, target: &str, exists: bool) -> DownloadList {
        let mut list = DownloadList::default();
        list.merge_records(
            vec![DownloadRecord {
                id: DownloadRecordId(1),
                guid: "g".into(),
                url: "https://files.example.com/x".into(),
                final_url: None,
                referrer: None,
                target_path: target.into(),
                temp_path: Some(format!("{target}.part")),
                mime_type: None,
                total_bytes: Some(2048),
                received_bytes: 1024,
                state,
                error: Some("the server answered HTTP 404 Not Found".into()),
                etag: Some("\"e\"".into()),
                last_modified: None,
                started_at_ms: 1,
                ended_at_ms: Some(2),
            }],
            |_| {
                exists.then_some(crate::downloads::model::FileFacts {
                    regular: true,
                    len: 1024,
                    id: (1, 1),
                })
            },
        );
        list
    }

    #[test]
    fn a_running_download_shows_its_progress_and_can_be_cancelled() {
        let mut list = DownloadList::default();
        list.begin(NewItem {
            guid: "g".into(),
            url: "https://example.com/a.zip".into(),
            referrer: None,
            name_guess: "a.zip".into(),
            transfer: DownloadId(1),
            started_at_ms: 1,
            suggested_name: None,
            refetched: false,
            assessment: mercury_downloads::safety::Assessment::default(),
            open_when_finished: false,
        });
        let starting = item_view(&list.items()[0]);
        assert_eq!(starting.status, "Starting…");
        assert_eq!(starting.progress, INDETERMINATE_BAR);
        assert_eq!(
            starting.actions,
            Actions {
                cancel: true,
                ..Actions::default()
            }
        );

        let now = Instant::now();
        list.apply(
            DownloadEvent::Started {
                id: DownloadId(1),
                file_name: "a.zip".into(),
                target_path: PathBuf::from("/dl/a.zip"),
                partial_path: PathBuf::from("/dl/a.zip.part"),
                total_bytes: Some(4096),
                mime_type: None,
                final_url: url::Url::parse("https://example.com/a.zip").unwrap(),
                etag: None,
                last_modified: None,
                attachment: false,
            },
            now,
        );
        list.apply(
            DownloadEvent::Progress {
                id: DownloadId(1),
                received_bytes: 1024,
                total_bytes: Some(4096),
                bytes_per_second: 1024,
            },
            now,
        );
        let running = item_view(&list.items()[0]);
        assert_eq!(running.status, "1.0 KB of 4.0 KB — 1.0 KB/s, 3 s left");
        assert_eq!(running.progress, 0.25);
        assert!(running.actions.cancel && !running.actions.remove);
    }

    #[test]
    fn a_complete_download_can_be_opened_shown_and_removed() {
        let list = list_with(DownloadState::Complete, "/dl/report.pdf", true);
        let view = item_view(&list.items()[0]);
        assert_eq!(view.name, "report.pdf");
        assert_eq!(view.status, "1.0 KB — files.example.com");
        assert_eq!(view.progress, NO_BAR);
        assert!(!view.failed);
        assert_eq!(
            view.actions,
            Actions {
                open: true,
                show: true,
                remove: true,
                ..Actions::default()
            }
        );
    }

    #[test]
    fn a_program_is_never_one_click_from_running() {
        let list = list_with(DownloadState::Complete, "/dl/Setup.pkg", true);
        let actions = item_view(&list.items()[0]).actions;
        assert!(!actions.open);
        assert!(actions.show);
    }

    #[test]
    fn a_deleted_file_can_only_be_downloaded_again_or_removed() {
        let list = list_with(DownloadState::Complete, "/dl/report.pdf", false);
        let view = item_view(&list.items()[0]);
        assert_eq!(view.status, "Moved, changed or deleted");
        assert_eq!(
            view.actions,
            Actions {
                retry: true,
                remove: true,
                ..Actions::default()
            }
        );
    }

    #[test]
    fn interrupted_cancelled_and_failed_downloads() {
        let list = list_with(DownloadState::Interrupted, "/dl/big.iso", true);
        let view = item_view(&list.items()[0]);
        assert_eq!(view.status, "Interrupted — 1.0 KB of 2.0 KB");
        assert_eq!(view.progress, 0.5);
        assert_eq!(
            view.actions,
            Actions {
                resume: true,
                cancel: true,
                remove: true,
                ..Actions::default()
            }
        );

        let list = list_with(DownloadState::Interrupted, "/dl/big.iso", false);
        let view = item_view(&list.items()[0]);
        assert_eq!(
            view.status,
            "Failed — the server answered HTTP 404 Not Found"
        );
        assert!(view.failed);
        assert_eq!(
            view.actions,
            Actions {
                retry: true,
                remove: true,
                ..Actions::default()
            }
        );

        let list = list_with(DownloadState::Cancelled, "/dl/big.iso", false);
        let view = item_view(&list.items()[0]);
        assert_eq!(view.status, "Cancelled");
        assert_eq!(
            view.actions,
            Actions {
                retry: true,
                remove: true,
                ..Actions::default()
            }
        );
        let _ = ItemState::Cancelled;
    }

    fn dangerous_list() -> DownloadList {
        use mercury_downloads::safety::{Assessment, Danger};

        let now = Instant::now();
        let mut list = DownloadList::default();
        list.begin(NewItem {
            guid: "d".into(),
            url: "https://example.com/Setup.app".into(),
            referrer: None,
            name_guess: "Setup.app".into(),
            transfer: DownloadId(7),
            started_at_ms: 1,
            suggested_name: None,
            refetched: false,
            assessment: Assessment {
                insecure: false,
                danger: Some(Danger::Executable),
            },
            open_when_finished: false,
        });
        list.apply(
            DownloadEvent::Started {
                id: DownloadId(7),
                file_name: "Setup.app".into(),
                target_path: PathBuf::from("/dl/Setup.app"),
                partial_path: PathBuf::from("/dl/Setup.app.part"),
                total_bytes: Some(5),
                mime_type: None,
                final_url: url::Url::parse("https://example.com/Setup.app").unwrap(),
                etag: None,
                last_modified: None,
                attachment: false,
            },
            now,
        );
        list.apply(
            DownloadEvent::Finished {
                id: DownloadId(7),
                target_path: PathBuf::from("/dl/Setup.app"),
                received_bytes: 5,
            },
            now,
        );
        list
    }

    #[test]
    fn a_dangerous_download_shows_keep_and_discard_instead_of_open_or_remove() {
        let list = dangerous_list();
        let view = item_view(&list.items()[0]);
        assert!(view.warning);
        assert_eq!(view.status, "Dangerous file: it can run code");
        assert_eq!(
            view.actions,
            Actions {
                keep: true,
                discard: true,
                show: true,
                ..Actions::default()
            }
        );
        assert!(!view.actions.open && !view.actions.remove);
    }

    #[test]
    fn an_insecure_source_is_said_in_the_status_line() {
        use mercury_downloads::safety::Assessment;

        let mut list = DownloadList::default();
        list.begin(NewItem {
            guid: "i".into(),
            url: "http://example.com/a.zip".into(),
            referrer: None,
            name_guess: "a.zip".into(),
            transfer: DownloadId(8),
            started_at_ms: 1,
            suggested_name: None,
            refetched: false,
            assessment: Assessment {
                insecure: true,
                danger: None,
            },
            open_when_finished: false,
        });
        let view = item_view(&list.items()[0]);
        assert_eq!(view.status, "Starting… · from an insecure site");
        assert!(!view.warning);
    }
}
