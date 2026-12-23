// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
// Cosmetic filtering: the element picker.
//
// One expression, a function the browser evaluates through `WebView::evaluate_javascript` with a
// command, because one evaluation answers once and the user picks over several events:
//   "start"  installs the overlay and the listeners; answers "started"
//   "poll"   answers {"state":"idle"|"picking"|"picked"|"cancelled"} plus "selector" when picked
//   "stop"   removes everything; answers "stopped"
// The pick state lives on globalThis under one fixed name, so each poll is a new evaluation.
//
// Trust model (as for find): the page can see and break the picker. The selector it builds is
// page-derived text, quoted by hand (never JSON.stringify) and parsed strictly by Rust; the page
// cannot make it more than a wrong selector. All DOM access is bounded and wrapped: an unreadable
// element falls back to the path form, and no failure throws.
(function (command, options) {
    "use strict";

    var KEY = "__mercuryElementPicker";
    var MAX_DEPTH = 8;

    var apply = Reflect.apply;
    var charCodeAt = String.prototype.charCodeAt;
    var charAt = String.prototype.charAt;
    var toLower = String.prototype.toLowerCase;
    var global = globalThis;
    var doc = document;

    try {
        if (command === "start") {
            return start(options);
        }
        if (command === "poll") {
            return poll();
        }
        if (command === "stop") {
            stop();
            return "stopped";
        }
        return "unknown";
    } catch (error) {
        return "failed";
    }

    function state() {
        var current = global[KEY];
        return current && typeof current === "object" ? current : null;
    }

    function start(options) {
        stop();
        var root = doc.documentElement;
        if (!root) {
            return "failed";
        }
        var overlay = doc.createElement("div");
        overlay.setAttribute(
            "style",
            "position:fixed;pointer-events:none;z-index:2147483647;outline:2px solid #e5484d;" +
                "outline-offset:-1px;background:rgba(229,72,77,0.12);display:none"
        );
        root.appendChild(overlay);
        var current = {
            overlay: overlay,
            selector: null,
            cancelled: false,
            listeners: [],
            hint: options && typeof options.hint === "string" ? options.hint : "",
        };
        listen(current, "mousemove", function (event) {
            var target = event && event.target;
            if (!target || target === overlay) {
                return;
            }
            showOverlay(current, target);
        });
        listen(current, "click", function (event) {
            if (event && event.preventDefault) {
                event.preventDefault();
            }
            if (event && event.stopPropagation) {
                event.stopPropagation();
            }
            var target = event && event.target;
            if (!target || target === overlay) {
                return;
            }
            current.selector = selectorFor(target);
            hideOverlay(current);
        }, true);
        listen(current, "keydown", function (event) {
            var key = event && typeof event.key === "string" ? event.key : "";
            if (key === "Escape") {
                current.cancelled = true;
                hideOverlay(current);
            }
        }, true);
        global[KEY] = current;
        return "started";
    }

    function listen(current, type, handler, capture) {
        try {
            doc.addEventListener(type, handler, capture === true);
            current.listeners.push([type, handler, capture === true]);
        } catch (error) {
            // A missing listener only costs that interaction.
        }
    }

    function showOverlay(current, target) {
        try {
            var rect = target.getBoundingClientRect();
            var style = current.overlay.style;
            style.left = number(rect.left) + "px";
            style.top = number(rect.top) + "px";
            style.width = number(rect.width) + "px";
            style.height = number(rect.height) + "px";
            style.display = "block";
        } catch (error) {
            // No rectangle: no overlay, the click still picks.
        }
    }

    function hideOverlay(current) {
        try {
            current.overlay.style.display = "none";
        } catch (error) {
            // Nothing to hide.
        }
    }

    function number(value) {
        var result = Number(value);
        return result > -100000 && result < 100000 ? result : 0;
    }

    function poll() {
        var current = state();
        if (!current) {
            return "{\"state\":\"idle\"}";
        }
        if (current.cancelled) {
            return "{\"state\":\"cancelled\"}";
        }
        if (typeof current.selector === "string" && current.selector !== "") {
            return "{\"state\":\"picked\",\"selector\":" + quoted(current.selector) + "}";
        }
        return "{\"state\":\"picking\"}";
    }

    function stop() {
        var current = state();
        if (!current) {
            return;
        }
        for (var index = 0; index < current.listeners.length; index++) {
            var listener = current.listeners[index];
            try {
                doc.removeEventListener(listener[0], listener[1], listener[2]);
            } catch (error) {
                // Already gone.
            }
        }
        try {
            current.overlay.remove();
        } catch (error) {
            // Already gone.
        }
        try {
            delete global[KEY];
        } catch (error) {
            global[KEY] = null;
        }
    }

    // The most stable selector that is unique on the page: #id, a short class chain, else a
    // child path with :nth-of-type.
    function selectorFor(element) {
        try {
            if (!element || element.nodeType !== 1) {
                return "";
            }
            var id = element.id;
            if (typeof id === "string" && id !== "") {
                var idSelector = "#" + escapeIdent(id);
                if (unique(idSelector)) {
                    return idSelector;
                }
            }
            var tag = nameOf(element);
            if (tag === "") {
                return "";
            }
            var classes = finiteClasses(element);
            var chain = tag;
            for (var index = 0; index < classes.length && index < 2; index++) {
                var candidate = chain + "." + escapeIdent(classes[index]);
                if (unique(candidate)) {
                    return candidate;
                }
                chain = candidate;
            }
            return pathFor(element);
        } catch (error) {
            return "";
        }
    }

    function pathFor(element) {
        var path = [];
        var node = element;
        var depth = 0;
        while (node && node.nodeType === 1 && depth < MAX_DEPTH) {
            var part = nameOf(node);
            if (part === "") {
                break;
            }
            var position = positionOf(node);
            if (position > 1) {
                part += ":nth-of-type(" + position + ")";
            }
            path.unshift(part);
            var candidate = path.join(" > ");
            if (unique(candidate)) {
                return candidate;
            }
            node = node.parentElement;
            depth++;
        }
        return path.join(" > ");
    }

    function positionOf(element) {
        var parent = element.parentElement;
        if (!parent) {
            return 1;
        }
        var children = null;
        try {
            children = parent.children;
        } catch (error) {
            return 1;
        }
        var name = nameOf(element);
        var position = 0;
        for (var index = 0; index < children.length; index++) {
            if (nameOf(children[index]) === name) {
                position++;
                if (children[index] === element) {
                    return position;
                }
            }
        }
        return 1;
    }

    function nameOf(element) {
        try {
            var name = element.localName || element.tagName;
            return typeof name === "string" ? apply(toLower, name, []) : "";
        } catch (error) {
            return "";
        }
    }

    function finiteClasses(element) {
        var classes = [];
        try {
            var list = element.classList;
            for (var index = 0; index < list.length && classes.length < 4; index++) {
                var name = list[index];
                if (typeof name === "string" && name !== "") {
                    classes.push(name);
                }
            }
        } catch (error) {
            // No classes.
        }
        return classes;
    }

    function unique(selector) {
        try {
            if (selector.length > 512) {
                return false;
            }
            return doc.querySelectorAll(selector).length === 1;
        } catch (error) {
            return false;
        }
    }

    // A CSS identifier for `text`, losslessly: every code unit is kept when it is a valid ident
    // character and escaped otherwise, so the selector names exactly this id or class. These are
    // CSS.escape's rules: NUL becomes U+FFFD, controls are hex-escaped, a leading digit (or a
    // digit right after a leading "-") is hex-escaped, a lone "-" is escaped, and code units
    // above ASCII are kept as they are (they are valid ident characters; a surrogate pair stays
    // one character). Nothing is truncated: the caller checks uniqueness on the whole selector.
    function escapeIdent(text) {
        var out = "";
        for (var index = 0; index < text.length; index++) {
            var code = apply(charCodeAt, text, [index]);
            var character = apply(charAt, text, [index]);
            var digit = code >= 48 && code <= 57;
            var letter = (code >= 65 && code <= 90) || (code >= 97 && code <= 122);
            var first = index === 0;
            var afterHyphen = index === 1 && apply(charCodeAt, text, [0]) === 45;
            if (code === 0) {
                out += "\ufffd";
            } else if (
                (code >= 1 && code <= 31) ||
                code === 127 ||
                (first && digit) ||
                (afterHyphen && digit)
            ) {
                out += "\\" + code.toString(16) + " ";
            } else if (first && code === 45 && text.length === 1) {
                out += "\\-";
            } else if (code >= 128 || digit || letter || code === 45 || code === 95) {
                out += character;
            } else {
                out += "\\" + code.toString(16) + " ";
            }
        }
        return out === "" ? "_" : out;
    }

    function quoted(text) {
        var out = "\"";
        var length = text.length < 512 ? text.length : 512;
        for (var index = 0; index < length; index++) {
            var character = apply(charAt, text, [index]);
            var code = apply(charCodeAt, text, [index]);
            if (character === "\"" || character === "\\") {
                out += "\\" + character;
            } else if (code < 32 || code === 127) {
                out += "\\u00" + (code < 16 ? "0" : "") + code.toString(16);
            } else {
                out += character;
            }
        }
        return out + "\"";
    }
})
