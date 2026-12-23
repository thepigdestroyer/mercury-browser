// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! The private window's fixed palette (O-08): the same in both schemes, unreadable by no rule,
//! never selectable, and far enough from every palette a user can pick to be unmistakable.

use mercury_appearance::palette::{Role, Scheme};
use mercury_appearance::{check, oklab, palettes};

fn private() -> &'static mercury_appearance::Palette {
    palettes::find("private").expect("the private palette is in the code")
}

#[test]
fn the_private_palette_is_complete_not_selectable_and_never_stored() {
    let palette = private();
    assert_eq!(palette.id, "private");
    assert!(!palette.selectable, "a user can never choose it");
    assert!(palettes::selectable().all(|selectable| selectable.id != "private"));
    for scheme in Scheme::ALL {
        assert_eq!(palette.colours(scheme).count(), Role::COUNT);
        for (role, colour) in palette.colours(scheme) {
            let veil = matches!(role, Role::Scrim | Role::Shadow);
            assert_eq!(colour.a != 255, veil, "{}", role.slint_name());
        }
    }
}

#[test]
fn the_private_palette_is_the_same_in_both_schemes() {
    let palette = private();
    for role in Role::ALL {
        assert_eq!(
            palette.colour(Scheme::Light, role),
            palette.colour(Scheme::Dark, role),
            "{} follows the scheme",
            role.slint_name()
        );
    }
}

#[test]
fn the_private_palette_passes_every_contrast_rule_in_both_schemes() {
    let palette = private();
    let mut failures = Vec::new();
    for scheme in Scheme::ALL {
        for violation in check(palette, scheme) {
            failures.push(format!("{}: {violation}", scheme.name()));
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

#[test]
fn the_private_palette_is_far_from_every_palette_a_user_can_pick() {
    let palette = private();
    for scheme in Scheme::ALL {
        for selectable in palettes::selectable() {
            for role in [Role::WindowBackground, Role::PrimaryButtonBackground] {
                let distance = oklab::delta_e(
                    palette.colour(scheme, role),
                    selectable.colour(scheme, role),
                );
                assert!(
                    distance >= 0.10,
                    "private {} is close to {} in {}: {distance:.3}",
                    role.slint_name(),
                    selectable.id,
                    scheme.name()
                );
            }
        }
    }
}
