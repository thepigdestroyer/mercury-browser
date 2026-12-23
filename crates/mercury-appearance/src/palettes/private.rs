// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! `private`: the fixed look of a private window. Deep violet chrome, a bright magenta-violet
//! accent, and the same colours in the light and the dark scheme: a private window does not follow
//! the user's theme or the system's colour scheme (O-08: fixed, unmistakable).
//!
//! It cannot be chosen: `selectable` is false, so no stored id ever resolves to it and no picker
//! lists it. The desktop pushes it directly while private mode is on.

use crate::colour::Colour;
use crate::palette::{Palette, Role};

/// The palette's id.
pub const ID: &str = "private";

/// Private.
pub const PALETTE: Palette = Palette {
    id: ID,
    name: "Private",
    selectable: false,
    light,
    dark,
};

/// Both schemes: a private window looks the same whatever the system's scheme is.
const fn light(role: Role) -> Colour {
    dark(role)
}

/// The dark scheme, which is also the light one.
const fn dark(role: Role) -> Colour {
    match role {
        Role::WindowBackground => Colour::hex(0x331350),
        Role::ToolbarBackground => Colour::hex(0x3f1a63),
        Role::ToolbarDivider => Colour::hex(0x623d8a),
        Role::ContentBackground => Colour::hex(0x371657),
        Role::FieldBackground => Colour::hex(0x4d2a75),
        Role::FieldBorder => Colour::hex(0x77569e),
        Role::SearchFieldBackground => Colour::hex(0x4d2a75),
        Role::SearchFieldBorder => Colour::hex(0x623d8a),
        Role::Text => Colour::hex(0xf5edff),
        Role::TextSecondary => Colour::hex(0xcbb5e2),
        Role::TextMuted => Colour::hex(0xbfa9d6),
        Role::Placeholder => Colour::hex(0xbda7d4),
        Role::Accent => Colour::hex(0xe39bff),
        Role::ButtonLabel => Colour::hex(0xd6c2e8),
        Role::ButtonLabelHover => Colour::hex(0xedbcff),
        Role::ButtonHover => Colour::hex(0x4d2a75),
        Role::ButtonPressed => Colour::hex(0x4c2b70),
        Role::TabActive => Colour::hex(0x4d2b6e),
        Role::TabHover => Colour::hex(0x3f1f5a),
        Role::TabTitleInactive => Colour::hex(0xcbb5e2),
        Role::TabCloseHover => Colour::hex(0x46355a),
        Role::TabClosePressed => Colour::hex(0x5c4a6e),
        Role::TabCloseLabel => Colour::hex(0xaf9ac3),
        Role::StatusBackground => Colour::hex(0x442668),
        Role::StatusBorder => Colour::hex(0x77569e),
        Role::StatusText => Colour::hex(0xecdcfa),
        // The warning and information bars keep their meanings: amber for a warning, violet for
        // information, never blue.
        Role::NoticeBackground => Colour::hex(0x3a2a10),
        Role::NoticeBorder => Colour::hex(0x7a5c20),
        Role::InfoBackground => Colour::hex(0x4a3180),
        Role::InfoBorder => Colour::hex(0x6d54a4),
        Role::InfoText => Colour::hex(0xf5edff),
        Role::PopupBackground => Colour::hex(0x442668),
        Role::PopupBorder => Colour::hex(0x77569e),
        Role::ItemHover => Colour::hex(0x4d2f68),
        Role::ItemSelected => Colour::hex(0xe39bff),
        Role::ItemSelectedText => Colour::hex(0x23102f),
        Role::Separator => Colour::hex(0x623d8a),
        Role::ShortcutText => Colour::hex(0xb39fc6),
        Role::DisabledText => Colour::hex(0x86709a),
        Role::Scrim => Colour::hex_alpha(0x00000099),
        Role::SheetBackground => Colour::hex(0x442668),
        Role::Shadow => Colour::hex_alpha(0x00000080),
        Role::PrimaryButtonBackground => Colour::hex(0xe39bff),
        Role::PrimaryButtonHover => Colour::hex(0xeaaaff),
        Role::PrimaryButtonPressed => Colour::hex(0xd486f0),
        Role::PrimaryButtonText => Colour::hex(0x23102f),
        Role::Danger => Colour::hex(0xff8a8a),
        Role::FocusRing => Colour::hex(0xe39bff),
        Role::MatchHighlight => Colour::hex(0xe39bff),
        Role::PagePopupBackground => Colour::hex(0x2b2b2e),
        Role::PagePopupBorder => Colour::hex(0x4b4b50),
        Role::PagePopupCaption => Colour::hex(0xa2a2a8),
        Role::CaptureIndicator => Colour::hex(0xf2544c),
        Role::CaptureIndicatorGlyph => Colour::hex(0xffffff),
        Role::PinnedBeadLetter => Colour::hex(0xffffff),
    }
}
