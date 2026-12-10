// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
// The cosmetic page scripts' cases, run by `cosmetic_scripts.rs` in boa_engine against the fake
// DOM of `fake_dom.js`.

// ---------------------------------------------------------------- procedural.js

defineCase("a css selector finds the elements", () => {
    page(
        el("div", { id: "ad1", classes: ["ad"] }),
        el("div", { id: "content", classes: ["content"] }),
        el("div", { id: "ad2", classes: ["ad"] })
    );
    const found = procedural({ selector: [{ type: "css-selector", arg: ".ad" }] });
    assertDeepEqual(found.map((element) => element.id), ["ad1", "ad2"]);
});

defineCase("a filter given as the engine's JSON text is parsed", () => {
    page(el("p", { id: "ad", classes: ["ad"] }));
    const found = procedural('{"selector":[{"type":"css-selector","arg":".ad"}]}');
    assertDeepEqual(found.map((element) => element.id), ["ad"]);
});

defineCase("a second css-selector keeps the first match's descendants", () => {
    page(
        el("section", { id: "outer", classes: ["ad"] }, el("p", { id: "inner", classes: ["inner"] })),
        el("p", { id: "other", classes: ["inner"] })
    );
    const found = procedural({
        selector: [
            { type: "css-selector", arg: ".ad" },
            { type: "css-selector", arg: ".inner" },
        ],
    });
    assertDeepEqual(found.map((element) => element.id), ["inner"]);

    // A leading combinator is scoped to the element being searched.
    const child = procedural({
        selector: [
            { type: "css-selector", arg: ".ad" },
            { type: "css-selector", arg: "> .inner" },
        ],
    });
    assertDeepEqual(child.map((element) => element.id), ["inner"]);
});

defineCase("has-text keeps the elements that contain the text, any case", () => {
    page(
        el("div", { id: "sponsored", classes: ["card"], text: "Sponsored by Acme" }),
        el("div", { id: "news", classes: ["card"], text: "Today's news" })
    );
    const found = procedural({
        selector: [
            { type: "css-selector", arg: ".card" },
            { type: "has-text", arg: "sponsored" },
        ],
    });
    assertDeepEqual(found.map((element) => element.id), ["sponsored"]);
});

defineCase("min-text-length keeps the long elements", () => {
    page(el("p", { id: "short", text: "hi" }), el("p", { id: "long", text: "a".repeat(100) }));
    const found = procedural({
        selector: [
            { type: "css-selector", arg: "p" },
            { type: "min-text-length", arg: "50" },
        ],
    });
    assertDeepEqual(found.map((element) => element.id), ["long"]);
});

defineCase("matches-css reads the computed style", () => {
    page(
        el("div", { id: "hidden", computed: { display: "none" } }),
        el("div", { id: "shown", computed: { display: "block" } })
    );
    const hidden = procedural({
        selector: [
            { type: "css-selector", arg: "div" },
            { type: "matches-css", arg: "display: none" },
        ],
    });
    assertDeepEqual(hidden.map((element) => element.id), ["hidden"]);

    const both = procedural({
        selector: [
            { type: "css-selector", arg: "div" },
            { type: "matches-css", arg: "display" },
        ],
    });
    assertDeepEqual(both.map((element) => element.id), ["hidden", "shown"]);
});

defineCase("matches-attr reads attributes", () => {
    page(
        el("a", { id: "ad", attributes: { "data-ad": "1", href: "https://ads.example/x" } }),
        el("a", { id: "plain", attributes: { href: "https://example.com/" } })
    );
    const named = procedural({
        selector: [
            { type: "css-selector", arg: "a" },
            { type: "matches-attr", arg: "data-ad" },
        ],
    });
    assertDeepEqual(named.map((element) => element.id), ["ad"]);

    const prefixed = procedural({
        selector: [
            { type: "css-selector", arg: "a" },
            { type: "matches-attr", arg: 'href^="https://ads."' },
        ],
    });
    assertDeepEqual(prefixed.map((element) => element.id), ["ad"]);
});

defineCase("matches-attr reads suffixed and contained values", () => {
    page(
        el("a", { id: "ad", attributes: { href: "https://ads.example/x" } }),
        el("a", { id: "plain", attributes: { href: "https://example.com/" } })
    );
    const filter = (arg) =>
        procedural({
            selector: [
                { type: "css-selector", arg: "a" },
                { type: "matches-attr", arg },
            ],
        }).map((element) => element.id);

    assertDeepEqual(filter('href$="/x"'), ["ad"]);
    assertDeepEqual(filter('href*="ads."'), ["ad"]);
    assertDeepEqual(filter('href="https://example.com/"'), ["plain"]);
});

defineCase("matches-path tests the document path", () => {
    const document = page(el("div", { id: "one" }));
    document.location.href = "https://example.com/articles/123";
    const hit = procedural({
        selector: [
            { type: "css-selector", arg: "div" },
            { type: "matches-path", arg: "/articles/" },
        ],
    });
    assertDeepEqual(hit.map((element) => element.id), ["one"]);

    const miss = procedural({
        selector: [
            { type: "css-selector", arg: "div" },
            { type: "matches-path", arg: "^/shop" },
        ],
    });
    assertDeepEqual(miss, []);
});

defineCase("upward replaces an element with its matching ancestor", () => {
    page(el("section", { id: "wrapper" }, el("div", { id: "inner", classes: ["ad-slot"] })));
    const found = procedural({
        selector: [
            { type: "css-selector", arg: ".ad-slot" },
            { type: "upward", arg: "section" },
        ],
    });
    assertDeepEqual(found.map((element) => element.id), ["wrapper"]);
});

defineCase("xpath finds the snapshot's element nodes", () => {
    const document = page(el("div", { id: "x" }));
    document._xpath["//div"] = [document.querySelectorAll("div")[0]];
    const found = procedural({ selector: [{ type: "xpath", arg: "//div" }] });
    assertDeepEqual(found.map((element) => element.id), ["x"]);
});

defineCase("xpath keeps each node once", () => {
    const document = page(el("div", { id: "x" }));
    const node = document.querySelectorAll("div")[0];
    document._xpath["//div"] = [node, node];
    const found = procedural({ selector: [{ type: "xpath", arg: "//div" }] });
    assertDeepEqual(found.map((element) => element.id), ["x"]);
});

defineCase("an unsupported operator answers empty, never throws", () => {
    page(el("div", { id: "ad", classes: ["ad"] }));
    assertDeepEqual(
        procedural({
            selector: [
                { type: "css-selector", arg: ".ad" },
                { type: "matches-css-before", arg: "content: x" },
            ],
        }),
        []
    );
    assertDeepEqual(
        procedural({
            selector: [
                { type: "css-selector", arg: ".ad" },
                { type: "something-new", arg: "x" },
            ],
        }),
        []
    );
});

defineCase("a malformed filter answers empty, never throws", () => {
    page(el("div", { id: "ad", classes: ["ad"] }));
    assertDeepEqual(procedural("not json"), []);
    assertDeepEqual(procedural({ selector: "no" }), []);
    assertDeepEqual(procedural({ selector: [{ type: 5 }] }), []);
    assertDeepEqual(procedural(null), []);
});

defineCase("a broken selector on the page answers empty, never throws", () => {
    const document = page(el("div", { id: "ad", classes: ["ad"] }));
    document.querySelectorAll = () => {
        throw new Error("broken");
    };
    assertDeepEqual(procedural({ selector: [{ type: "css-selector", arg: ".ad" }] }), []);
});

defineCase("the element limit is kept", () => {
    const children = [];
    for (let index = 0; index < 5001; index++) {
        children.push(el("div", { id: `m${index}`, classes: ["many"] }));
    }
    page(...children);
    const found = procedural({ selector: [{ type: "css-selector", arg: ".many" }] });
    assertEqual(found.length, 5000);
});

// ---------------------------------------------------------------- bootstrap.js

defineCase("hide rules become one style element", () => {
    const document = page(el("div", { classes: ["ad"] }));
    bootstrap({ hide: [".ad"] });
    assertEqual(
        styleText(document),
        ".ad { display: none !important; }"
    );
});

defineCase("a selector that would end its rule is skipped, the rest apply", () => {
    const document = page(el("div", { classes: ["ad"] }));
    bootstrap({ hide: [".ad { color: red }", ".tracker"] });
    const text = styleText(document);
    assertTrue(!text.includes("color: red"), text);
    assertTrue(text.includes(".tracker { display: none !important; }"), text);
});

defineCase("a selector with a comment or a trailing escape is skipped", () => {
    const document = page(el("div", { classes: ["ad"] }));
    bootstrap({ hide: [".ad/*", ".ad */", ".ad\\", ".tracker"] });
    const text = styleText(document);
    assertTrue(!text.includes(".ad"), text);
    assertTrue(text.includes(".tracker { display: none !important; }"), text);
});

defineCase("zapped selectors and Boosts CSS are added", () => {
    const document = page(el("div", {}));
    bootstrap({ zapped: [".banner"], css: "body { color: red; }" });
    const text = styleText(document);
    assertTrue(text.includes(".banner { display: none !important; }"), text);
    assertTrue(text.includes("body { color: red; }"), text);
});

defineCase("style actions from the lists are added", () => {
    const document = page(el("div", { classes: ["ad"] }));
    bootstrap({ style: [{ selector: ".ad", style: "color: red" }] });
    assertTrue(styleText(document).includes(".ad { color: red; }"), styleText(document));
});

defineCase("procedural filters hide their matches", () => {
    const document = page(
        el("div", { id: "ad", classes: ["ad"], text: "Sponsored" }),
        el("div", { id: "news", classes: ["ad"], text: "News" })
    );
    const filter = JSON.stringify({
        selector: [
            { type: "css-selector", arg: ".ad" },
            { type: "has-text", arg: "Sponsored" },
        ],
    });
    const answer = bootstrap({ procedural: [filter] });
    assertEqual(answer.procedural, 1);
    assertTrue(
        document.querySelectorAll("#ad")[0].style.cssText.includes("display: none !important"),
        document.querySelectorAll("#ad")[0].style.cssText
    );
    assertEqual(document.querySelectorAll("#news")[0].style.cssText, "");
});

defineCase("a procedural style action is applied", () => {
    const document = page(el("div", { id: "ad", classes: ["ad"] }));
    const filter = JSON.stringify({
        selector: [{ type: "css-selector", arg: ".ad" }],
        action: { type: "style", arg: "opacity: 0" },
    });
    bootstrap({ procedural: [filter] });
    const ad = document.querySelectorAll("#ad")[0];
    assertTrue(ad.style.cssText.includes("opacity: 0"), ad.style.cssText);
});

defineCase("a procedural remove action removes the element", () => {
    const document = page(el("div", { id: "ad", classes: ["ad"] }), el("p", { id: "kept" }));
    const filter = JSON.stringify({
        selector: [{ type: "css-selector", arg: ".ad" }],
        action: { type: "remove" },
    });
    bootstrap({ procedural: [filter] });
    assertEqual(document.querySelectorAll("#ad").length, 0);
    assertEqual(document.querySelectorAll("#kept").length, 1);
});

defineCase("scriptlets run once", () => {
    page(el("div", {}));
    delete globalThis.__scriptletRuns;
    bootstrap({ scriptlets: "globalThis.__scriptletRuns = (globalThis.__scriptletRuns || 0) + 1;" });
    assertEqual(globalThis.__scriptletRuns, 1);
});

defineCase("the answer lists classes and ids, sorted", () => {
    page(
        el("div", { id: "b", classes: ["z", "a"] }),
        el("div", { id: "a", classes: ["m"] })
    );
    const answer = bootstrap({ report: true });
    assertDeepEqual(answer.classes, ["a", "m", "z"]);
    assertDeepEqual(answer.ids, ["a", "b"]);
});

defineCase("the class and id answer is bounded", () => {
    const classes = [];
    for (let index = 0; index < 20001; index++) {
        classes.push(`c${index}`);
    }
    page(el("div", { id: "x", classes }));
    const answer = bootstrap({ report: true });
    assertEqual(answer.classes.length, 20000);
    assertDeepEqual(answer.ids, ["x"]);
});

defineCase("page text is quoted, not pasted, into the answer", () => {
    page(el("div", { classes: ['a"b\\c'] }));
    const answer = bootstrap({ report: true });
    assertDeepEqual(answer.classes, ['a"b\\c']);
});

defineCase("a hostile document does not break the answer", () => {
    const document = page(el("div", { id: "x" }));
    document.createElement = () => {
        throw new Error("no style for you");
    };
    const answer = bootstrap({ hide: [".ad"], report: true });
    assertDeepEqual(answer.classes, []);
    assertDeepEqual(answer.ids, ["x"]);
});

defineCase("new elements are re-checked by the mutation observer", () => {
    const document = page(el("div", { id: "first", classes: ["ad"], text: "Sponsored" }));
    const filter = JSON.stringify({
        selector: [
            { type: "css-selector", arg: ".ad" },
            { type: "has-text", arg: "Sponsored" },
        ],
    });
    bootstrap({ procedural: [filter] });
    const observer = globalThis.__lastObserver;
    assertTrue(observer !== undefined, "the observer was installed");

    const later = el("div", { id: "later", classes: ["ad"], text: "Sponsored" });
    document.documentElement.children[1].append(later);
    observer._callback();

    assertTrue(later.style.cssText.includes("display: none !important"), later.style.cssText);
});

// ---------------------------------------------------------------- picker.js

defineCase("poll is idle before start", () => {
    page(el("div", {}));
    delete globalThis.__mercuryElementPicker;
    assertEqual(picker("poll"), '{"state":"idle"}');
});

defineCase("start installs the picker and poll says picking", () => {
    page(el("div", {}));
    assertEqual(picker("start"), "started");
    assertEqual(picker("poll"), '{"state":"picking"}');
    picker("stop");
});

defineCase("a click picks the id selector", () => {
    const document = page(el("div", { id: "banner" }));
    picker("start");
    document.dispatch("click", {
        target: document.querySelectorAll("#banner")[0],
        preventDefault() {},
        stopPropagation() {},
    });
    assertEqual(picker("poll"), '{"state":"picked","selector":"#banner"}');
    picker("stop");
});

defineCase("an id that is not ascii is escaped losslessly", () => {
    // `#caf` would name the other element: the accented id must keep its accent.
    const document = page(el("div", { id: "café" }), el("div", { id: "caf" }));
    picker("start");
    document.dispatch("click", {
        target: document.querySelectorAll("#café")[0],
        preventDefault() {},
        stopPropagation() {},
    });
    assertEqual(picker("poll"), '{"state":"picked","selector":"#café"}');
    picker("stop");
});

defineCase("a class chain when there is no id", () => {
    const document = page(el("div", { classes: ["promo"] }));
    picker("start");
    document.dispatch("click", {
        target: document.querySelectorAll(".promo")[0],
        preventDefault() {},
        stopPropagation() {},
    });
    assertEqual(picker("poll"), '{"state":"picked","selector":"div.promo"}');
    picker("stop");
});

defineCase("a child path when nothing else is unique", () => {
    const document = page(el("div", {}, el("p", {}), el("p", {})));
    picker("start");
    document.dispatch("click", {
        target: document.querySelectorAll("p")[1],
        preventDefault() {},
        stopPropagation() {},
    });
    const answer = JSON.parse(picker("poll"));
    assertEqual(answer.state, "picked");
    assertTrue(answer.selector.includes(":nth-of-type(2)"), answer.selector);
    picker("stop");
});

defineCase("escape cancels the picker", () => {
    const document = page(el("div", {}));
    picker("start");
    document.dispatch("keydown", { key: "Escape" });
    assertEqual(picker("poll"), '{"state":"cancelled"}');
    picker("stop");
});

defineCase("stop removes the overlay and the state", () => {
    page(el("div", {}));
    picker("start");
    assertEqual(picker("stop"), "stopped");
    assertEqual(picker("poll"), '{"state":"idle"}');
});
