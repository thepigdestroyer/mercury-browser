// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
// Test fixture for `cosmetic_scripts.rs`, run in boa_engine (no Node.js): a small fake DOM with
// the parts the cosmetic page scripts use, the case registry, and the helpers the cases need.
// Not product code: the product's page scripts are `resources/cosmetic/*.js`, held by the
// `__bootstrap`, `__procedural` and `__picker` globals.

const cases = {};

function defineCase(name, body) {
    cases[name] = body;
}

function runCase(name) {
    const body = cases[name];
    if (body === undefined) {
        throw new Error(`no case named ${JSON.stringify(name)}`);
    }
    body();
    return "passed";
}

function caseNames() {
    return Object.keys(cases).join("\n");
}

function describe(value) {
    const json = JSON.stringify(value);
    return json === undefined ? String(value) : json;
}

function assertEqual(actual, expected, message = "values differ") {
    if (actual !== expected) {
        throw new Error(`${message}: expected ${describe(expected)}, got ${describe(actual)}`);
    }
}

function assertTrue(value, message = "expected true") {
    if (!value) {
        throw new Error(message);
    }
}

function assertDeepEqual(actual, expected, message = "values differ") {
    if (JSON.stringify(actual) !== JSON.stringify(expected)) {
        throw new Error(`${message}: expected ${describe(expected)}, got ${describe(actual)}`);
    }
}

// ---------------------------------------------------------------- the selector engine

// The subset of CSS the fake page understands: tag, #id, .class, [attr], [attr=value],
// :nth-of-type(n) and a leading :scope, joined by descendant (space) and child (>) combinators.
// Identifiers may carry CSS escapes (`\31 foo`) and non-ASCII characters, as the picker emits them.

// Reads one CSS identifier from `text` at `start`, decoding escapes; returns its value and the
// index after it.
function readIdent(text, start) {
    let value = "";
    let index = start;
    while (index < text.length) {
        const character = text[index];
        if (character === "\\") {
            const hex = /^[0-9a-fA-F]{1,6}/.exec(text.slice(index + 1));
            if (hex) {
                const code = parseInt(hex[0], 16);
                value += String.fromCodePoint(code === 0 ? 0xfffd : code);
                index += 1 + hex[0].length;
                if (text[index] === " ") {
                    index++;
                }
            } else if (index + 1 < text.length) {
                value += text[index + 1];
                index += 2;
            } else {
                break;
            }
        } else if (/[\w-]/.test(character) || character.charCodeAt(0) >= 0x80) {
            value += character;
            index++;
        } else {
            break;
        }
    }
    return { value, end: index };
}
function splitList(selector) {
    const list = [];
    let current = "";
    let depth = 0;
    for (const character of selector) {
        if (character === "[" || character === "(") {
            depth++;
        } else if (character === "]" || character === ")") {
            depth--;
        }
        if (character === "," && depth === 0) {
            list.push(current);
            current = "";
        } else {
            current += character;
        }
    }
    list.push(current);
    return list.map((part) => part.trim()).filter((part) => part !== "");
}

function splitParts(selector) {
    const parts = [];
    let current = "";
    let combinator = " ";
    let index = 0;
    const push = () => {
        if (current.trim() !== "") {
            parts.push({ combinator: parts.length === 0 ? null : combinator, text: current.trim() });
            current = "";
            combinator = " ";
        }
    };
    while (index < selector.length) {
        const character = selector[index];
        if (character === ">") {
            push();
            combinator = ">";
            index++;
        } else if (/\s/.test(character)) {
            push();
            index++;
        } else if (character === "[" || character === "(") {
            const close = character === "[" ? "]" : ")";
            const end = selector.indexOf(close, index);
            current += selector.slice(index, end + 1);
            index = end + 1;
        } else {
            current += character;
            index++;
        }
    }
    push();
    return parts;
}

function matchCompound(element, text, scope) {
    if (element.nodeType !== 1) {
        return false;
    }
    let rest = text;
    if (rest.startsWith("*")) {
        rest = rest.slice(1);
    }
    if (rest.startsWith(":scope")) {
        if (element !== scope) {
            return false;
        }
        rest = rest.slice(6);
    }
    const tag = /^[a-zA-Z][a-zA-Z0-9-]*/.exec(rest);
    if (tag) {
        if ((element.localName || "").toLowerCase() !== tag[0].toLowerCase()) {
            return false;
        }
        rest = rest.slice(tag[0].length);
    }
    while (rest.length > 0) {
        if (rest.startsWith("#")) {
            const found = readIdent(rest, 1);
            if (found.value === "" || element.id !== found.value) {
                return false;
            }
            rest = rest.slice(found.end);
        } else if (rest.startsWith(".")) {
            const found = readIdent(rest, 1);
            if (found.value === "" || !element._classes.includes(found.value)) {
                return false;
            }
            rest = rest.slice(found.end);
        } else if (rest.startsWith("[")) {
            const end = rest.indexOf("]");
            const inside = rest.slice(1, end);
            const equals = inside.indexOf("=");
            if (equals === -1) {
                if (!Object.hasOwn(element._attributes, inside.trim())) {
                    return false;
                }
            } else {
                const name = inside.slice(0, equals).trim();
                const value = inside.slice(equals + 1).trim().replace(/^["']|["']$/g, "");
                if (element._attributes[name] !== value) {
                    return false;
                }
            }
            rest = rest.slice(end + 1);
        } else if (rest.startsWith(":nth-of-type(")) {
            const end = rest.indexOf(")");
            const wanted = parseInt(rest.slice(13, end), 10);
            if (positionOf(element) !== wanted) {
                return false;
            }
            rest = rest.slice(end + 1);
        } else {
            return false;
        }
    }
    return true;
}

function matchComplex(element, selector, scope) {
    const parts = splitParts(selector);
    if (parts.length === 0) {
        return false;
    }
    let index = parts.length - 1;
    let node = element;
    if (!matchCompound(node, parts[index].text, scope)) {
        return false;
    }
    while (index > 0) {
        const combinator = parts[index].combinator;
        index--;
        if (combinator === ">") {
            node = node.parentElement;
            if (!node || !matchCompound(node, parts[index].text, scope)) {
                return false;
            }
        } else {
            let found = null;
            for (let ancestor = node.parentElement; ancestor; ancestor = ancestor.parentElement) {
                if (matchCompound(ancestor, parts[index].text, scope)) {
                    found = ancestor;
                    break;
                }
            }
            if (!found) {
                return false;
            }
            node = found;
        }
    }
    return true;
}

function matches(element, selector, scope = null) {
    return splitList(selector).some((complex) => matchComplex(element, complex, scope));
}

function positionOf(element) {
    const parent = element.parentElement;
    if (!parent) {
        return 1;
    }
    let position = 0;
    for (const child of parent.children) {
        if (child.localName === element.localName) {
            position++;
            if (child === element) {
                return position;
            }
        }
    }
    return 1;
}

function walk(node, visit) {
    for (const child of node._children) {
        if (child.nodeType === 1) {
            visit(child);
        }
        walk(child, visit);
    }
}

function dedupe(elements) {
    return elements.filter((element, index) => elements.indexOf(element) === index);
}

// ---------------------------------------------------------------- the fake DOM

class FakeNode {
    constructor(type) {
        this._type = type;
        this._children = [];
        this._parent = null;
    }
    get nodeType() {
        return this._type;
    }
    get parentElement() {
        return this._parent !== null && this._parent._type === 1 ? this._parent : null;
    }
    get children() {
        return this._children.filter((child) => child._type === 1);
    }
    append(...children) {
        for (const child of children) {
            const node = typeof child === "string" ? new FakeText(child) : child;
            node._parent = this;
            this._children.push(node);
        }
        return this;
    }
    appendChild(child) {
        return this.append(child);
    }
    remove() {
        if (this._parent) {
            const index = this._parent._children.indexOf(this);
            if (index !== -1) {
                this._parent._children.splice(index, 1);
            }
            this._parent = null;
        }
    }
}

class FakeText extends FakeNode {
    constructor(data) {
        super(3);
        this._data = data;
    }
    get textContent() {
        return this._data;
    }
}

class FakeElement extends FakeNode {
    constructor(name, options = {}) {
        super(1);
        this.localName = name;
        this.tagName = name.toUpperCase();
        this.id = options.id ?? "";
        this._classes = options.classes ?? [];
        this._attributes = options.attributes ?? {};
        this._ownText = options.text ?? "";
        this._style = options.style ?? { cssText: "" };
        this._computed = options.computed ?? {};
        this._rect = options.rect ?? { left: 0, top: 0, width: 100, height: 20 };
    }
    get classList() {
        const classes = this._classes;
        const list = {
            length: classes.length,
            remove(name) {
                const index = classes.indexOf(name);
                if (index !== -1) {
                    classes.splice(index, 1);
                }
            },
            contains(name) {
                return classes.includes(name);
            },
        };
        classes.forEach((name, index) => {
            list[index] = name;
        });
        return list;
    }
    get style() {
        return this._style;
    }
    get textContent() {
        let text = this._ownText;
        for (const child of this._children) {
            text += child.textContent;
        }
        return text;
    }
    set textContent(value) {
        this._children = [];
        this._ownText = String(value);
    }
    getAttribute(name) {
        if (name === "style") {
            return this._style.cssText;
        }
        return Object.hasOwn(this._attributes, name) ? this._attributes[name] : null;
    }
    setAttribute(name, value) {
        if (name === "style") {
            this._style.cssText = value;
        } else {
            this._attributes[name] = String(value);
        }
    }
    removeAttribute(name) {
        if (name === "style") {
            this._style.cssText = "";
        } else {
            delete this._attributes[name];
        }
    }
    matches(selector) {
        return matches(this, selector);
    }
    querySelectorAll(selector) {
        const found = [];
        for (const complex of splitList(selector)) {
            walk(this, (element) => {
                if (matchComplex(element, complex, this)) {
                    found.push(element);
                }
            });
        }
        return dedupe(found);
    }
    getBoundingClientRect() {
        return this._rect;
    }
}

class FakeDocument extends FakeNode {
    constructor() {
        super(9);
        this._listeners = {};
        this.defaultView = fakeWindow();
        this.location = { href: "https://example.com/article" };
        this._xpath = {};
    }
    get documentElement() {
        return this._children[0] ?? null;
    }
    get head() {
        const html = this.documentElement;
        if (!html) {
            return null;
        }
        return html.children.find((child) => child.localName === "head") ?? null;
    }
    createElement(name) {
        return new FakeElement(name);
    }
    querySelectorAll(selector) {
        const root = this.documentElement;
        if (!root) {
            return [];
        }
        const found = [];
        for (const complex of splitList(selector)) {
            if (matchComplex(root, complex, null)) {
                found.push(root);
            }
            walk(root, (element) => {
                if (matchComplex(element, complex, null)) {
                    found.push(element);
                }
            });
        }
        return dedupe(found);
    }
    evaluate(expression) {
        const nodes = this._xpath[expression] ?? [];
        return {
            snapshotLength: nodes.length,
            snapshotItem(index) {
                return nodes[index] ?? null;
            },
        };
    }
    addEventListener(type, handler) {
        (this._listeners[type] ??= []).push(handler);
    }
    removeEventListener(type, handler) {
        const list = this._listeners[type] ?? [];
        const index = list.indexOf(handler);
        if (index !== -1) {
            list.splice(index, 1);
        }
    }
    dispatch(type, event) {
        for (const handler of [...(this._listeners[type] ?? [])]) {
            handler(event);
        }
    }
}

function fakeWindow() {
    return {
        getComputedStyle(element) {
            return {
                getPropertyValue(name) {
                    return element._computed[name] ?? "";
                },
            };
        },
        MutationObserver: class {
            constructor(callback) {
                this._callback = callback;
                this._target = null;
                this.disconnected = false;
                globalThis.__lastObserver = this;
            }
            observe(target, options) {
                this._target = target;
                this._options = options;
            }
            disconnect() {
                this.disconnected = true;
            }
        },
    };
}

function el(name, options, ...children) {
    if (typeof options === "string" || options instanceof FakeNode) {
        children.unshift(options);
        options = {};
    }
    return new FakeElement(name, options ?? {}).append(...children);
}

function page(...bodyChildren) {
    const document = new FakeDocument();
    document.append(el("html", {}, el("head", {}), el("body", {}, ...bodyChildren)));
    globalThis.document = document;
    globalThis.window = document.defaultView;
    return document;
}

// Runs a script exactly as the browser does: the source is an expression, called with
// `arguments`. The global document is the fake page.
function procedural(filter, document = globalThis.document) {
    const call = `(${__proceduralSource})(${JSON.stringify(filter)}, ${JSON.stringify({ url: document.location.href })}, document)`;
    return (0, eval)(call);
}

function bootstrap(request, document = globalThis.document) {
    const call = `(${__bootstrapSource})(${JSON.stringify(request)}, __procedural)`;
    const answer = (0, eval)(call);
    return JSON.parse(answer);
}

function picker(command, options = null) {
    const call = `(${__pickerSource})(${JSON.stringify(command)}, ${JSON.stringify(options)})`;
    return (0, eval)(call);
}

function byId(elements, id) {
    return elements.filter((element) => element.id === id);
}

function styleText(document) {
    const head = document.head;
    const styles = head.children.filter((child) => child.localName === "style");
    return styles.map((style) => style.textContent).join("\n");
}
