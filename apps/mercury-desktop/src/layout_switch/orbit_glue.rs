// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! Orbit's desktop glue for the layout switch (slice B, plan B3): the [`OrbitWindow`] over the
//! window's `OrbitBridge`, the `OrbitHost` and `CardHost` seams of input-hooks, and the
//! [`RowStyle`] that gives Orbit and the hub ring one colour source.
//!
//! Registration is the switch: input-hooks does nothing while no host is registered (its D5), so
//! the seams are registered only when the stored settings turn the group interface on, and each
//! seam reports what the current settings offer (`Offered`).
//!
//! The models: the controller in `orbit.rs` owns its `OrbitModels` and hands them to the window
//! once (`OrbitWindow::set_models`); here they are set on `OrbitBridge`, whose `VecModel`s keep
//! their identity for every later frame. `WindowFeed`'s Orbit models are the headless harness's.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::SystemTime;

use mercury_option_keys::{CardChange, CardView};
use mercury_settings::{AppearanceSettings, KeyCapture};
use mercury_ui::hub_ring::HubRing;
use mercury_ui::key_switcher::{CardInput, HintMode, build_card};
use mercury_ui::orbit_view::data::{Frame, OrbitModels};
use mercury_ui::orbit_view::{Key, KeyContext, Mods, Stage};
use mercury_ui::ring_bands::RingColours;
use mercury_ui::settings_sections::TAB_GROUP_INTERFACE_LIVE;
use mercury_ui::window_layout::Layout;
use mercury_ui::{ChromePalette, HubRingBridge, MainWindow, OrbitBridge, SwitcherBridge};
use slint::{ComponentHandle, ModelRc, VecModel};
use talaria_core::{BrowserController, GroupColour, TabId};

use crate::hub_ring::{self, RowStyle as HubRowStyle};
use crate::input_hooks::{
    self, CardHost, OrbitHost as OrbitHostSeam, register_focus_host, register_ring_host,
};
use crate::layout_switch::{
    focus_host::FocusSeam, menu_state, ring_host::RingSeam, set_menu_state,
};
use crate::orbit::{
    DesktopHost, Environment, GroupSwatch, OrbitController, OrbitEvents, OrbitHost, OrbitWindow,
    RowStyle,
};
use crate::settings::SettingsHandle;
use crate::ui_sync::sync_ui;

// ---------------------------------------------------------------------------------------------
// One colour source: Orbit's trait over the hub ring's style
// ---------------------------------------------------------------------------------------------

impl RowStyle for HubRowStyle {
    fn dark(&self) -> bool {
        self.dark
    }

    fn swatch(&self, colour: GroupColour) -> GroupSwatch {
        let swatch = hub_ring::swatch_for(hub_ring::palette_colour(colour), self);
        GroupSwatch {
            colour: hub_ring::slint_colour(swatch.colour),
            tint: hub_ring::slint_colour(swatch.tint),
            deep: hub_ring::slint_colour(swatch.deep),
        }
    }

    fn shade(&self, colour: GroupColour, index: usize) -> slint::Color {
        hub_ring::slint_colour(mercury_appearance::group_colour::tab_shade(
            hub_ring::palette_colour(colour).base(),
            index,
        ))
    }
}

// ---------------------------------------------------------------------------------------------
// The window: OrbitWindow over MainWindow and its OrbitBridge
// ---------------------------------------------------------------------------------------------

impl OrbitWindow for MainWindow {
    fn stage(&self) -> Stage {
        let size = self.window().size();
        let scale = self.window().scale_factor();
        let (width, height) = (size.width as f32 / scale, size.height as f32 / scale);
        if width <= 0.0 || height <= 0.0 {
            return Stage::MOCKUP;
        }
        Stage::new(width, height)
    }

    fn ring_colours(&self) -> RingColours {
        RingColours::from_palette(&self.global::<ChromePalette>())
    }

    fn set_models(&self, models: &OrbitModels) {
        let bridge = self.global::<OrbitBridge>();
        bridge.set_planets(models.planets());
        bridge.set_previews(models.previews());
        bridge.set_chips(models.chips());
        bridge.set_neighbours(models.neighbours());
        bridge.set_crumbs(models.crumbs());
    }

    fn set_frame(&self, frame: &Frame) {
        let bridge = self.global::<OrbitBridge>();
        bridge.set_level(frame.level);
        bridge.set_centre(frame.centre.clone());
        bridge.set_has_centre(frame.has_centre);
        bridge.set_more_previews(frame.more_previews);
        bridge.set_card(frame.card.clone());
        bridge.set_sun(frame.sun.clone());
        bridge.set_new_group(frame.new_group.clone());
        bridge.set_drag(frame.drag.clone());
        bridge.set_popover(frame.popover.clone());
        bridge.set_query_active(frame.query_active);
        bridge.set_focus_tab(frame.focus_tab);
        bridge.set_container_label(frame.container_label.clone());
        bridge.set_notice(frame.notice.clone());
        bridge.set_reduce_motion(frame.reduce_motion);
        bridge.set_animate_spinners(frame.animate_spinners);
        bridge.set_search_placeholder(frame.search_placeholder.clone());
    }

    fn set_search_text(&self, text: &str) {
        self.invoke_orbit_set_search_text(text.into());
    }

    fn set_pinch_progress(&self, progress: f32) {
        self.invoke_orbit_set_pinch_progress(progress);
    }

    fn focus_search(&self) {
        self.invoke_orbit_focus_search();
    }

    fn focus_view(&self) {
        self.invoke_orbit_focus_view();
    }

    fn text_field_focused(&self) -> bool {
        self.get_orbit_text_field_focused()
    }

    fn play_open(&self) {
        self.invoke_orbit_play_open();
    }

    fn cancel_ring_drag(&self) {
        self.invoke_orbit_cancel_ring_drag();
    }

    fn connect(&self, events: OrbitEvents) {
        /// `$bridge.$register(move |args| { <guard>; $call })` with the events cloned in.
        macro_rules! wire {
            ($bridge:expr, $events:ident, $register:ident, || $call:expr) => {{
                let $events = $events.clone();
                $bridge.$register(move || {
                    let _slint = crate::callback_scope::InSlintCallback::enter();
                    $call
                });
            }};
            ($bridge:expr, $events:ident, $register:ident, |$($arg:ident),+| $call:expr) => {{
                let $events = $events.clone();
                $bridge.$register(move |$($arg),+| {
                    let _slint = crate::callback_scope::InSlintCallback::enter();
                    $call
                });
            }};
        }
        let bridge = self.global::<OrbitBridge>();
        wire!(bridge, events, on_planet_hovered, |group| events
            .planet_hovered(group));
        wire!(bridge, events, on_planet_clicked, |group| events
            .planet_clicked(group));
        wire!(bridge, events, on_preview_hovered, |tab| events
            .preview_hovered(tab));
        wire!(bridge, events, on_preview_clicked, |tab| events
            .preview_clicked(tab));
        wire!(bridge, events, on_chip_clicked, |group| events
            .chip_clicked(group));
        wire!(bridge, events, on_card_clicked, || events.card_clicked());
        wire!(bridge, events, on_neighbour_clicked, |tab| events
            .neighbour_clicked(tab));
        wire!(bridge, events, on_backdrop_clicked, || events
            .backdrop_clicked());
        wire!(bridge, events, on_new_group_clicked, || events
            .new_group_clicked());
        wire!(bridge, events, on_back_clicked, || events.back_clicked());
        wire!(bridge, events, on_search_edited, |text| events
            .search_edited(&text));
        wire!(
            bridge,
            events,
            on_key_pressed,
            |text, command, shift, alt, control| {
                events.key_pressed(&text, command, shift, alt, control)
            }
        );
        wire!(bridge, events, on_pinch_started, |x, y| events
            .pinch_started(x, y));
        wire!(bridge, events, on_pinch_updated, |scale| events
            .pinch_updated(scale));
        wire!(bridge, events, on_pinch_ended, || events.pinch_ended());
        wire!(bridge, events, on_pinch_cancelled, || events
            .pinch_cancelled());
        wire!(bridge, events, on_ring_drag_started, |group, tab| {
            events.ring_drag_started(group, tab)
        });
        wire!(bridge, events, on_ring_drag_moved, |x, y| events
            .ring_drag_moved(x, y));
        wire!(bridge, events, on_ring_dropped, |group, slot| events
            .ring_dropped(group, slot));
        wire!(bridge, events, on_ring_drag_cancelled, || events
            .ring_drag_cancelled());
        wire!(bridge, events, on_popover_name_edited, |name| events
            .popover_name_edited(&name));
        wire!(bridge, events, on_popover_colour_chosen, |index| {
            events.popover_colour_chosen(index)
        });
        wire!(bridge, events, on_popover_confirmed, || events
            .popover_confirmed());
        wire!(bridge, events, on_popover_cancelled, || events
            .popover_cancelled());
        wire!(bridge, events, on_ring_hit_test, |group, x, y, hovered| {
            events.ring_hit_test(group, x, y, hovered)
        });
        wire!(
            bridge,
            events,
            on_ring_drop_target,
            |group, x, y, dragging| events.ring_drop_target(group, x, y, dragging)
        );
        wire!(bridge, events, on_payload_for, |kind, id| events
            .payload_for(&kind, id));
        wire!(
            bridge,
            events,
            on_payload_accepts,
            |data, kind, id, slot| events.payload_accepts(&data, &kind, id, slot)
        );
        wire!(
            bridge,
            events,
            on_payload_dropped,
            |data, kind, id, slot| events.payload_dropped(&data, &kind, id, slot)
        );
        wire!(bridge, events, on_drag_over, |kind, id, x, y| events
            .drag_over(&kind, id, x, y));
        wire!(bridge, events, on_drag_source_started, |kind, id| {
            events.drag_source_started(&kind, id)
        });
        wire!(bridge, events, on_drag_source_finished, |accepted| {
            events.drag_source_finished(accepted)
        });
    }
}

// The controller keeps its window as `Rc<dyn OrbitWindow>` and `MainWindow` is not `Clone`
// (Slint components are not): a weak handle implements the trait by forwarding to the window's
// own implementation, which `orbit.rs`'s preview tests use the same way.
impl OrbitWindow for slint::Weak<MainWindow> {
    fn stage(&self) -> Stage {
        self.upgrade()
            .map_or(Stage::MOCKUP, |window| window.stage())
    }

    fn ring_colours(&self) -> RingColours {
        self.upgrade()
            .map_or_else(RingColours::default, |window| window.ring_colours())
    }

    fn set_models(&self, models: &OrbitModels) {
        if let Some(window) = self.upgrade() {
            window.set_models(models);
        }
    }

    fn set_frame(&self, frame: &Frame) {
        if let Some(window) = self.upgrade() {
            window.set_frame(frame);
        }
    }

    fn set_search_text(&self, text: &str) {
        if let Some(window) = self.upgrade() {
            window.set_search_text(text);
        }
    }

    fn set_pinch_progress(&self, progress: f32) {
        if let Some(window) = self.upgrade() {
            window.set_pinch_progress(progress);
        }
    }

    fn focus_search(&self) {
        if let Some(window) = self.upgrade() {
            window.focus_search();
        }
    }

    fn focus_view(&self) {
        if let Some(window) = self.upgrade() {
            window.focus_view();
        }
    }

    fn text_field_focused(&self) -> bool {
        self.upgrade()
            .is_some_and(|window| window.text_field_focused())
    }

    fn play_open(&self) {
        if let Some(window) = self.upgrade() {
            window.play_open();
        }
    }

    fn cancel_ring_drag(&self) {
        if let Some(window) = self.upgrade() {
            window.cancel_ring_drag();
        }
    }

    fn connect(&self, events: OrbitEvents) {
        if let Some(window) = self.upgrade() {
            window.connect(events);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// What the settings offer the hooks right now
// ---------------------------------------------------------------------------------------------

/// The plan's flags as the seams need them, refreshed on every settings change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Offered {
    /// The group interface is live (`TAB_GROUP_INTERFACE_LIVE`).
    pub(crate) live: bool,
    pub(crate) orbit: bool,
    pub(crate) orbit_pinch: bool,
    pub(crate) ring: bool,
    pub(crate) dock: bool,
    /// The tab row is shown (Classic, or Mercury with neither dock nor hub).
    pub(crate) tabs: bool,
}

impl Offered {
    pub(crate) fn of(appearance: &AppearanceSettings) -> Self {
        let groups = &appearance.tab_groups;
        let layout = Layout::from_id(&appearance.layout);
        let dock = match layout {
            Layout::Mercury => groups.dock,
            Layout::Classic => groups.dock_in_classic,
        };
        let ring = groups.ring;
        Offered {
            live: TAB_GROUP_INTERFACE_LIVE,
            orbit: groups.orbit,
            orbit_pinch: groups.orbit_pinch && groups.orbit,
            ring,
            dock,
            tabs: layout == Layout::Classic || (!dock && !ring),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The seams
// ---------------------------------------------------------------------------------------------

/// input-hooks' `OrbitHost` over the Orbit controller.
struct OrbitSeam {
    window: slint::Weak<MainWindow>,
    orbit: Rc<OrbitController>,
    offered: Rc<Cell<Offered>>,
}

/// Whether the Orbit seam is available for these flags: the interface is live and Orbit is on.
fn orbit_available(offered: Offered) -> bool {
    offered.live && offered.orbit
}

impl OrbitHostSeam for OrbitSeam {
    fn available(&self) -> bool {
        orbit_available(self.offered.get())
    }

    fn is_open(&self) -> bool {
        self.orbit.is_open()
    }

    fn handle_key(&self, key: Key, mods: Mods, _context: KeyContext) -> bool {
        self.orbit.handle_key(key, mods)
    }

    fn pinch_open_progress(&self, progress: f32) {
        if !self.offered.get().orbit_pinch {
            return;
        }
        if let Some(window) = self.window.upgrade() {
            window.invoke_orbit_set_pinch_progress(progress);
        }
    }

    fn pinch_open_end(&self, commit: bool) {
        if !self.offered.get().orbit_pinch {
            return;
        }
        let Some(window) = self.window.upgrade() else {
            return;
        };
        if commit {
            window.set_orbit_open(true);
            self.orbit.open();
        } else {
            window.invoke_orbit_set_pinch_progress(0.0);
        }
    }
}

/// The card's settings, read once and followed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CardSettings {
    hold_ms: u16,
    mode: HintMode,
}

impl CardSettings {
    fn of(appearance: &AppearanceSettings) -> Self {
        let keys = &appearance.tab_groups.keys;
        let mode = match keys.capture {
            KeyCapture::OutsideTextOrHold => HintMode::OutsideTextOrHold,
            KeyCapture::OutsideText => HintMode::OutsideText,
            KeyCapture::Always => HintMode::Always,
        };
        CardSettings {
            hold_ms: keys.hold_ms,
            mode,
        }
    }
}

/// input-hooks' `CardHost`: the ⌥ machine's view, drawn by `KeySwitcher`.
struct CardSeam {
    window: slint::Weak<MainWindow>,
    controller: Rc<std::cell::RefCell<BrowserController>>,
    card: Rc<Cell<CardSettings>>,
}

impl CardHost for CardSeam {
    fn card_changed(&self, _change: CardChange, view: CardView) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let settings = self.card.get();
        let style = HubRowStyle::from_window(&window);
        let input = hub_ring::rows(&self.controller.borrow(), SystemTime::now(), &style);
        let card = build_card(&CardInput {
            groups: &input.groups,
            tabs: &input.tabs,
            hold_ms: settings.hold_ms,
            mode: settings.mode,
            selected_group: view
                .selected_group
                .and_then(|group| i32::try_from(group).ok()),
            selected_tab: view.selected_tab,
        });
        let bridge = window.global::<SwitcherBridge>();
        bridge.set_shown(view.visible);
        bridge.set_reduce_motion(false);
        bridge.set_tiles(ModelRc::new(VecModel::from(card.tiles)));
        bridge.set_chips(ModelRc::new(VecModel::from(card.chips)));
        bridge.set_metrics(card.metrics);
        bridge.set_selected_group(card.selected_group);
        bridge.set_selected_tab(card.selected_tab);
        bridge.set_chosen_name(card.chosen_name.into());
        bridge.set_hint_primary(card.hint_primary.into());
        bridge.set_hint_secondary(card.hint_secondary.into());
        bridge.set_empty_text(card.empty_text.into());
        bridge.set_card_width(card.layout.card_width);
        bridge.set_card_height(card.layout.card_height);
        bridge.set_tiles_left(card.layout.tiles_left);
        bridge.set_tiles_top(card.layout.tiles_top);
    }
}

thread_local! {
    /// The window's Orbit and hub controllers (kept alive for the run).
    static GLUE: RefCell<Option<Glue>> = const { RefCell::new(None) };
}

struct Glue {
    orbit: Rc<OrbitController>,
    hub: Rc<HubRing>,
}

/// The Orbit controller, once [`connect`] has run.
pub(crate) fn orbit() -> Option<Rc<OrbitController>> {
    GLUE.with(|slot| slot.borrow().as_ref().map(|glue| Rc::clone(&glue.orbit)))
}

/// The hub ring controller, once [`connect`] has run.
pub(crate) fn hub() -> Option<Rc<HubRing>> {
    GLUE.with(|slot| slot.borrow().as_ref().map(|glue| Rc::clone(&glue.hub)))
}

/// Feeds the hub's rows from the controller (the ring is either open or about to be).
fn refresh_hub(window: &MainWindow, controller: &BrowserController) {
    let Some(hub) = hub() else {
        return;
    };
    let style = HubRowStyle::from_window(window);
    let settings = hub_ring::RowSettings {
        orbit_available: offers_orbit(),
        ..hub_ring::RowSettings::default()
    };
    hub.set_input(hub_ring::rows_with(
        controller,
        SystemTime::now(),
        &style,
        &settings,
    ));
}

/// Whether the settings offer Orbit (the hub's "See everything").
fn offers_orbit() -> bool {
    OFFERED.with(|slot| {
        slot.borrow()
            .as_ref()
            .is_some_and(|offered| orbit_available(offered.get()))
    })
}

thread_local! {
    /// What the settings offer, shared with the seams.
    static OFFERED: RefCell<Option<Rc<Cell<Offered>>>> = const { RefCell::new(None) };
}

/// Opens Orbit at level 1, or leaves it. View ▸ Orbit (⌘E).
pub(crate) fn toggle(window: &MainWindow) {
    let Some(orbit) = orbit() else {
        return;
    };
    if orbit.is_open() {
        orbit.close();
    } else {
        // The ring's popover sits above every window element: close it before Orbit covers the
        // window (only while it is really open, or the controller would think it is closing).
        if window.global::<HubRingBridge>().get_hub_open()
            && let Some(hub) = hub()
        {
            hub.close();
        }
        window.set_orbit_open(true);
        orbit.open();
    }
}

/// The sync tick: the tabs or groups changed, and Orbit is open on them.
pub(crate) fn sync() {
    if let Some(orbit) = orbit()
        && orbit.is_open()
    {
        orbit.rows_changed();
    }
}

/// Installs Orbit's glue on the window and registers its seams with input-hooks. Called once,
/// after the settings and the controller exist.
pub(crate) fn connect(
    window: &MainWindow,
    controller: Rc<RefCell<BrowserController>>,
    web_view_focused: Rc<Cell<bool>>,
    settings: &Rc<SettingsHandle>,
) {
    let offered = Rc::new(Cell::new(Offered::of(&settings.settings().appearance)));
    let card = Rc::new(Cell::new(CardSettings::of(&settings.settings().appearance)));
    // What the View menu offers: Orbit's item follows the plan (the dock's and the dial's are
    // set by their drivers).
    let publish_menu = |offered: &Offered| {
        let mut state = menu_state();
        state.orbit_enabled = offered.live && offered.orbit;
        set_menu_state(state);
    };
    publish_menu(&offered.get());
    {
        let offered = Rc::clone(&offered);
        let card = Rc::clone(&card);
        let handle = Rc::downgrade(settings);
        let hub_window = window.as_weak();
        let hub_controller = Rc::clone(&controller);
        settings.subscribe(move || {
            let Some(settings) = handle.upgrade() else {
                return;
            };
            let appearance = settings.settings().appearance;
            offered.set(Offered::of(&appearance));
            card.set(CardSettings::of(&appearance));
            let mut state = menu_state();
            state.orbit_enabled = offered.get().live && offered.get().orbit;
            set_menu_state(state);
            if let Some(window) = hub_window.upgrade() {
                refresh_hub(&window, &hub_controller.borrow());
            }
        });
    }

    let activate_window = window.as_weak();
    let activate_controller = Rc::clone(&controller);
    let activate = Box::new(move |tab: TabId| {
        activate_controller.borrow_mut().select_tab(tab);
        if let Some(window) = activate_window.upgrade() {
            sync_ui(&window, &activate_controller.borrow());
            window.window().request_redraw();
        }
    });
    let close_window = window.as_weak();
    let close = Box::new(move || {
        if let Some(window) = close_window.upgrade() {
            window.set_orbit_open(false);
            window.invoke_focus_page();
            window.window().request_redraw();
        }
    });
    let changed_window = window.as_weak();
    let changed_controller = Rc::clone(&controller);
    let controller_changed = Box::new(move || {
        if let Some(window) = changed_window.upgrade() {
            sync_ui(&window, &changed_controller.borrow());
            window.window().request_redraw();
        }
        sync();
    });
    let environment_window = window.as_weak();
    let environment = Box::new(move || Environment {
        dark: environment_window
            .upgrade()
            .is_some_and(|window| window.global::<ChromePalette>().get_dark()),
        reduce_motion: false,
    });

    let style: Rc<dyn RowStyle> = Rc::new(HubRowStyle::from_window(window));
    let host = OrbitHost::for_desktop(DesktopHost {
        controller: Rc::clone(&controller),
        rendering_context: Box::new(crate::engine::rendering_context),
        style,
        profile_name: "Personal".to_owned(),
        window_label: "Window 1".to_owned(),
        activate,
        close,
        controller_changed,
        environment,
    });
    let orbit = Rc::new(OrbitController::new(host, Rc::new(window.as_weak())));

    // The card's own callbacks go to input-hooks, which sends them to the ⌥ machine.
    let bridge = window.global::<SwitcherBridge>();
    let card_window = window.as_weak();
    let card_controller = Rc::clone(&controller);
    bridge.on_tile_clicked(move |group| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        if let Some(window) = card_window.upgrade() {
            input_hooks::card_tile_clicked(&card_controller, &window, group);
        }
    });
    let card_window = window.as_weak();
    let card_controller = Rc::clone(&controller);
    bridge.on_chip_clicked(move |digit| {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        if let Some(window) = card_window.upgrade() {
            input_hooks::card_chip_clicked(&card_controller, &window, digit);
        }
    });
    let card_window = window.as_weak();
    let card_controller = Rc::clone(&controller);
    bridge.on_dismissed(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        if let Some(window) = card_window.upgrade() {
            input_hooks::card_backdrop_pressed(&card_controller, &window);
        }
    });
    let card_window = window.as_weak();
    let card_controller = Rc::clone(&controller);
    bridge.on_change_keys(move || {
        let _slint = crate::callback_scope::InSlintCallback::enter();
        if let Some(window) = card_window.upgrade() {
            input_hooks::card_change_keys(&card_controller, &window);
        }
    });

    // The hub ring: the popover in the toolbar, its controller and the View menu's actions.
    let open_window = window.as_weak();
    let open_orbit: Rc<dyn Fn()> = Rc::new(move || {
        if let Some(window) = open_window.upgrade() {
            toggle(&window);
        }
    });
    let actions = hub_ring::main_window_actions(
        window,
        Rc::clone(&controller),
        web_view_focused,
        Some(open_orbit),
    );
    let hub = Rc::new(hub_ring::install(window, Rc::clone(&controller), actions));

    OFFERED.with(|slot| *slot.borrow_mut() = Some(Rc::clone(&offered)));
    GLUE.with(|slot| {
        *slot.borrow_mut() = Some(Glue {
            orbit: Rc::clone(&orbit),
            hub: Rc::clone(&hub),
        })
    });
    refresh_hub(window, &controller.borrow());
    input_hooks::register_orbit_host(Rc::new(OrbitSeam {
        window: window.as_weak(),
        orbit,
        offered: Rc::clone(&offered),
    }));
    input_hooks::register_card_host(Rc::new(CardSeam {
        window: window.as_weak(),
        controller: Rc::clone(&controller),
        card,
    }));
    register_ring_host(Rc::new(RingSeam {
        window: window.as_weak(),
        hub: Rc::clone(&hub),
        controller: Rc::clone(&controller),
        offered: Rc::clone(&offered),
    }));
    register_focus_host(Rc::new(FocusSeam {
        window: window.as_weak(),
        offered,
    }));
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use mercury_ui::orbit_view::data::Frame;
    use mercury_ui::{MainWindow, OrbitBridge, OrbitLevel, SwitcherBridge};
    use slint::ComponentHandle;

    use super::*;
    use crate::input_hooks::{FocusHost, Region};
    use crate::layout_switch::focus_host::FocusSeam;

    fn window() -> MainWindow {
        crate::settings::tests::init_slint();
        MainWindow::new().expect("the main window can be created")
    }

    #[test]
    fn the_bridge_gets_the_frames_single_values() {
        let window = window();
        let frame = Frame {
            level: OrbitLevel::Group,
            container_label: "Orbit, Research, 10 tabs".into(),
            focus_tab: 7,
            query_active: true,
            more_previews: 2,
            ..Frame::default()
        };

        OrbitWindow::set_frame(&window, &frame);

        let bridge = window.global::<OrbitBridge>();
        assert_eq!(bridge.get_level(), OrbitLevel::Group);
        assert_eq!(bridge.get_container_label(), "Orbit, Research, 10 tabs");
        assert_eq!(bridge.get_focus_tab(), 7);
        assert!(bridge.get_query_active());
        assert_eq!(bridge.get_more_previews(), 2);
    }

    #[test]
    fn not_registered_when_orbit_is_off() {
        // The seams are registered while the interface is live; each reports what the plan
        // offers, so Orbit's is unavailable while `orbit` is off.
        let mut appearance = AppearanceSettings::default();
        appearance.tab_groups.orbit = false;
        let off = Offered::of(&appearance);
        assert!(!off.orbit);
        assert!(!orbit_available(off), "no Orbit host while Orbit is off");

        appearance.tab_groups.orbit = true;
        let on = Offered::of(&appearance);
        assert!(on.live, "the interface is live in this branch");
        assert!(orbit_available(on));
    }

    #[test]
    fn chip_digit_is_one_based() {
        // `KeySwitcher` reports a chip's `index`, 1 to 9; the bridge forwards it unchanged and
        // the one conversion to the machine's 0-based index happens in input_hooks
        // (`a_chip_digit_becomes_a_zero_based_index` there).
        let window = window();
        let bridge = window.global::<SwitcherBridge>();
        let heard = Rc::new(Cell::new(0));
        let sink = Rc::clone(&heard);
        bridge.on_chip_clicked(move |digit| sink.set(digit));
        bridge.invoke_chip_clicked(1);
        assert_eq!(heard.get(), 1);
        bridge.invoke_chip_clicked(9);
        assert_eq!(heard.get(), 9);
    }

    #[test]
    fn regions_follow_the_plan() {
        let window = window();
        let regions_of = |appearance: &AppearanceSettings| {
            FocusSeam {
                window: window.as_weak(),
                offered: Rc::new(Cell::new(Offered::of(appearance))),
            }
            .regions()
        };

        let mut appearance = AppearanceSettings {
            layout: "mercury".to_owned(),
            ..AppearanceSettings::default()
        };
        appearance.tab_groups.ring = true;
        appearance.tab_groups.dock = false;
        let regions = regions_of(&appearance);
        assert!(!regions.contains(&Region::Dock), "no dock: {regions:?}");
        assert!(
            !regions.contains(&Region::Tabs),
            "the hub is shown, so Mercury has no tab row: {regions:?}"
        );
        assert_eq!(
            regions,
            vec![Region::Address, Region::Toolbar, Region::Page]
        );

        appearance.layout = "classic".to_owned();
        appearance.tab_groups.dock_in_classic = true;
        let regions = regions_of(&appearance);
        assert_eq!(
            regions,
            vec![
                Region::Address,
                Region::Toolbar,
                Region::Tabs,
                Region::Dock,
                Region::Page
            ]
        );
    }
}
