/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: A11Y-2 EE8. New file: the ARIA draft's ARIANotifyMixin (`ariaNotify()`).
/*
 * The origin of this IDL file is the ARIA draft's ARIANotifyMixin:
 * https://w3c.github.io/aria/#ARIANotifyMixin
 * (Baseline 2026; `ariaNotify` is on Element and Document.)
 */

enum AriaNotifyPriority { "normal", "high" };

dictionary AriaNotifyOptions {
  AriaNotifyPriority priority = "normal";
};

interface mixin ARIANotifyMixin {
  undefined ariaNotify(DOMString announcement, optional AriaNotifyOptions options = {});
};

Element includes ARIANotifyMixin;
Document includes ARIANotifyMixin;
