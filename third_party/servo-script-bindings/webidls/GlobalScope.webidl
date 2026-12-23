/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// This interface is entirely internal to Servo, and should not be accessible to
// web pages.

// Mercury: ContentScript is the ext lane's content-script global (ext-engine-a, EE21).
[Exposed=(Window,Worker,Worklet,DissimilarOriginWindow,ContentScript
// skip-unless CARGO_FEATURE_DEVTOOLS begin
,DebuggerGlobalScope
// skip-unless CARGO_FEATURE_DEVTOOLS end
),
 Inline]
interface GlobalScope : EventTarget {};
