/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: A11Y-2 (EE8). New file: `ariaNotify()` for Element and Document, from the W3C ARIA
// draft's ARIANotifyMixin (Baseline 2026). The implementation is in
// `dom/document/accessibility_notify.rs`; announcements become transient live nodes.
/*
 * The origin of this IDL file is
 * https://w3c.github.io/aria/#dom-window-arianotify
 *
 * Copyright © 2012 W3C® (MIT, ERCIM, Keio), All Rights Reserved. W3C
 * liability, trademark and document use rules apply.
 */

// Mercury: A11Y-2 EE8. New file (the W3C ARIA draft's ARIANotifyMixin; upstream Servo 0.8 has none).
interface mixin ARIANotifyMixin {
  undefined ariaNotify(DOMString announcement, optional AriaNotifyOptions options = {});
};

dictionary AriaNotifyOptions {
  AriaNotifyPriority priority = "normal";
};

enum AriaNotifyPriority {
  "normal",
  "high"
};

Element includes ARIANotifyMixin;
Document includes ARIANotifyMixin;
