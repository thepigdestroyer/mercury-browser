// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! What a form field is for.
//!
//! The page's markup is the only evidence: the `autocomplete` attribute (the HTML spec's
//! tokens, which are authoritative when present), the input type, and the words in the field's
//! name, id, placeholder and label. The result is a hint for a menu the user chooses from,
//! never an automatic fill: a wrong answer costs one confusing row, not a misplaced password.

/// The kind of `<input>` a field is, as far as classification needs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum InputKind {
    /// `type=text`, a missing type, and every type that behaves like text.
    #[default]
    Text,
    /// `type=search`.
    Search,
    /// `type=email`.
    Email,
    /// `type=tel`.
    Tel,
    /// `type=url`.
    Url,
    /// `type=password`.
    Password,
    /// `type=number`.
    Number,
    /// `type=date` and the other date and time types.
    Date,
    /// `type=hidden`.
    Hidden,
    /// A checkbox, radio, button, file input and everything else that takes no typed value.
    Other,
}

/// One field of a form, as the page's markup describes it.
///
/// Build it with [`FieldDescriptor::new`] and the chained setters; every optional signal is
/// absent by default.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FieldDescriptor {
    /// The `<input>` type.
    pub input: InputKind,
    /// The `name` attribute.
    pub name: Option<String>,
    /// The `id` attribute.
    pub id: Option<String>,
    /// The `autocomplete` attribute, verbatim.
    pub autocomplete: Option<String>,
    /// The `placeholder` attribute.
    pub placeholder: Option<String>,
    /// The field's label text, if it has one.
    pub label: Option<String>,
    /// Whether the form containing the field has a password control.
    pub form_has_password: bool,
    /// How many password controls the form containing the field has.
    pub form_password_count: u8,
}

impl FieldDescriptor {
    /// A field of the given input kind and no other signal.
    pub fn new(input: InputKind) -> Self {
        Self {
            input,
            ..Self::default()
        }
    }

    /// Sets the `name` attribute.
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Sets the `id` attribute.
    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Sets the `autocomplete` attribute.
    pub fn autocomplete(mut self, autocomplete: impl Into<String>) -> Self {
        self.autocomplete = Some(autocomplete.into());
        self
    }

    /// Sets the `placeholder` attribute.
    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = Some(placeholder.into());
        self
    }

    /// Sets the label text.
    pub fn labelled(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Sets the form's password facts.
    pub fn in_password_form(mut self, password_fields: u8) -> Self {
        self.form_has_password = password_fields > 0;
        self.form_password_count = password_fields;
        self
    }
}

/// What a field is for, as far as autofill cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FieldPurpose {
    /// A login's user name (or the identity field a login form asks for).
    Username,
    /// An email address.
    Email,
    /// The password of an existing login.
    Password,
    /// A password being created or repeated (sign-up, change password).
    NewPassword,
    /// A one-time code (two-factor, email code).
    OneTimeCode,
    /// A person's whole name.
    FullName,
    /// A first/given name.
    GivenName,
    /// A middle name or initial.
    MiddleName,
    /// A last/family name.
    FamilyName,
    /// A company or organisation.
    Organization,
    /// A phone number.
    Phone,
    /// A complete postal address in one field.
    StreetAddress,
    /// The first line of an address.
    AddressLine1,
    /// The second line (apartment, suite, unit).
    AddressLine2,
    /// The third line.
    AddressLine3,
    /// A city or town.
    City,
    /// A state, province or region.
    Region,
    /// A postal code.
    PostalCode,
    /// A country.
    Country,
    /// The name printed on a payment card.
    CardholderName,
    /// A payment card number.
    CardNumber,
    /// A card's expiry as one field.
    CardExpiry,
    /// A card's expiry month.
    CardExpiryMonth,
    /// A card's expiry year.
    CardExpiryYear,
    /// A card's security code (CVV/CVC).
    CardSecurityCode,
    /// A card's network or type.
    CardType,
    /// A search box.
    Search,
    /// A web address.
    Url,
    /// Nothing recognisable.
    Unknown,
}

/// Which signal decided a classification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClassificationSignal {
    /// The `autocomplete` attribute.
    Autocomplete,
    /// The `<input>` type.
    InputType,
    /// Words in the field's name, id, placeholder or label.
    Keyword,
    /// The rest of the form (a second password field, a user-name field before a login).
    FormContext,
    /// No signal.
    None,
}

/// A field's purpose and the signal that decided it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FieldClassification {
    /// What the field is for.
    pub purpose: FieldPurpose,
    /// Why.
    pub signal: ClassificationSignal,
}

impl FieldClassification {
    const fn new(purpose: FieldPurpose, signal: ClassificationSignal) -> Self {
        Self { purpose, signal }
    }

    const fn unknown() -> Self {
        Self::new(FieldPurpose::Unknown, ClassificationSignal::None)
    }
}

/// Classifies one field from its own markup.
///
/// The purpose is a hint for the menu, not a secrecy guarantee. Keyword precedence (spec §3) is
/// deliberate, so a `type=password` control named `login` classifies as
/// [`FieldPurpose::Username`] and one named `email` as [`FieldPurpose::Email`]. Anything that
/// must never remember or expose a secret (form history, T10) therefore gates on the engine's
/// `input_type`/`InputKind`, not on the purpose alone.
pub fn classify(field: &FieldDescriptor) -> FieldClassification {
    // A hidden field or a control that takes no typed value is never offered anything, even if
    // its name says "password": that is how a "remember me" checkbox would otherwise become a
    // credential field.
    if matches!(field.input, InputKind::Hidden | InputKind::Other) {
        return FieldClassification::unknown();
    }
    if let Some(purpose) = autocomplete_purpose(field.autocomplete.as_deref()) {
        return FieldClassification::new(purpose, ClassificationSignal::Autocomplete);
    }
    let tokens = field_tokens(field);
    if let Some(purpose) = keyword_purpose(&tokens) {
        return FieldClassification::new(purpose, ClassificationSignal::Keyword);
    }
    if let Some(purpose) = input_purpose(field.input) {
        return FieldClassification::new(purpose, ClassificationSignal::InputType);
    }
    FieldClassification::unknown()
}

/// Classifies a form's fields together, fixing up what one field cannot see.
///
/// Two password controls make a sign-up or change-password form: a plain password field
/// becomes [`FieldPurpose::NewPassword`] unless its markup says "current" or "old". A lone
/// password field with no explicit user-name field makes the text or email field just before it
/// the user name (the login form's usual shape).
pub fn classify_form(fields: &[FieldDescriptor]) -> Vec<FieldClassification> {
    let mut classified: Vec<FieldClassification> = fields.iter().map(classify).collect();
    let passwords: Vec<usize> = fields
        .iter()
        .enumerate()
        .filter(|(_, field)| field.input == InputKind::Password)
        .map(|(index, _)| index)
        .collect();

    if passwords.len() >= 2 {
        // The first password control may be the existing one (a change-password form) or the
        // new one (a sign-up form); the ones after it are the new password and its repeat.
        for &index in passwords.iter().skip(1) {
            if classified[index].signal == ClassificationSignal::Autocomplete
                || !matches!(
                    classified[index].purpose,
                    FieldPurpose::Password | FieldPurpose::Unknown
                )
            {
                continue;
            }
            if !mentions_current_or_old(&field_tokens(&fields[index])) {
                classified[index] = FieldClassification::new(
                    FieldPurpose::NewPassword,
                    ClassificationSignal::FormContext,
                );
            }
        }
    }

    let has_username = classified
        .iter()
        .any(|classification| classification.purpose == FieldPurpose::Username);
    if let (1, Some(&password)) = (passwords.len(), passwords.first())
        && !has_username
    {
        let user_name = (0..password).rev().find(|&index| {
            matches!(fields[index].input, InputKind::Text | InputKind::Email)
                && matches!(
                    classified[index].purpose,
                    FieldPurpose::Unknown | FieldPurpose::Email | FieldPurpose::FullName
                )
        });
        if let Some(index) = user_name {
            classified[index] =
                FieldClassification::new(FieldPurpose::Username, ClassificationSignal::FormContext);
        }
    }
    classified
}

fn mentions_current_or_old(tokens: &[String]) -> bool {
    tokens
        .iter()
        .any(|token| token == "current" || token == "old")
}

fn field_tokens(field: &FieldDescriptor) -> Vec<String> {
    let mut all = Vec::new();
    for text in [
        field.name.as_deref(),
        field.id.as_deref(),
        field.placeholder.as_deref(),
        field.label.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        all.extend(tokens(text));
    }
    all
}

fn input_purpose(input: InputKind) -> Option<FieldPurpose> {
    match input {
        InputKind::Password => Some(FieldPurpose::Password),
        InputKind::Email => Some(FieldPurpose::Email),
        InputKind::Tel => Some(FieldPurpose::Phone),
        InputKind::Search => Some(FieldPurpose::Search),
        InputKind::Url => Some(FieldPurpose::Url),
        InputKind::Text
        | InputKind::Number
        | InputKind::Date
        | InputKind::Hidden
        | InputKind::Other => None,
    }
}

/// The HTML `autocomplete` tokens Mercury understands, most authoritative first.
fn autocomplete_purpose(autocomplete: Option<&str>) -> Option<FieldPurpose> {
    let autocomplete = autocomplete?.to_ascii_lowercase();
    let mut decided = None;
    for token in autocomplete.split_whitespace() {
        let purpose = match token {
            // Qualifiers, not field names. `webauthn` marks a passkey-capable field; it says
            // nothing about what the field is for, so it must not overwrite a field token.
            "on" | "off" | "shipping" | "billing" | "home" | "work" | "mobile" | "fax"
            | "pager" | "webauthn" => continue,
            _ if token.starts_with("section-") => continue,
            "name" => FieldPurpose::FullName,
            "given-name" => FieldPurpose::GivenName,
            "additional-name" => FieldPurpose::MiddleName,
            "family-name" => FieldPurpose::FamilyName,
            "organization" | "organization-title" => FieldPurpose::Organization,
            "username" => FieldPurpose::Username,
            "new-password" => FieldPurpose::NewPassword,
            "current-password" => FieldPurpose::Password,
            "one-time-code" => FieldPurpose::OneTimeCode,
            "email" => FieldPurpose::Email,
            "tel" | "tel-country-code" | "tel-national" | "tel-area-code" | "tel-local"
            | "tel-extension" => FieldPurpose::Phone,
            "street-address" => FieldPurpose::StreetAddress,
            "address-line1" => FieldPurpose::AddressLine1,
            "address-line2" => FieldPurpose::AddressLine2,
            "address-line3" => FieldPurpose::AddressLine3,
            "address-level1" => FieldPurpose::Region,
            "address-level2" => FieldPurpose::City,
            "country" | "country-name" => FieldPurpose::Country,
            "postal-code" => FieldPurpose::PostalCode,
            "cc-name" | "cc-given-name" | "cc-family-name" => FieldPurpose::CardholderName,
            "cc-number" => FieldPurpose::CardNumber,
            "cc-exp" => FieldPurpose::CardExpiry,
            "cc-exp-month" => FieldPurpose::CardExpiryMonth,
            "cc-exp-year" => FieldPurpose::CardExpiryYear,
            "cc-csc" => FieldPurpose::CardSecurityCode,
            "cc-type" => FieldPurpose::CardType,
            "url" => FieldPurpose::Url,
            _ => continue,
        };
        decided = Some(purpose);
    }
    decided
}

/// Keyword phrases, in priority order: the first family that matches wins. A phrase matches
/// when its words appear as consecutive tokens.
const KEYWORD_PHRASES: &[(FieldPurpose, &[&str])] = &[
    // Credentials, most specific first.
    (
        FieldPurpose::NewPassword,
        &[
            "new password",
            "password new",
            "confirm password",
            "password confirm",
            "repeat password",
            "password repeat",
            "create password",
        ],
    ),
    (
        FieldPurpose::Password,
        &[
            "password",
            "passwd",
            "pass word",
            "current password",
            "old password",
        ],
    ),
    // Payment.
    (
        FieldPurpose::CardNumber,
        &[
            "card number",
            "credit card number",
            "credit card",
            "cc number",
            "ccnumber",
            "cardnum",
            "card no",
        ],
    ),
    (
        FieldPurpose::CardExpiryMonth,
        &[
            "exp month",
            "expiry month",
            "expiration month",
            "cc month",
            "card month",
        ],
    ),
    (
        FieldPurpose::CardExpiryYear,
        &[
            "exp year",
            "expiry year",
            "expiration year",
            "cc year",
            "card year",
        ],
    ),
    (
        FieldPurpose::CardExpiry,
        &["expiry", "expiration", "exp date", "exp", "card date"],
    ),
    (
        FieldPurpose::CardSecurityCode,
        &[
            "cvv",
            "cvc",
            "cvn",
            "csc",
            "security code",
            "card code",
            "card verification",
        ],
    ),
    (
        FieldPurpose::CardholderName,
        &["cardholder", "card holder", "name on card", "card name"],
    ),
    (FieldPurpose::CardType, &["card type", "cc type"]),
    // One-time codes.
    (
        FieldPurpose::OneTimeCode,
        &[
            "otp",
            "one time code",
            "one time password",
            "2fa",
            "two factor",
            "auth code",
            "authentication code",
            "totp",
            "verification code",
        ],
    ),
    // Login identity. Email comes before user name so `user_email` stays an email field.
    (FieldPurpose::Email, &["email", "e mail", "email address"]),
    (
        FieldPurpose::Username,
        &[
            "username",
            "user name",
            "user",
            "login",
            "login id",
            "account name",
            "screen name",
            "handle",
            "nickname",
            "nick",
        ],
    ),
    // Addresses, more specific lines before the generic word.
    (
        FieldPurpose::AddressLine1,
        &[
            "address line 1",
            "address 1",
            "address1",
            "addr1",
            "street address",
            "street",
        ],
    ),
    (
        FieldPurpose::AddressLine2,
        &[
            "address line 2",
            "address 2",
            "address2",
            "addr2",
            "apartment",
            "apt",
            "suite",
            "unit",
        ],
    ),
    (
        FieldPurpose::AddressLine3,
        &["address line 3", "address 3", "address3", "addr3"],
    ),
    (FieldPurpose::StreetAddress, &["address"]),
    (FieldPurpose::City, &["city", "town", "locality"]),
    (
        FieldPurpose::Region,
        &["state", "province", "region", "county"],
    ),
    (
        FieldPurpose::PostalCode,
        &["zip", "zip code", "postal code", "postcode", "post code"],
    ),
    (FieldPurpose::Country, &["country", "nation"]),
    // Identity.
    (
        FieldPurpose::Organization,
        &[
            "organization",
            "organisation",
            "company",
            "employer",
            "business",
            "org",
        ],
    ),
    (
        FieldPurpose::GivenName,
        &["first name", "given name", "forename", "firstname", "fname"],
    ),
    (
        FieldPurpose::MiddleName,
        &["middle name", "middle initial", "middlename", "mname"],
    ),
    (
        FieldPurpose::FamilyName,
        &["last name", "family name", "surname", "lastname", "lname"],
    ),
    (FieldPurpose::FullName, &["full name", "name"]),
    // Contact.
    (
        FieldPurpose::Phone,
        &["phone", "telephone", "tel", "mobile", "cell", "fax"],
    ),
    // Generic.
    (FieldPurpose::Search, &["search", "query", "find"]),
    (
        FieldPurpose::Url,
        &["url", "website", "web site", "homepage", "site"],
    ),
];

fn keyword_purpose(tokens: &[String]) -> Option<FieldPurpose> {
    KEYWORD_PHRASES
        .iter()
        .find(|(_, phrases)| phrases.iter().any(|phrase| has_phrase(tokens, phrase)))
        .map(|(purpose, _)| *purpose)
}

fn has_phrase(tokens: &[String], phrase: &str) -> bool {
    let words: Vec<&str> = phrase.split(' ').collect();
    if words.is_empty() || words.len() > tokens.len() {
        return false;
    }
    tokens
        .windows(words.len())
        .any(|window| window.iter().zip(&words).all(|(token, word)| token == word))
}

/// Words a squashed token may be split into (`firstname` -> `first` + `name`). Only words that
/// appear in the phrase table or that separate them are listed; segmentation must cover the
/// whole token, so `discardnumber` stays one token (no `card number`).
const LEXICON: &[&str] = &[
    "account",
    "addr",
    "address",
    "apt",
    "auth",
    "birth",
    "business",
    "card",
    "cardholder",
    "cc",
    "cell",
    "city",
    "code",
    "company",
    "confirm",
    "country",
    "county",
    "credit",
    "current",
    "cvc",
    "cvn",
    "cvv",
    "date",
    "day",
    "email",
    "employer",
    "exp",
    "expiration",
    "expiry",
    "family",
    "fax",
    "first",
    "forename",
    "full",
    "given",
    "handle",
    "holder",
    "homepage",
    "id",
    "initial",
    "last",
    "line",
    "locality",
    "login",
    "mail",
    "middle",
    "mobile",
    "month",
    "name",
    "nation",
    "new",
    "nick",
    "nickname",
    "number",
    "old",
    "one",
    "org",
    "organization",
    "organisation",
    "otp",
    "pass",
    "password",
    "phone",
    "postal",
    "postcode",
    "province",
    "query",
    "region",
    "repeat",
    "screen",
    "search",
    "security",
    "site",
    "state",
    "street",
    "suite",
    "surname",
    "tel",
    "telephone",
    "time",
    "totp",
    "town",
    "two",
    "unit",
    "url",
    "user",
    "username",
    "verification",
    "website",
    "word",
    "year",
    "zip",
];

/// Longest lexicon word; segmentation never tries a longer prefix.
const MAX_LEXICON_WORD: usize = 13;

/// The longest token that is segmented at all; a longer one is kept whole.
const MAX_SEGMENTED_TOKEN: usize = 64;

/// Lower-case words of a text, with squashed tokens split by [`LEXICON`].
///
/// Lowercasing is Unicode-aware and Latin letters are then folded to ASCII, so `Émail` still
/// reaches the ASCII lexicon as `email`; other scripts pass through whole.
fn tokens(text: &str) -> Vec<String> {
    let mut all = Vec::new();
    for raw in split_raw_words(text) {
        let lower: String = raw
            .chars()
            .flat_map(char::to_lowercase)
            .map(fold_latin)
            .collect();
        if lower.is_empty() {
            continue;
        }
        let parts = segment(&lower);
        all.extend(parts);
    }
    all
}

/// Folds a lower-case Latin letter carrying a diacritic to its ASCII base (`é` -> `e`), so a
/// non-ASCII spelling of an ordinary word still matches the ASCII [`LEXICON`]. Characters
/// outside the Latin ranges are returned unchanged.
fn fold_latin(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'ď' | 'đ' => 'd',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
        'ĥ' | 'ħ' => 'h',
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => 'i',
        'ĵ' => 'j',
        'ķ' => 'k',
        'ĺ' | 'ļ' | 'ľ' | 'ł' => 'l',
        'ñ' | 'ń' | 'ņ' | 'ň' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => 'o',
        'ŕ' | 'ŗ' | 'ř' => 'r',
        'ś' | 'ŝ' | 'ş' | 'š' => 's',
        'ţ' | 'ť' | 'ŧ' => 't',
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => 'u',
        'ŵ' => 'w',
        'ý' | 'ÿ' | 'ŷ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        other => other,
    }
}

/// Splits on non-alphanumerics, camel-case boundaries and letter/digit boundaries.
fn split_raw_words(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut words = Vec::new();
    let mut current = String::new();
    let mut previous: Option<char> = None;
    for (index, &ch) in chars.iter().enumerate() {
        if !ch.is_alphanumeric() {
            if !current.is_empty() {
                words.push(std::mem::take(&mut current));
            }
            previous = None;
            continue;
        }
        if let Some(last) = previous {
            let next = chars.get(index + 1).copied();
            let boundary = (last.is_lowercase() && ch.is_uppercase())
                || (last.is_uppercase()
                    && ch.is_uppercase()
                    && next.is_some_and(char::is_lowercase))
                || (last.is_ascii_digit() != ch.is_ascii_digit());
            if boundary && !current.is_empty() {
                words.push(std::mem::take(&mut current));
            }
        }
        current.push(ch);
        previous = Some(ch);
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
}

/// Splits a word into lexicon words, longest first, or keeps it whole.
fn segment(word: &str) -> Vec<String> {
    if word.len() > MAX_SEGMENTED_TOKEN || !word.is_ascii() {
        return vec![word.to_owned()];
    }
    let mut parts = Vec::new();
    if cover(word, &mut parts) {
        parts
    } else {
        vec![word.to_owned()]
    }
}

fn cover(rest: &str, parts: &mut Vec<String>) -> bool {
    if rest.is_empty() {
        return true;
    }
    let longest = rest.len().min(MAX_LEXICON_WORD);
    for length in (2..=longest).rev() {
        if !rest.is_char_boundary(length) {
            continue;
        }
        let prefix = &rest[..length];
        if LEXICON.contains(&prefix) {
            parts.push(prefix.to_owned());
            if cover(&rest[length..], parts) {
                return true;
            }
            parts.pop();
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn purpose(field: FieldDescriptor) -> FieldPurpose {
        classify(&field).purpose
    }

    #[test]
    fn autocomplete_wins_over_everything() {
        let field = FieldDescriptor::new(InputKind::Password)
            .named("new_password")
            .autocomplete("current-password");

        let classification = classify(&field);

        assert_eq!(classification.purpose, FieldPurpose::Password);
        assert_eq!(classification.signal, ClassificationSignal::Autocomplete);
    }

    #[test]
    fn section_and_shipping_prefixes_are_ignored() {
        let field = FieldDescriptor::new(InputKind::Text)
            .autocomplete("section-red shipping address-line1");

        assert_eq!(purpose(field), FieldPurpose::AddressLine1);
    }

    #[test]
    fn webauthn_is_a_qualifier_not_a_field_name() {
        // The standard passkey-capable login shape. `webauthn` must not turn the user-name field
        // into `Unknown` (which would only get form-history candidates, never saved logins).
        let field = FieldDescriptor::new(InputKind::Text).autocomplete("username webauthn");

        let classification = classify(&field);

        assert_eq!(classification.purpose, FieldPurpose::Username);
        assert_eq!(classification.signal, ClassificationSignal::Autocomplete);
    }

    #[test]
    fn new_password_tokens() {
        assert_eq!(
            purpose(FieldDescriptor::new(InputKind::Password).autocomplete("new-password")),
            FieldPurpose::NewPassword
        );
        assert_eq!(
            purpose(FieldDescriptor::new(InputKind::Password).named("confirm_password")),
            FieldPurpose::NewPassword
        );
        assert_eq!(
            purpose(FieldDescriptor::new(InputKind::Password).named("new_password")),
            FieldPurpose::NewPassword
        );
    }

    #[test]
    fn input_type_signals() {
        assert_eq!(
            purpose(FieldDescriptor::new(InputKind::Password).in_password_form(1)),
            FieldPurpose::Password
        );
        assert_eq!(
            purpose(FieldDescriptor::new(InputKind::Email)),
            FieldPurpose::Email
        );
        assert_eq!(
            purpose(FieldDescriptor::new(InputKind::Tel)),
            FieldPurpose::Phone
        );
        assert_eq!(
            purpose(FieldDescriptor::new(InputKind::Search)),
            FieldPurpose::Search
        );
        assert_eq!(
            purpose(FieldDescriptor::new(InputKind::Hidden).named("password")),
            FieldPurpose::Unknown
        );
    }

    #[test]
    fn a_password_control_named_login_is_classified_by_keyword() {
        // Pins the precedence keyword over input type: the purpose says `Username`, but the
        // engine's input type still says password. T10 must gate form history on the input
        // type, never on this purpose (review F5).
        let field = FieldDescriptor::new(InputKind::Password).named("login");

        let classification = classify(&field);

        assert_eq!(classification.purpose, FieldPurpose::Username);
        assert_eq!(classification.signal, ClassificationSignal::Keyword);
    }

    #[test]
    fn username_is_not_a_full_name() {
        assert_eq!(
            purpose(FieldDescriptor::new(InputKind::Text).named("username")),
            FieldPurpose::Username
        );
        assert_eq!(
            purpose(FieldDescriptor::new(InputKind::Text).named("user_email")),
            FieldPurpose::Email
        );
    }

    #[test]
    fn first_and_last_names() {
        assert_eq!(
            purpose(FieldDescriptor::new(InputKind::Text).named("firstname")),
            FieldPurpose::GivenName
        );
        assert_eq!(
            purpose(FieldDescriptor::new(InputKind::Text).named("last_name")),
            FieldPurpose::FamilyName
        );
        assert_eq!(
            purpose(FieldDescriptor::new(InputKind::Text).named("fullname")),
            FieldPurpose::FullName
        );
    }

    #[test]
    fn card_fields() {
        assert_eq!(
            purpose(FieldDescriptor::new(InputKind::Text).named("cardnumber")),
            FieldPurpose::CardNumber
        );
        assert_eq!(
            purpose(FieldDescriptor::new(InputKind::Text).named("cc-exp-month")),
            FieldPurpose::CardExpiryMonth
        );
        assert_eq!(
            purpose(FieldDescriptor::new(InputKind::Text).named("cvv")),
            FieldPurpose::CardSecurityCode
        );
    }

    #[test]
    fn address_fields() {
        assert_eq!(
            purpose(FieldDescriptor::new(InputKind::Text).named("address1")),
            FieldPurpose::AddressLine1
        );
        assert_eq!(
            purpose(FieldDescriptor::new(InputKind::Text).named("zip")),
            FieldPurpose::PostalCode
        );
        assert_eq!(
            purpose(FieldDescriptor::new(InputKind::Text).named("state")),
            FieldPurpose::Region
        );
        assert_eq!(
            purpose(FieldDescriptor::new(InputKind::Text).named("city")),
            FieldPurpose::City
        );
    }

    #[test]
    fn discard_number_is_not_a_card_number() {
        assert_ne!(
            purpose(FieldDescriptor::new(InputKind::Text).named("discard_number")),
            FieldPurpose::CardNumber
        );
    }

    #[test]
    fn form_fix_up_finds_the_username_before_a_password() {
        let fields = [
            FieldDescriptor::new(InputKind::Email).named("who"),
            FieldDescriptor::new(InputKind::Password).in_password_form(1),
        ];
        let classified = classify_form(&fields);
        assert_eq!(classified[0].purpose, FieldPurpose::Username);
        assert_eq!(classified[0].signal, ClassificationSignal::FormContext);
        assert_eq!(classified[1].purpose, FieldPurpose::Password);
    }

    #[test]
    fn a_second_password_field_is_a_new_password() {
        let fields = [
            FieldDescriptor::new(InputKind::Password)
                .named("password")
                .in_password_form(2),
            FieldDescriptor::new(InputKind::Password)
                .named("verify")
                .in_password_form(2),
        ];
        let classified = classify_form(&fields);
        assert_eq!(classified[0].purpose, FieldPurpose::Password);
        assert_eq!(classified[1].purpose, FieldPurpose::NewPassword);
    }

    #[test]
    fn a_second_password_named_old_is_never_relabelled() {
        // The current/old guard: a change-password form's second control is the new one, but a
        // control whose own words say "old" is not. Removing the guard (mutation M3) turns this
        // into `NewPassword`.
        let fields = [
            FieldDescriptor::new(InputKind::Password).named("password"),
            FieldDescriptor::new(InputKind::Password).named("old_password"),
        ];

        let classified = classify_form(&fields);

        assert_eq!(classified[0].purpose, FieldPurpose::Password);
        assert_eq!(classified[1].purpose, FieldPurpose::Password);
    }

    #[test]
    fn an_explicit_current_password_is_never_relabelled() {
        let fields = [
            FieldDescriptor::new(InputKind::Password)
                .autocomplete("current-password")
                .in_password_form(2),
            FieldDescriptor::new(InputKind::Password).in_password_form(2),
        ];
        let classified = classify_form(&fields);
        assert_eq!(classified[0].purpose, FieldPurpose::Password);
        assert_eq!(classified[1].purpose, FieldPurpose::NewPassword);
    }

    #[test]
    fn unknown_for_a_checkbox() {
        assert_eq!(
            purpose(FieldDescriptor::new(InputKind::Other).named("remember_password")),
            FieldPurpose::Unknown
        );
    }

    #[test]
    fn non_ascii_capitals_are_lowercased_and_folded() {
        assert_eq!(tokens("Émail"), vec!["email"]);
        assert_eq!(
            purpose(FieldDescriptor::new(InputKind::Text).named("Émail")),
            FieldPurpose::Email
        );
        // Folding must not break an accented word outside the lexicon.
        assert_eq!(
            purpose(FieldDescriptor::new(InputKind::Password).named("naïve_password")),
            FieldPurpose::Password
        );
    }

    #[test]
    fn squashed_words_are_split_by_the_lexicon() {
        assert_eq!(tokens("firstName"), vec!["first", "name"]);
        assert_eq!(tokens("ccnumber"), vec!["cc", "number"]);
        assert_eq!(tokens("discardnumber"), vec!["discardnumber"]);
    }
}
