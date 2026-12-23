/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: this file is Mercury's own (lane ext-engine-a, EE21). The content-script world's
// global: one per (window, extension), in its own compartment of the page's zone
// (third_party/servo-script/dom/contentscriptglobalscope.rs). Its prototype chain reaches the
// page window through a cross-compartment wrapper, so `document`, `fetch`, `setTimeout` and
// every Window-exposed interface work and are created in the page's realm.

[Global=ContentScript, Exposed=ContentScript]
interface ContentScriptGlobalScope: GlobalScope {
};
