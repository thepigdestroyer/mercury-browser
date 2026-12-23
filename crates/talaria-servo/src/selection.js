// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
// Look Up's selection read. Servo 0.8.0 has no API for the selection, so Mercury runs
// `selection.js` through `WebView::evaluate_javascript`, which evaluates it in the top-level
// document only, in the page's own world (there is no isolated world). The page can observe and
// disturb it; its answer is a short string, parsed strictly here, and never logged.
//
// The script is one expression, a function that is called with no arguments. It reads the DOM
// built-ins once from real objects and calls them only through the saved `Reflect.apply`.
(function () {
    "use strict";

    // 250 UTF-16 units, as the shell's look-up text limit counts characters (a UTF-16 unit is
    // at most one `char`).
    var MAX_TEXT = 250;

    var document = window.document;
    if (!document) { return "none"; }
    var getSelection = window.getSelection;
    var Reflect = window.Reflect;
    var apply = Reflect.apply;
    var getPrototypeOf = Object.getPrototypeOf;
    var selectionProto = getPrototypeOf(window.getSelection());
    var toString = selectionProto.toString;
    var rangeCount = getPrototypeOf(selectionProto).rangeCount;
    var getRangeAt = getPrototypeOf(selectionProto).getRangeAt;
    var commonAncestor = getPrototypeOf(getPrototypeOf(selectionProto)).commonAncestorContainer;

    var selection = apply(getSelection, window, []);
    if (!selection) { return "none"; }
    if (apply(rangeCount, selection, []) === 0) { return "none"; }

    var text = apply(toString, selection, []);
    if (!text) { return "none"; }

    // One line: every run of whitespace becomes one space, trimmed.
    text = text.replace(/\s+/g, " ").trim();
    if (!text) { return "none"; }

    // A selection inside a password field is never read.
    var range = apply(getRangeAt, selection, [0]);
    var node = apply(commonAncestor, range, []);
    while (node) {
        if (node.nodeType === 1) {
            var name = node.localName;
            if (name === "input") {
                var type = node.getAttribute("type");
                if (type && type.toLowerCase() === "password") { return "none"; }
            } else if (name === "textarea") {
                return "none";
            }
        }
        node = node.parentNode;
    }

    if (text.length > MAX_TEXT) { text = text.slice(0, MAX_TEXT); }
    return "ok;" + text;
})()
