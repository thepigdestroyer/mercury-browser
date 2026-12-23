// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! A small, tolerant HTML parser, tree and serialiser.
//!
//! The input is what a browser serialises from a real page
//! (`document.documentElement.outerHTML`), so it is well-formed enough: this parser
//! does not try to be the HTML specification's tree construction. It handles tags
//! and attributes, comments and doctypes, raw-text elements, void elements, the
//! implied end tags that matter for article content, and character references.
//! The tree is deliberately plain ([`Document`] -> [`Node`] -> [`Element`]) so that
//! extraction and sanitising can walk and rewrite it.

/// A parsed document: the children of the synthetic root.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Document {
    /// The top-level nodes.
    pub children: Vec<Node>,
}

/// A node: an element or a run of text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Node {
    /// An element and its children.
    Element(Element),
    /// Text, with character references already decoded.
    Text(String),
}

/// An element.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Element {
    /// The tag name, lower-cased.
    pub name: String,
    /// Attributes, names lower-cased, in the order they appeared.
    pub attrs: Vec<(String, String)>,
    /// The children.
    pub children: Vec<Node>,
}

impl Element {
    /// An empty element with this (lower-case) name.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            attrs: Vec::new(),
            children: Vec::new(),
        }
    }

    /// The value of the first attribute with this name.
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// Whether the attribute is present.
    pub fn has_attr(&self, name: &str) -> bool {
        self.attr(name).is_some()
    }

    /// Sets (or adds) an attribute.
    pub fn set_attr(&mut self, name: &str, value: impl Into<String>) {
        let value = value.into();
        if let Some((_, existing)) = self.attrs.iter_mut().find(|(key, _)| key == name) {
            *existing = value;
        } else {
            self.attrs.push((name.to_owned(), value));
        }
    }

    /// Removes every attribute with this name.
    pub fn remove_attr(&mut self, name: &str) {
        self.attrs.retain(|(key, _)| key != name);
    }

    /// The text of this element and its descendants.
    pub fn text_content(&self) -> String {
        let mut text = String::new();
        for child in &self.children {
            child.push_text(&mut text);
        }
        text
    }

    /// The first descendant (or self) with this tag name.
    pub fn find(&self, name: &str) -> Option<&Element> {
        if self.name == name {
            return Some(self);
        }
        self.children.iter().find_map(|child| match child {
            Node::Element(element) => element.find(name),
            Node::Text(_) => None,
        })
    }

    /// Serialises this element as HTML.
    pub fn serialize(&self) -> String {
        Node::Element(self.clone()).serialize()
    }
}

impl Node {
    fn push_text(&self, out: &mut String) {
        match self {
            Node::Text(text) => out.push_str(text),
            Node::Element(element) => {
                for child in &element.children {
                    child.push_text(out);
                }
            }
        }
    }

    /// The text of this node and its descendants.
    pub fn text_content(&self) -> String {
        let mut text = String::new();
        self.push_text(&mut text);
        text
    }

    /// Serialises this node as HTML.
    pub fn serialize(&self) -> String {
        let mut out = String::new();
        write_node(self, &mut out);
        out
    }
}

impl Document {
    /// The text of the whole document.
    pub fn text_content(&self) -> String {
        let mut text = String::new();
        for child in &self.children {
            child.push_text(&mut text);
        }
        text
    }

    /// Serialises the document as HTML.
    pub fn serialize(&self) -> String {
        let mut out = String::new();
        for child in &self.children {
            write_node(child, &mut out);
        }
        out
    }

    /// The first element with this tag name anywhere in the document.
    pub fn find(&self, name: &str) -> Option<&Element> {
        self.children.iter().find_map(|child| match child {
            Node::Element(element) => element.find(name),
            Node::Text(_) => None,
        })
    }
}

/// Parses `html` into a [`Document`].
pub fn parse(html: &str) -> Document {
    let tokens = Lexer::new(html).tokens();
    build(tokens)
}

/// Escapes text for an HTML text node.
pub fn escape_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(c),
        }
    }
    out
}

/// Escapes a value for a double-quoted HTML attribute.
pub fn escape_attribute(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '<' => out.push_str("&lt;"),
            _ => out.push(c),
        }
    }
    out
}

fn write_node(node: &Node, out: &mut String) {
    match node {
        Node::Text(text) => out.push_str(&escape_text(text)),
        Node::Element(element) => {
            out.push('<');
            out.push_str(&element.name);
            for (name, value) in &element.attrs {
                out.push(' ');
                out.push_str(name);
                out.push_str("=\"");
                out.push_str(&escape_attribute(value));
                out.push('"');
            }
            out.push('>');
            for child in &element.children {
                write_node(child, out);
            }
            if !is_void(&element.name) {
                out.push_str("</");
                out.push_str(&element.name);
                out.push('>');
            }
        }
    }
}

/// Elements that never have an end tag.
pub fn is_void(name: &str) -> bool {
    matches!(
        name,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

// ---- the tokeniser ----

#[derive(Debug, PartialEq, Eq)]
enum RawToken {
    Start {
        name: String,
        attrs: Vec<(String, String)>,
        self_closing: bool,
    },
    End {
        name: String,
    },
    Text(String),
}

struct Lexer<'a> {
    input: &'a str,
    pos: usize,
    /// Text to hand out before reading more input: the contents of an RCDATA element
    /// (`title`, `textarea`), whose end tag was consumed with its start tag.
    pending_text: Option<String>,
}

impl<'a> Lexer<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            input,
            pos: 0,
            pending_text: None,
        }
    }

    fn rest(&self) -> &'a str {
        &self.input[self.pos..]
    }

    fn advance(&mut self, bytes: usize) {
        self.pos = (self.pos + bytes).min(self.input.len());
    }

    fn tokens(mut self) -> Vec<RawToken> {
        let mut tokens = Vec::new();
        while let Some(token) = self.next_token() {
            tokens.push(token);
        }
        tokens
    }

    fn next_token(&mut self) -> Option<RawToken> {
        if let Some(text) = self.pending_text.take() {
            return Some(RawToken::Text(text));
        }
        loop {
            let rest = self.rest();
            if rest.is_empty() {
                return None;
            }
            if let Some(stripped) = rest.strip_prefix("<!--") {
                match stripped.find("-->") {
                    Some(end) => self.advance(4 + end + 3),
                    None => self.advance(rest.len()),
                }
                continue;
            }
            if rest.starts_with("<!") || rest.starts_with("<?") {
                match rest.find('>') {
                    Some(end) => self.advance(end + 1),
                    None => self.advance(rest.len()),
                }
                continue;
            }
            if let Some(after) = rest.strip_prefix("</") {
                let name = take_name(after);
                let consumed = 2 + name.len();
                self.advance(consumed);
                if let Some(close) = self.rest().find('>') {
                    self.advance(close + 1);
                } else {
                    self.advance(self.rest().len());
                }
                if name.is_empty() {
                    continue;
                }
                return Some(RawToken::End {
                    name: name.to_ascii_lowercase(),
                });
            }
            if rest.starts_with('<') && rest[1..].starts_with(|c: char| c.is_ascii_alphabetic()) {
                return Some(self.start_tag());
            }
            // Text up to the next tag (or the end).
            let end = rest.find('<').unwrap_or(rest.len());
            let text = &rest[..end];
            self.advance(end);
            if text.is_empty() {
                // A '<' that begins nothing we understand: keep it as text.
                let c = self.rest().chars().next()?;
                let mut text = String::new();
                text.push(c);
                self.advance(c.len_utf8());
                return Some(RawToken::Text(text));
            }
            return Some(RawToken::Text(decode_entities(text)));
        }
    }

    fn start_tag(&mut self) -> RawToken {
        self.advance(1); // '<'
        let name = take_name(self.rest()).to_ascii_lowercase();
        self.advance(take_name(self.rest()).len());
        let mut attrs = Vec::new();
        let mut self_closing = false;
        loop {
            skip_whitespace(self);
            let rest = self.rest();
            if rest.is_empty() {
                break;
            }
            if rest.starts_with('>') {
                self.advance(1);
                break;
            }
            if rest.starts_with("/>") {
                self.advance(2);
                self_closing = true;
                break;
            }
            if rest.starts_with('/') {
                self.advance(1);
                continue;
            }
            let attr_name = take_attr_name(rest);
            if attr_name.is_empty() {
                self.advance(rest.chars().next().map_or(1, char::len_utf8));
                continue;
            }
            self.advance(attr_name.len());
            skip_whitespace(self);
            let mut value = String::new();
            if self.rest().starts_with('=') {
                self.advance(1);
                skip_whitespace(self);
                let rest = self.rest();
                if rest.starts_with('"') || rest.starts_with('\'') {
                    let quote = rest.chars().next().unwrap_or('"');
                    if let Some(end) = rest[1..].find(quote) {
                        value = rest[1..1 + end].to_owned();
                        self.advance(1 + end + 1);
                    } else {
                        value = rest[1..].to_owned();
                        self.advance(rest.len());
                    }
                } else {
                    let end = rest
                        .find(|c: char| c.is_whitespace() || c == '>')
                        .unwrap_or(rest.len());
                    value = rest[..end].to_owned();
                    self.advance(end);
                }
            }
            attrs.push((attr_name.to_ascii_lowercase(), decode_entities(&value)));
        }
        if matches!(name.as_str(), "script" | "style") {
            self.skip_raw_text(&name);
        } else if matches!(name.as_str(), "title" | "textarea") {
            // RCDATA: text up to the matching end tag, with character references
            // decoded and no tags parsed.
            let content = match self.take_raw_text(&name) {
                Some(content) => content,
                None => {
                    let rest = self.rest().to_owned();
                    self.advance(rest.len());
                    rest
                }
            };
            self.pending_text = Some(decode_entities(&content));
        }
        RawToken::Start {
            name,
            attrs,
            self_closing,
        }
    }

    /// Consumes the content and the end tag of a raw-text element.
    fn skip_raw_text(&mut self, name: &str) {
        if self.take_raw_text(name).is_none() {
            // An unclosed raw-text element runs to the end of the input.
            self.advance(self.rest().len());
        }
    }

    /// Consumes a raw-text element's content up to its end tag (which is left for the
    /// tokeniser to read as an end tag); returns the content, if the end tag was found.
    fn take_raw_text(&mut self, name: &str) -> Option<String> {
        let rest = self.rest();
        let needle = format!("</{name}");
        let lower = rest.to_ascii_lowercase();
        let start = lower.find(&needle)?;
        let content = rest[..start].to_owned();
        self.advance(start);
        Some(content)
    }
}

fn skip_whitespace(lexer: &mut Lexer<'_>) {
    let rest = lexer.rest();
    let end = rest
        .find(|c: char| !c.is_ascii_whitespace())
        .unwrap_or(rest.len());
    lexer.advance(end);
}

fn take_name(input: &str) -> &str {
    let end = input
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':')))
        .unwrap_or(input.len());
    &input[..end]
}

fn take_attr_name(input: &str) -> &str {
    let end = input
        .find(|c: char| c.is_ascii_whitespace() || matches!(c, '=' | '>' | '/' | '<'))
        .unwrap_or(input.len());
    &input[..end]
}

// ---- the tree builder ----

fn build(tokens: Vec<RawToken>) -> Document {
    let mut document = Document::default();
    let mut stack: Vec<Element> = Vec::new();
    for token in tokens {
        match token {
            RawToken::Text(text) => {
                if !text.is_empty() {
                    attach(&mut document, &mut stack, Node::Text(text));
                }
            }
            RawToken::Start {
                name,
                attrs,
                self_closing,
            } => {
                close_implied(&mut document, &mut stack, &name);
                let element = Element {
                    name: name.clone(),
                    attrs,
                    children: Vec::new(),
                };
                if self_closing || is_void(&name) {
                    attach(&mut document, &mut stack, Node::Element(element));
                } else {
                    stack.push(element);
                }
            }
            RawToken::End { name } => {
                if let Some(index) = stack.iter().rposition(|element| element.name == name) {
                    while stack.len() > index {
                        let element = stack.pop().expect("the stack is not empty here");
                        attach(&mut document, &mut stack, Node::Element(element));
                    }
                }
            }
        }
    }
    while let Some(element) = stack.pop() {
        attach(&mut document, &mut stack, Node::Element(element));
    }
    document
}

fn attach(document: &mut Document, stack: &mut [Element], node: Node) {
    match stack.last_mut() {
        Some(parent) => parent.children.push(node),
        None => document.children.push(node),
    }
}

/// Pops elements that an HTML parser would have closed before this start tag.
fn close_implied(document: &mut Document, stack: &mut Vec<Element>, name: &str) {
    let closes_p = matches!(
        name,
        "address"
            | "article"
            | "aside"
            | "blockquote"
            | "details"
            | "div"
            | "dl"
            | "fieldset"
            | "figcaption"
            | "figure"
            | "footer"
            | "form"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "header"
            | "hr"
            | "main"
            | "menu"
            | "nav"
            | "ol"
            | "p"
            | "pre"
            | "section"
            | "table"
            | "ul"
    );
    let mut close: &[&str] = &[];
    if closes_p {
        close = &["p"];
    } else if name == "li" {
        close = &["li"];
    } else if matches!(name, "dt" | "dd") {
        close = &["dt", "dd"];
    } else if name == "tr" {
        close = &["tr", "td", "th"];
    } else if matches!(name, "td" | "th") {
        close = &["td", "th"];
    } else if matches!(name, "thead" | "tbody" | "tfoot") {
        close = &["thead", "tbody", "tfoot", "tr", "td", "th"];
    } else if name == "option" {
        close = &["option"];
    } else if matches!(name, "h1" | "h2" | "h3" | "h4" | "h5" | "h6") {
        close = &["h1", "h2", "h3", "h4", "h5", "h6"];
    } else if name == "a" {
        close = &["a"];
    }
    if close.is_empty() {
        return;
    }
    if let Some(index) = stack
        .iter()
        .rposition(|element| close.contains(&element.name.as_str()))
    {
        while stack.len() > index {
            let element = stack.pop().expect("the stack is not empty here");
            attach(document, stack, Node::Element(element));
        }
    }
}

// ---- character references ----

/// Decodes the named and numeric character references in `input`.
pub fn decode_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(index) = rest.find('&') {
        out.push_str(&rest[..index]);
        rest = &rest[index..];
        match decode_one(rest) {
            Some((decoded, consumed)) => {
                out.push_str(&decoded);
                rest = &rest[consumed..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn decode_one(input: &str) -> Option<(String, usize)> {
    debug_assert!(input.starts_with('&'));
    let end = input.find(';')?;
    if end > 32 {
        return None;
    }
    let name = &input[1..end];
    let decoded = if let Some(number) = name.strip_prefix('#') {
        let value = if let Some(hex) = number.strip_prefix(['x', 'X']) {
            u32::from_str_radix(hex, 16).ok()?
        } else {
            number.parse::<u32>().ok()?
        };
        char::from_u32(value)?.to_string()
    } else {
        named_entity(name)?.to_owned()
    };
    Some((decoded, end + 1))
}

fn named_entity(name: &str) -> Option<&'static str> {
    Some(match name {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => "\u{a0}",
        "copy" => "\u{a9}",
        "reg" => "\u{ae}",
        "trade" => "\u{2122}",
        "mdash" => "\u{2014}",
        "ndash" => "\u{2013}",
        "hellip" => "\u{2026}",
        "laquo" => "\u{ab}",
        "raquo" => "\u{bb}",
        "lsquo" => "\u{2018}",
        "rsquo" => "\u{2019}",
        "ldquo" => "\u{201c}",
        "rdquo" => "\u{201d}",
        "bull" => "\u{2022}",
        "middot" => "\u{b7}",
        "times" => "\u{d7}",
        "divide" => "\u{f7}",
        "deg" => "\u{b0}",
        "plusmn" => "\u{b1}",
        "frac12" => "\u{bd}",
        "frac14" => "\u{bc}",
        "frac34" => "\u{be}",
        "sup2" => "\u{b2}",
        "sup3" => "\u{b3}",
        "euro" => "\u{20ac}",
        "pound" => "\u{a3}",
        "yen" => "\u{a5}",
        "cent" => "\u{a2}",
        "sect" => "\u{a7}",
        "para" => "\u{b6}",
        "dagger" => "\u{2020}",
        "Dagger" => "\u{2021}",
        "permil" => "\u{2030}",
        "larr" => "\u{2190}",
        "uarr" => "\u{2191}",
        "rarr" => "\u{2192}",
        "darr" => "\u{2193}",
        "harr" => "\u{2194}",
        "hearts" => "\u{2665}",
        "spades" => "\u{2660}",
        "clubs" => "\u{2663}",
        "diams" => "\u{2666}",
        "ensp" => "\u{2002}",
        "emsp" => "\u{2003}",
        "thinsp" => "\u{2009}",
        "shy" => "\u{ad}",
        "eacute" => "\u{e9}",
        "egrave" => "\u{e8}",
        "agrave" => "\u{e0}",
        "ccedil" => "\u{e7}",
        "ntilde" => "\u{f1}",
        "ouml" => "\u{f6}",
        "auml" => "\u{e4}",
        "uuml" => "\u{fc}",
        "szlig" => "\u{df}",
        "iexcl" => "\u{a1}",
        "iquest" => "\u{bf}",
        "alpha" => "\u{3b1}",
        "beta" => "\u{3b2}",
        "gamma" => "\u{3b3}",
        "delta" => "\u{3b4}",
        "pi" => "\u{3c0}",
        "sigma" => "\u{3c3}",
        "omega" => "\u{3c9}",
        "lambda" => "\u{3bb}",
        "mu" => "\u{3bc}",
        _ => return None,
    })
}
