/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Mercury: this file is Mercury's own (lane ext-engine-a, EE24). The extension bridge: a page
// gets one as `mercuryExtension` only when it is an extension page (mercury-extension://) or a
// content-script world, never an ordinary page (the Func gate).

[Exposed=(Window,ContentScript), Func="MercuryExtensionBridge::is_extension_context"]
interface MercuryExtensionBridge : EventTarget {
  // The arguments and the result are JSON strings; the engine never parses them.
  [Throws] Promise<DOMString> call(DOMString namespace, DOMString function, DOMString argsJson);
};
