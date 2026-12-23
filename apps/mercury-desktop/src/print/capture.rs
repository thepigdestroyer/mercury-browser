// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The real [`PrintHost`]: the tab's [`ServoWebView`], and the capture the session keeps
//! between pumps ([`FullPageCapture`] owns the engine's asynchronous work, so it cannot live
//! in a host that is built afresh for each pump).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use mercury_print::capture::{CaptureConfig, CaptureOutcome, RowSink};
use talaria_core::{BrowserController, TabId};
use talaria_servo::{FullPageCapture, ServoWebView};

use crate::print::window::page_info_of;
use crate::print::{PageInfo, PrintHost};

/// The engine's web views, the browser's state and the session's running capture.
pub(crate) struct EnginePrintHost<'a> {
    pub(crate) views: &'a mut HashMap<TabId, ServoWebView>,
    pub(crate) controller: &'a Rc<RefCell<BrowserController>>,
    pub(crate) capture: &'a mut Option<(TabId, FullPageCapture)>,
}

impl PrintHost for EnginePrintHost<'_> {
    fn start_capture(&mut self, tab: TabId, config: CaptureConfig, sink: Box<dyn RowSink>) -> bool {
        let Some(view) = self.views.get(&tab) else {
            return false;
        };
        *self.capture = Some((tab, view.start_full_page_capture(config, sink)));
        true
    }

    fn pump_capture(&mut self) -> Option<CaptureOutcome> {
        let (_, capture) = self.capture.as_mut()?;
        let status = capture.pump();
        match status {
            talaria_servo::CaptureStatus::Running => None,
            talaria_servo::CaptureStatus::Finished(outcome) => {
                *self.capture = None;
                Some(outcome)
            }
        }
    }

    fn cancel_capture(&mut self) {
        if let Some((_, capture)) = self.capture.as_mut() {
            capture.cancel();
        }
    }

    fn page_info(&self, tab: TabId) -> Option<PageInfo> {
        let view = self.views.get(&tab)?;
        page_info_of(&self.controller.borrow(), tab, view)
    }
}
