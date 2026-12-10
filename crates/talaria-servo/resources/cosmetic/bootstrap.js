// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
// Cosmetic filtering: the bootstrap that applies one document's hiding rules.
//
// One expression, a function that `talaria-servo/src/cosmetic.rs` evaluates through
// `WebView::evaluate_javascript` (the page's own world) as
//   ({bootstrap})(request, {procedural})
// request is a JSON object:
//   {
//     "hide":       ["css selector", ...],       element-hiding rules (display: none)
//     "style":      [{"selector": "...", "style": "..."}],  style actions from the lists
//     "procedural": ["<adblock procedural JSON>", ...],
//     "scriptlets": "<javascript source>",        the engine's injected_script
//     "css":        "<Boosts CSS>",               from mercury-boosts, validated there
//     "zapped":     ["css selector", ...],       from mercury-boosts
//     "report":     true                         answer the page's classes and ids
//   }
// It answers a JSON string of primitives only:
//   {"classes":[...],"ids":[...],"hidden":N,"procedural":N}
// Rust parses it strictly; a page can make it wrong for itself, never make it malicious.
//
// Trust model (as for find): the page can see and break this script. Selectors and CSS come
// from filter lists and from the user's own Boosts records, never from page text turned into
// code; the scriptlets source comes from the engine, not the page. Built-ins are read once at
// the start and called through saved references. Every selector is applied on its own so one
// broken selector never stops the rest. Work is bounded: MAX_SELECTORS, MAX_ELEMENTS,
// MAX_TEXT_CHARS, MAX_ROUNDS of procedural re-runs.
(function (request, procedural) {
    "use strict";

    var MAX_SELECTORS = 20000;
    var MAX_ELEMENTS = 20000;
    var MAX_NAMES = 20000;
    var MAX_TEXT_CHARS = 256;
    var MAX_ROUNDS = 20;

    var apply = Reflect.apply;
    var parse = JSON.parse;
    var create = Object.create;
    var charCodeAt = String.prototype.charCodeAt;
    var charAt = String.prototype.charAt;
    var sort = Array.prototype.sort;
    var isArray = Array.isArray;
    var evalSource = typeof eval === "function" ? eval : null;

    var doc = document;
    var answer = { classes: [], ids: [], hidden: 0, procedural: 0 };

    try {
        run();
    } catch (error) {
        // A broken document never breaks the answer.
    }
    return answerText();

    function run() {
        var root = doc.documentElement;
        var head = doc.head || root;
        if (!head) {
            return;
        }

        var rules = [];
        var hide = request && isArray(request.hide) ? request.hide : [];
        for (var index = 0; index < hide.length && rules.length < MAX_SELECTORS; index++) {
            addRule(rules, String(hide[index]), "display: none !important");
        }
        var zapped = request && isArray(request.zapped) ? request.zapped : [];
        for (var index = 0; index < zapped.length && rules.length < MAX_SELECTORS; index++) {
            addRule(rules, String(zapped[index]), "display: none !important");
        }
        var styles = request && isArray(request.style) ? request.style : [];
        for (var index = 0; index < styles.length && rules.length < MAX_SELECTORS; index++) {
            var style = styles[index];
            if (style && typeof style === "object") {
                addRule(rules, String(style.selector), String(style.style));
            }
        }

        var css = rules.join("\n");
        if (request && typeof request.css === "string" && request.css !== "") {
            css += "\n" + request.css;
        }
        addStyle(head, css);

        runProcedural();
        runScriptlets();
        if (request && request.report === true) {
            collectClassesAndIds(root);
        }
        watchForNewElements(root);
    }

    function addRule(rules, selector, declarations) {
        if (!usable(selector) || !usableStyle(declarations)) {
            return;
        }
        rules.push(selector + " { " + declarations + "; }");
    }

    // A selector or declaration is put in the stylesheet only if it cannot end its own rule,
    // open a comment that would swallow the rules after it, or escape the newline joining them.
    function usable(text) {
        if (typeof text !== "string" || text === "") {
            return false;
        }
        var previous = "";
        for (var index = 0; index < text.length; index++) {
            var code = apply(charCodeAt, text, [index]);
            if (code < 32 || code === 127) {
                return false;
            }
            var character = apply(charAt, text, [index]);
            if (character === "{" || character === "}" || character === "@") {
                return false;
            }
            if ((previous === "/" && character === "*") || (previous === "*" && character === "/")) {
                return false;
            }
            previous = character;
        }
        return previous !== "\\";
    }

    function usableStyle(declarations) {
        return usable(declarations);
    }

    function addStyle(head, css) {
        try {
            var style = doc.createElement("style");
            style.textContent = css;
            head.appendChild(style);
        } catch (error) {
            // A page that refuses the element gets no cosmetic filtering.
        }
    }

    function runProcedural() {
        if (typeof procedural !== "function") {
            return;
        }
        var filters = request && isArray(request.procedural) ? request.procedural : [];
        for (var index = 0; index < filters.length; index++) {
            var parsed = null;
            try {
                parsed = parse(String(filters[index]));
            } catch (error) {
                continue;
            }
            var elements = [];
            try {
                elements = procedural(parsed, { url: locationHref() }, doc);
            } catch (error) {
                continue;
            }
            if (!isArray(elements)) {
                continue;
            }
            for (var inner = 0; inner < elements.length && inner < MAX_ELEMENTS; inner++) {
                if (applyAction(parsed, elements[inner])) {
                    answer.procedural++;
                }
            }
        }
    }

    function locationHref() {
        try {
            return String(doc.location ? doc.location.href : location.href);
        } catch (error) {
            return "";
        }
    }

    // Applies the filter's action to one element; true when the element changed.
    function applyAction(filter, element) {
        if (!element || element.nodeType !== 1) {
            return false;
        }
        var action = filter && filter.action;
        var type = action && typeof action === "object" ? action.type : "";
        var arg = action && typeof action === "object" ? String(action.arg === undefined ? "" : action.arg) : "";
        try {
            if (type === "remove") {
                element.remove();
            } else if (type === "remove-attr") {
                if (arg !== "") {
                    element.removeAttribute(arg);
                }
            } else if (type === "remove-class") {
                if (arg !== "") {
                    element.classList.remove(arg);
                }
            } else if (type === "style") {
                if (!usableStyle(arg)) {
                    return false;
                }
                element.style.cssText = element.style.cssText + "; " + arg;
            } else {
                element.style.cssText = element.style.cssText + "; display: none !important";
                answer.hidden++;
            }
        } catch (error) {
            return false;
        }
        return true;
    }

    function runScriptlets() {
        var source = request && typeof request.scriptlets === "string" ? request.scriptlets : "";
        if (source === "" || evalSource === null) {
            return;
        }
        try {
            evalSource(source);
        } catch (error) {
            // A scriptlet that throws only loses itself.
        }
    }

    function collectClassesAndIds(root) {
        var classes = create(null);
        var ids = create(null);
        var classesList = [];
        var idsList = [];
        var elements = null;
        try {
            elements = apply(root.querySelectorAll, root, ["*"]);
        } catch (error) {
            return;
        }
        var length = elements ? elements.length >>> 0 : 0;
        for (var index = 0; index < length && index < MAX_ELEMENTS; index++) {
            if (classesList.length >= MAX_NAMES && idsList.length >= MAX_NAMES) {
                break;
            }
            var element = elements[index];
            try {
                var id = element.id;
                if (
                    idsList.length < MAX_NAMES &&
                    typeof id === "string" &&
                    id !== "" &&
                    ids[id] === undefined
                ) {
                    ids[id] = true;
                    idsList.push(id);
                }
                var list = element.classList;
                var count = list ? list.length >>> 0 : 0;
                for (var inner = 0; inner < count && classesList.length < MAX_NAMES; inner++) {
                    var name = list[inner];
                    if (typeof name === "string" && name !== "" && classes[name] === undefined) {
                        classes[name] = true;
                        classesList.push(name);
                    }
                }
            } catch (error) {
                // One unreadable element is skipped.
            }
        }
        try {
            apply(sort, classesList, []);
            apply(sort, idsList, []);
        } catch (error) {
            // Unsorted is still answerable.
        }
        answer.classes = classesList;
        answer.ids = idsList;
    }

    function watchForNewElements(root) {
        var view = doc.defaultView;
        var Observer = view && view.MutationObserver;
        if (!Observer || typeof procedural !== "function") {
            return;
        }
        var rounds = 0;
        var observer = null;
        try {
            observer = new Observer(function () {
                if (rounds >= MAX_ROUNDS) {
                    try {
                        observer.disconnect();
                    } catch (error) {
                        // Nothing more to stop.
                    }
                    return;
                }
                rounds++;
                try {
                    runProcedural();
                } catch (error) {
                    // A broken mutation callback never breaks the page.
                }
            });
            observer.observe(root, { childList: true, subtree: true });
        } catch (error) {
            // No observer: hiding rules still apply to new elements through the stylesheet.
        }
    }

    function answerText() {
        var text = "{\"classes\":[";
        text += stringList(answer.classes);
        text += "],\"ids\":[";
        text += stringList(answer.ids);
        text += "],\"hidden\":" + count(answer.hidden) + ",\"procedural\":" + count(answer.procedural) + "}";
        return text;
    }

    function stringList(list) {
        var text = "";
        var length = isArray(list) ? list.length : 0;
        for (var index = 0; index < length; index++) {
            if (index > 0) {
                text += ",";
            }
            text += quoted(String(list[index]));
        }
        return text;
    }

    function count(value) {
        var number = Number(value);
        return number > 0 && number < 1000000000 ? Math.floor(number) : 0;
    }

    function quoted(text) {
        var out = "\"";
        var length = text.length < MAX_TEXT_CHARS ? text.length : MAX_TEXT_CHARS;
        for (var index = 0; index < length; index++) {
            var code = apply(charCodeAt, text, [index]);
            var character = apply(charAt, text, [index]);
            if (character === "\"" || character === "\\") {
                out += "\\" + character;
            } else if (code < 32 || code === 127) {
                out += "\\u" + hex4(code);
            } else {
                out += character;
            }
        }
        return out + "\"";
    }

    function hex4(code) {
        var digits = "0123456789abcdef";
        var out = "";
        for (var shift = 12; shift >= 0; shift -= 4) {
            out += apply(charAt, digits, [(code >> shift) & 15]);
        }
        return out;
    }
})
