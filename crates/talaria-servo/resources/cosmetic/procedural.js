// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
// Cosmetic filtering: one procedural filter, evaluated in the page.
//
// This file is one expression, a function that `bootstrap.js` calls (and the tests call the same
// way) with:
//   filter   one JSON filter as `adblock` 0.13.5 stores it in
//            `UrlSpecificResources::procedural_actions`, as a string or already parsed:
//            {"selector":[{"type":"css-selector","arg":".ad"},
//                         {"type":"has-text","arg":"Sponsored"}],
//             "action":{"type":"style","arg":"opacity: 0"}}
//   request  {"url": "https://example.com/page"} (for :matches-path)
//   doc      the document
// It answers an array of matching elements; [] for a filter it does not support or cannot parse.
//
// Trust model, as for find: the script runs in the page's own world and the page can see, break
// or lie to it. Selectors and text come from filter lists, never from page text evaluated as
// code; the answer is elements only, and the caller applies a fixed action to them. Built-ins are
// read once at the start and called through saved references. Work is bounded: at most
// MAX_INPUTS elements per step, MAX_TIME_MS per filter, MAX_TEXT characters of text per element.
(function (filter, request, doc) {
    "use strict";

    var MAX_INPUTS = 5000;
    var MAX_TIME_MS = 50;
    var MAX_TEXT = 65536;

    var apply = Reflect.apply;
    var isArray = Array.isArray;
    var parse = JSON.parse;
    var now = Date.now;
    var started = now();
    // Dedupe matches in constant time; the page can replace the global but not the two
    // functions read here.
    var SetType = typeof Set === "function" ? Set : null;
    var setHas = SetType ? Set.prototype.has : null;
    var setAdd = SetType ? Set.prototype.add : null;
    var queryDocument = doc.querySelectorAll;
    var root = doc.documentElement;
    var queryElement = root && root.querySelectorAll;
    var matchesElement = root && root.matches;
    var getAttribute = root && root.getAttribute;
    var documentEvaluate = doc.evaluate;

    try {
        return run();
    } catch (error) {
        return [];
    }

    function run() {
        if (typeof filter === "string") {
            filter = parse(filter);
        }
        if (filter === null || typeof filter !== "object" || !isArray(filter.selector)) {
            return [];
        }
        var steps = filter.selector;
        var elements = null;
        for (var index = 0; index < steps.length; index++) {
            if (overTime()) {
                return [];
            }
            var step = steps[index];
            if (step === null || typeof step !== "object" || typeof step.type !== "string") {
                return [];
            }
            if (elements === null && step.type === "css-selector") {
                elements = documentQuery(String(step.arg));
            } else {
                if (elements === null) {
                    elements = documentQuery("*");
                }
                elements = applyStep(elements.slice(0, MAX_INPUTS), step);
            }
            if (elements.length === 0) {
                return [];
            }
        }
        return elements === null ? [] : elements;
    }

    function overTime() {
        return now() - started > MAX_TIME_MS;
    }

    function documentQuery(selector) {
        try {
            return toArray(apply(queryDocument, doc, [selector]));
        } catch (error) {
            return [];
        }
    }

    function toArray(list) {
        var array = [];
        if (list === null || list === undefined) {
            return array;
        }
        var length = list.length >>> 0;
        for (var index = 0; index < length && index < MAX_INPUTS; index++) {
            array.push(list[index]);
        }
        return array;
    }

    function matches(element, selector) {
        try {
            return apply(matchesElement, element, [selector]);
        } catch (error) {
            return false;
        }
    }

    function textOf(element) {
        try {
            var text = element.textContent;
            if (typeof text !== "string") {
                return "";
            }
            return text.length > MAX_TEXT ? text.slice(0, MAX_TEXT) : text;
        } catch (error) {
            return "";
        }
    }

    function applyStep(elements, step) {
        var type = step.type;
        var arg = step.arg === undefined || step.arg === null ? "" : String(step.arg);
        switch (type) {
            case "css-selector":
                return keepDescendants(elements, arg);
            case "has-text":
                return keepText(elements, arg, false);
            case "min-text-length":
                return keepText(elements, arg, true);
            case "matches-css":
                return keepComputedStyle(elements, arg);
            case "matches-attr":
                return keepAttribute(elements, arg);
            case "matches-path":
                return keepPath(elements, arg);
            case "upward":
                return upward(elements, arg);
            case "xpath":
                return xpath(elements, arg);
            default:
                // matches-css-before/after, and anything newer than this script: unsupported.
                return [];
        }
    }

    function keepDescendants(elements, selector) {
        var found = [];
        var seen = newSeen();
        for (var index = 0; index < elements.length && index < MAX_INPUTS; index++) {
            if (overTime()) {
                break;
            }
            var element = elements[index];
            if (matches(element, selector)) {
                push(found, seen, element);
                continue;
            }
            var scoped = selector;
            var first = selector.charCodeAt(0);
            if (first === 62 /* > */ || first === 43 /* + */ || first === 126 /* ~ */) {
                scoped = ":scope " + selector;
            }
            try {
                var list = apply(queryElement, element, [scoped]);
                var length = list.length >>> 0;
                for (var inner = 0; inner < length && inner < MAX_INPUTS; inner++) {
                    push(found, seen, list[inner]);
                }
            } catch (error) {
                // An invalid selector or a page-broken query: this element adds nothing.
            }
        }
        return found;
    }

    function keepText(elements, arg, atLeast) {
        var needle = arg.toLowerCase();
        var wanted = parseInt(arg, 10) || 0;
        var found = [];
        for (var index = 0; index < elements.length && index < MAX_INPUTS; index++) {
            if (overTime()) {
                break;
            }
            var text = textOf(elements[index]);
            if (atLeast ? text.length >= wanted : text.toLowerCase().indexOf(needle) !== -1) {
                found.push(elements[index]);
            }
        }
        return found;
    }

    function keepComputedStyle(elements, arg) {
        var view = doc.defaultView;
        var getStyle = view && view.getComputedStyle;
        if (!getStyle) {
            return [];
        }
        var colon = arg.indexOf(":");
        var property = (colon === -1 ? arg : arg.slice(0, colon)).trim();
        var value = colon === -1 ? null : arg.slice(colon + 1).trim().replace(/\s*!important\s*$/, "");
        if (property === "") {
            return [];
        }
        var found = [];
        for (var index = 0; index < elements.length && index < MAX_INPUTS; index++) {
            if (overTime()) {
                break;
            }
            try {
                var style = apply(getStyle, view, [elements[index]]);
                var actual = style.getPropertyValue(property);
                if (value === null ? actual !== "" : actual.trim() === value) {
                    found.push(elements[index]);
                }
            } catch (error) {
                // No style for this element: it does not match.
            }
        }
        return found;
    }

    function keepAttribute(elements, arg) {
        var test = attributeTest(arg);
        if (test === null) {
            return [];
        }
        var found = [];
        for (var index = 0; index < elements.length && index < MAX_INPUTS; index++) {
            if (overTime()) {
                break;
            }
            var element = elements[index];
            var value = null;
            try {
                value = apply(getAttribute, element, [test.name]);
            } catch (error) {
                value = null;
            }
            if (value === null) {
                continue;
            }
            if (
                test.operator === "" ||
                (test.operator === "=" && value === test.value) ||
                (test.operator === "^=" && value.indexOf(test.value) === 0) ||
                (test.operator === "$=" && value.slice(value.length - test.value.length) === test.value) ||
                (test.operator === "*=" && value.indexOf(test.value) !== -1)
            ) {
                found.push(element);
            }
        }
        return found;
    }

    // "name", name=value, name^=value, name$=value, name*=value, with optional quotes.
    function attributeTest(arg) {
        var text = arg.trim();
        if (text === "") {
            return null;
        }
        var operators = ["^=", "$=", "*=", "="];
        for (var index = 0; index < operators.length; index++) {
            var operator = operators[index];
            var at = text.indexOf(operator);
            if (at !== -1) {
                var name = text.slice(0, at).trim();
                var value = text.slice(at + operator.length).trim();
                if (quoteAt(value) !== null) {
                    value = value.slice(1, -1);
                }
                return name === "" ? null : { name: name, operator: operator, value: value };
            }
        }
        return { name: text, operator: "", value: "" };
    }

    function quoteAt(text) {
        if (text.length < 2) {
            return null;
        }
        var first = text.charCodeAt(0);
        var last = text.charCodeAt(text.length - 1);
        if ((first === 34 || first === 39) && first === last) {
            return first;
        }
        return null;
    }

    function keepPath(elements, arg) {
        var pattern;
        try {
            pattern = regexpFrom(arg);
        } catch (error) {
            return [];
        }
        var url = request && typeof request.url === "string" ? request.url : "";
        var path = url;
        var scheme = url.indexOf("://");
        if (scheme !== -1) {
            var slash = url.indexOf("/", scheme + 3);
            path = slash === -1 ? "/" : url.slice(slash);
        }
        if (!pattern.test(path)) {
            return [];
        }
        return elements;
    }

    function regexpFrom(arg) {
        if (arg.length >= 2 && arg.charCodeAt(0) === 47 /* / */) {
            var end = arg.lastIndexOf("/");
            if (end > 0) {
                return new RegExp(arg.slice(1, end), arg.slice(end + 1));
            }
        }
        return new RegExp(arg);
    }

    function upward(elements, selector) {
        var found = [];
        var seen = newSeen();
        for (var index = 0; index < elements.length && index < MAX_INPUTS; index++) {
            if (overTime()) {
                break;
            }
            var element = elements[index];
            var depth = 0;
            while (element && depth < 256) {
                element = element.parentElement;
                depth++;
                if (element && matches(element, selector)) {
                    push(found, seen, element);
                    break;
                }
            }
        }
        return found;
    }

    function xpath(elements, expression) {
        if (!documentEvaluate || elements.length === 0) {
            return [];
        }
        try {
            var result = apply(documentEvaluate, doc, [expression, doc, null, 7 /* snapshot */, null]);
            var found = [];
            var seen = newSeen();
            var length = result.snapshotLength >>> 0;
            for (var index = 0; index < length && index < MAX_INPUTS; index++) {
                if (overTime()) {
                    break;
                }
                var node = result.snapshotItem(index);
                if (node && node.nodeType === 1) {
                    push(found, seen, node);
                }
            }
            return found;
        } catch (error) {
            return [];
        }
    }

    function newSeen() {
        return SetType ? new SetType() : { values: [] };
    }

    function push(array, seen, value) {
        if (SetType) {
            if (apply(setHas, seen, [value])) {
                return;
            }
            apply(setAdd, seen, [value]);
            array.push(value);
            return;
        }
        for (var index = 0; index < seen.values.length; index++) {
            if (seen.values[index] === value) {
                return;
            }
        }
        seen.values.push(value);
        array.push(value);
    }
})
