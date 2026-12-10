/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */
/*
 * https://dom.spec.whatwg.org/#interface-eventtarget
 */

// Mercury: ContentScript is the ext lane's content-script global (ext-engine-a, EE21).
// `AbortSignal` is `Exposed=*`, so every global a child is exposed in must have its parent too.
[Exposed=(Window,Worker,Worklet,DissimilarOriginWindow,ContentScript
// skip-unless CARGO_FEATURE_DEVTOOLS begin
,DebuggerGlobalScope
// skip-unless CARGO_FEATURE_DEVTOOLS end
)]
interface EventTarget {
  [Throws] constructor();
  undefined addEventListener(
    DOMString type,
    EventListener? callback,
    optional (AddEventListenerOptions or boolean) options = {}
  );

  undefined removeEventListener(
    DOMString type,
    EventListener? callback,
    optional (EventListenerOptions or boolean) options = {}
  );

  [Throws]
  boolean dispatchEvent(Event event);
};

// https://dom.spec.whatwg.org/#dictdef-eventlisteneroptions
dictionary EventListenerOptions {
  boolean capture = false;
};

// https://dom.spec.whatwg.org/#dictdef-addeventlisteneroptions
dictionary AddEventListenerOptions : EventListenerOptions {
  boolean passive;
  boolean once = false;
  AbortSignal signal;
};
