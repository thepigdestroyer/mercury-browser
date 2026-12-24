/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

#![cfg_attr(crown, allow(crown::jscontext_first_arg))]

use std::cell::Cell;

use app_units::Au;
use embedder_traits::{
    ClipboardAction, ContextMenuAction, ContextMenuElementInformation,
    ContextMenuElementInformationFlags, ContextMenuItem, ContextMenuRequest, EmbedderControlId,
    EmbedderControlRequest, EmbedderControlResponse, EmbedderMsg, MediaContextAction, PipelineRect, TooltipRequest,
};
use euclid::{Point2D, Rect, Size2D};
use js::context::JSContext;
use net_traits::CoreResourceMsg;
use net_traits::filemanager_thread::FileManagerThreadMsg;
use rustc_hash::FxHashMap;
use script_bindings::cell::DomRefCell;
use script_bindings::codegen::GenericBindings::HTMLAnchorElementBinding::HTMLAnchorElementMethods;
use script_bindings::codegen::GenericBindings::HTMLImageElementBinding::HTMLImageElementMethods;
use script_bindings::codegen::GenericBindings::HTMLMediaElementBinding::HTMLMediaElementMethods;
use script_bindings::codegen::GenericBindings::HistoryBinding::HistoryMethods;
use script_bindings::codegen::GenericBindings::WindowBinding::WindowMethods;
use script_bindings::inheritance::Castable;
use script_bindings::root::{Dom, DomRoot};
use servo_base::Epoch;
use servo_base::generic_channel::GenericSend;
use servo_url::ServoUrl;
use style_traits::CSSPixel;

use crate::dom::activation::Activatable;
use crate::dom::bindings::trace::NoTrace;
use crate::dom::inputevent::HitTestResult;
use crate::dom::iterators::ShadowIncluding;
use crate::dom::links::htmlhyperlinkelementutils::HyperlinkElementTraits;
use crate::dom::node::{Node, NodeTraits};
use crate::dom::types::{
    Element, HTMLAnchorElement, HTMLElement, HTMLImageElement, HTMLInputElement, HTMLMediaElement,
    HTMLSelectElement, Window,
};
use crate::messaging::MainThreadScriptMsg;

#[derive(JSTraceable, MallocSizeOf)]
#[cfg_attr(crown, crown::unrooted_must_root_lint::must_root)]
pub(crate) enum ControlElement {
    Select(Dom<HTMLSelectElement>),
    ColorInput(Dom<HTMLInputElement>),
    FileInput(Dom<HTMLInputElement>),
    Ime(Dom<HTMLElement>),
    ContextMenu(ContextMenuNodes),
    // Mercury: the picker of a date/time input and the validation bubble of an invalid control.
    DateTimeInput(Dom<HTMLInputElement>),
    ValidationMessage(Dom<HTMLElement>),
    Tooltip(Dom<HTMLElement>),
}

impl ControlElement {
    fn node(&self) -> &Node {
        match self {
            ControlElement::Select(element) => element.upcast::<Node>(),
            ControlElement::ColorInput(element) => element.upcast::<Node>(),
            ControlElement::FileInput(element) => element.upcast::<Node>(),
            ControlElement::Ime(element) => element.upcast::<Node>(),
            ControlElement::ContextMenu(context_menu_nodes) => &context_menu_nodes.node,
            ControlElement::DateTimeInput(element) => element.upcast::<Node>(),
            ControlElement::ValidationMessage(element) => element.upcast::<Node>(),
            ControlElement::Tooltip(element) => element.upcast::<Node>(),
        }
    }
}

impl js::gc::Rootable for ControlElement {}

#[derive(JSTraceable, MallocSizeOf)]
#[cfg_attr(crown, crown::unrooted_must_root_lint::must_root)]
pub(crate) struct DocumentEmbedderControls {
    /// The [`Window`] element for this [`DocumentUserInterfaceElements`].
    window: Dom<Window>,
    /// The id of the next user interface element that the `Document` requests that the
    /// embedder show. This is used to track user interface elements in the API.
    #[no_trace]
    user_interface_element_index: Cell<Epoch>,
    /// A map of visible user interface elements.
    visible_elements: DomRefCell<FxHashMap<NoTrace<Epoch>, ControlElement>>,
    /// The document origin recorded when each control got focus (Mercury, EC47): a fill must
    /// not put a credential into a document that changed since.
    focus_origins: DomRefCell<FxHashMap<NoTrace<Epoch>, String>>,
}

impl DocumentEmbedderControls {
    pub fn new(window: &Window) -> Self {
        Self {
            window: Dom::from_ref(window),
            user_interface_element_index: Default::default(),
            visible_elements: Default::default(),
            focus_origins: Default::default(),
        }
    }

    /// Generate the next unused [`EmbedderControlId`]. This method is only needed for some older
    /// types of controls that are still being migrated, and it will eventually be removed.
    pub(crate) fn next_control_id(&self) -> EmbedderControlId {
        let index = self.user_interface_element_index.get();
        self.user_interface_element_index.set(index.next());
        EmbedderControlId {
            webview_id: self.window.webview_id(),
            pipeline_id: self.window.pipeline_id(),
            index,
        }
    }

    #[cfg_attr(crown, expect(crown::unrooted_must_root))]
    pub(crate) fn show_embedder_control(
        &self,
        cx: &mut JSContext,
        element: ControlElement,
        request: EmbedderControlRequest,
        point: Option<Point2D<Au, CSSPixel>>,
    ) -> EmbedderControlId {
        if !matches!(element, ControlElement::Tooltip(..)) {
            self.hide_tooltip();
        }

        let id = self.next_control_id();
        let rect = point
            .map(|point| Rect::new(point, Size2D::zero()))
            .unwrap_or_else(|| {
                element
                    .node()
                    .upcast::<Node>()
                    .border_box(cx)
                    .unwrap_or_default()
            });

        self.visible_elements
            .borrow_mut()
            .insert(id.index.into(), element);

        let rect = PipelineRect {
            rect,
            pipeline_id: self.window.pipeline_id(),
        };
        self.send_embedder_control_request(request, id, rect);
        id
    }

    fn send_embedder_control_request(
        &self,
        request: EmbedderControlRequest,
        id: EmbedderControlId,
        rect: PipelineRect,
    ) {
        match request {
            EmbedderControlRequest::SelectElement(..) |
            EmbedderControlRequest::ColorPicker(..) |
            EmbedderControlRequest::InputMethod(..) |
            EmbedderControlRequest::Tooltip(..) |
            EmbedderControlRequest::ContextMenu(..) |
            // Mercury: the picker and the validation bubble are shown by the browser (ED15).
            EmbedderControlRequest::DateTimePicker(..) |
            EmbedderControlRequest::ValidationMessage(..) => self
                .window
                .send_to_embedder(EmbedderMsg::ShowEmbedderControl(id, rect, request)),
            EmbedderControlRequest::FilePicker(file_picker_request) => {
                let main_thread_sender = self.window.main_thread_script_chan().clone();
                let callback =
                    profile_traits::generic_callback::GenericCallback::new(move |result| {
                        let Ok(embedder_control_response) = result else {
                            return;
                        };
                        if let Err(error) = main_thread_sender.send(
                            MainThreadScriptMsg::ForwardEmbedderControlResponseFromFileManager(
                                id,
                                embedder_control_response,
                            ),
                        ) {
                            warn!("Could not send FileManager response to main thread: {error}")
                        }
                    })
                    .expect("Could not create callback");
                self.window
                    .as_global_scope()
                    .resource_threads()
                    .sender()
                    .send(CoreResourceMsg::ToFileManager(
                        FileManagerThreadMsg::SelectFiles(id, file_picker_request, callback),
                    ))
                    .unwrap();
            },
        }
    }

    /// Records the document origin of a focused control, for its fill answer (Mercury, EC47).
    pub(crate) fn remember_focus_origin(&self, id: EmbedderControlId, origin: &str) {
        self.focus_origins
            .borrow_mut()
            .insert(id.index.into(), origin.to_owned());
    }

    /// Shows the validation bubble of `element` with `message` (Mercury, ED15). The browser
    /// dismisses it (blur, input, a few seconds); the engine hides it here by the element.
    pub(crate) fn show_validation_message(
        &self,
        cx: &mut JSContext,
        element: &HTMLElement,
        message: &str,
    ) {
        // One message per control: a second replaces the first.
        self.hide_embedder_control_for_element(element.upcast());
        self.show_embedder_control(
            cx,
            ControlElement::ValidationMessage(Dom::from_ref(element)),
            EmbedderControlRequest::ValidationMessage(embedder_traits::ValidationMessage {
                message: embedder_traits::clamp_chars(
                    message,
                    embedder_traits::MAX_VALIDATION_MESSAGE_CHARS,
                ),
            }),
            None,
        );
    }

    pub(crate) fn hide_all_embedder_controls(&self) {
        self.hide_embedder_controls_given(|_| false)
    }

    pub(crate) fn hide_embedder_control_for_element(&self, element: &Element) {
        self.hide_embedder_controls_given(|control_element| {
            control_element.node() != element.upcast()
        })
    }

    fn hide_embedder_controls_given<Callback>(&self, callback: Callback)
    where
        Callback: Fn(&ControlElement) -> bool,
    {
        self.visible_elements
            .borrow_mut()
            .retain(|index, control_element| {
                if callback(control_element) {
                    return true;
                }
                let id = EmbedderControlId {
                    webview_id: self.window.webview_id(),
                    pipeline_id: self.window.pipeline_id(),
                    index: index.0,
                };
                self.window
                    .send_to_embedder(EmbedderMsg::HideEmbedderControl(id));
                false
            });
    }

    pub(crate) fn handle_embedder_control_response(
        &self,
        cx: &mut JSContext,
        id: EmbedderControlId,
        response: EmbedderControlResponse,
    ) {
        assert_eq!(self.window.pipeline_id(), id.pipeline_id);
        assert_eq!(self.window.webview_id(), id.webview_id);

        rooted!(&in(cx) let visible_element = self.visible_elements.borrow_mut().remove(&id.index.into()));

        let Some(element) = &*visible_element else {
            return;
        };

        // Never process embedder responses on inactive `Document`s.
        if !element.node().owner_doc().is_active() {
            return;
        }

        match (element, response) {
            (
                ControlElement::Select(select_element),
                EmbedderControlResponse::SelectElement(response),
            ) => {
                select_element.handle_embedder_response(cx, response);
            },
            (
                ControlElement::ColorInput(input_element),
                EmbedderControlResponse::ColorPicker(response),
            ) => {
                input_element.handle_color_picker_response(cx, response);
            },
            (
                ControlElement::FileInput(input_element),
                EmbedderControlResponse::FilePicker(response),
            ) => {
                input_element.handle_file_picker_response(cx, response);
            },
            (
                ControlElement::ContextMenu(context_menu_nodes),
                EmbedderControlResponse::ContextMenu(action),
            ) => {
                self.hide_tooltip();
                context_menu_nodes.handle_context_menu_action(action, cx);
            },
            // Mercury: the picker's answer is sanitised by the input (ED15).
            (
                ControlElement::DateTimeInput(input_element),
                EmbedderControlResponse::DateTimePicker(value),
            ) => {
                input_element.handle_date_time_picker_response(cx, value);
            },
            // Mercury: a credential fill, checked against the origin at focus time (EC47).
            (
                ControlElement::Ime(element),
                EmbedderControlResponse::InputMethod(embedder_traits::InputMethodResponse::Fill {
                    text,
                }),
            ) => {
                let origin = self
                    .focus_origins
                    .borrow()
                    .get(&id.index.into())
                    .cloned()
                    .unwrap_or_default();
                if crate::dom::mercury_forms::fill_credential(
                    cx,
                    &**element,
                    &origin,
                    text,
                ) {
                    // Still the focused field: the control stays pending for the next answer.
                    self.visible_elements.borrow_mut().insert(
                        id.index.into(),
                        ControlElement::Ime(Dom::from_ref(&**element)),
                    );
                }
            },
            (_, _) => unreachable!(
                "The response to a form control should always match it's originating type."
            ),
        }
    }

    pub(crate) fn show_context_menu(&self, cx: &mut JSContext, hit_test_result: &HitTestResult) {
        {
            let mut visible_elements = self.visible_elements.borrow_mut();
            visible_elements.retain(|index, control_element| {
                if matches!(control_element, ControlElement::ContextMenu(..)) {
                    let id = EmbedderControlId {
                        webview_id: self.window.webview_id(),
                        pipeline_id: self.window.pipeline_id(),
                        index: index.0,
                    };
                    self.window
                        .send_to_embedder(EmbedderMsg::HideEmbedderControl(id));
                    false
                } else {
                    true
                }
            });
        }

        let mut anchor_element = None;
        let mut image_element = None;
        let mut media_element = None;
        for node in hit_test_result
            .node
            .inclusive_ancestors(ShadowIncluding::Yes)
        {
            if anchor_element.is_none() &&
                let Some(candidate_anchor_element) = node.downcast::<HTMLAnchorElement>() &&
                candidate_anchor_element.is_instance_activatable()
            {
                anchor_element = Some(DomRoot::from_ref(candidate_anchor_element));
            }

            if image_element.is_none() &&
                let Some(candidate_image_element) = node.downcast::<HTMLImageElement>()
            {
                image_element = Some(DomRoot::from_ref(candidate_image_element))
            }

            if media_element.is_none() &&
                let Some(candidate_media_element) = node.downcast::<HTMLMediaElement>()
            {
                media_element = Some(DomRoot::from_ref(candidate_media_element))
            }
        }

        let mut info = ContextMenuElementInformation::default();
        let mut items = Vec::new();
        if let Some(anchor_element) = anchor_element.as_ref() {
            info.flags.insert(ContextMenuElementInformationFlags::Link);
            info.link_url = anchor_element
                .full_href_url_for_user_interface()
                .map(ServoUrl::into_url);

            items.extend(vec![
                ContextMenuItem::Item {
                    label: "Open Link in New View".into(),
                    action: ContextMenuAction::OpenLinkInNewWebView,
                    enabled: true,
                },
                ContextMenuItem::Item {
                    label: "Copy Link".into(),
                    action: ContextMenuAction::CopyLink,
                    enabled: true,
                },
                ContextMenuItem::Separator,
            ]);
        }

        if let Some(image_element) = image_element.as_ref() {
            info.flags.insert(ContextMenuElementInformationFlags::Image);
            info.image_url = image_element
                .full_image_url_for_user_interface()
                .map(ServoUrl::into_url);

            items.extend(vec![
                ContextMenuItem::Item {
                    label: "Open Image in New View".into(),
                    action: ContextMenuAction::OpenImageInNewView,
                    enabled: true,
                },
                ContextMenuItem::Item {
                    label: "Copy Image Link".into(),
                    action: ContextMenuAction::CopyImageLink,
                    enabled: true,
                },
                // Mercury: the image itself, as pixels (EB13).
                ContextMenuItem::Item {
                    label: "Copy Image".into(),
                    action: ContextMenuAction::CopyImage,
                    enabled: true,
                },
                ContextMenuItem::Separator,
            ]);
        }

        if let Some(media_element) = media_element.as_ref() {
            items.extend(vec![
                ContextMenuItem::Item {
                    label: if media_element.Paused() {
                        "Play".into()
                    } else {
                        "Pause".into()
                    },
                    action: ContextMenuAction::Media(MediaContextAction::PlayPause),
                    enabled: true,
                },
                ContextMenuItem::Item {
                    label: if media_element.Muted() {
                        "Unmute".into()
                    } else {
                        "Mute".into()
                    },
                    action: ContextMenuAction::Media(MediaContextAction::Mute),
                    enabled: true,
                },
                ContextMenuItem::Item {
                    label: "Loop".into(),
                    action: ContextMenuAction::Media(MediaContextAction::Loop),
                    enabled: true,
                },
                ContextMenuItem::Item {
                    label: "Show Controls".into(),
                    action: ContextMenuAction::Media(MediaContextAction::Controls),
                    enabled: true,
                },
                ContextMenuItem::Separator,
            ]);
        }

        let document = self.window.Document();
        let editing_context = document.editing_context(cx.no_gc(), &hit_test_result.node);

        // Mercury: the page's data for the browser's own menu entries (EB12).
        info.details = Some(crate::dom::mercury_forms::context_menu_details(
            cx,
            &document,
            hit_test_result,
            &editing_context,
            anchor_element.as_deref(),
        ));

        let has_selection = editing_context.has_uncollapsed_selection();
        if has_selection {
            info.flags
                .insert(ContextMenuElementInformationFlags::Selection);
        }

        let can_cut = has_selection && editing_context.cutting_enabled(cx);
        let can_copy = has_selection && editing_context.copying_enabled();
        let can_paste = editing_context.pasting_enabled(cx);
        if can_paste {
            info.flags
                .insert(ContextMenuElementInformationFlags::EditableText);
        }
        items.extend(vec![
            ContextMenuItem::Item {
                label: "Cut".into(),
                action: ContextMenuAction::Cut,
                enabled: can_cut,
            },
            ContextMenuItem::Item {
                label: "Copy".into(),
                action: ContextMenuAction::Copy,
                enabled: can_copy,
            },
            ContextMenuItem::Item {
                label: "Paste".into(),
                action: ContextMenuAction::Paste,
                enabled: can_paste,
            },
            ContextMenuItem::Item {
                label: "Select All".into(),
                action: ContextMenuAction::SelectAll,
                enabled: editing_context.has_selectable_text(),
            },
            ContextMenuItem::Separator,
        ]);

        items.extend(vec![
            ContextMenuItem::Item {
                label: "Back".into(),
                action: ContextMenuAction::GoBack,
                enabled: true,
            },
            ContextMenuItem::Item {
                label: "Forward".into(),
                action: ContextMenuAction::GoForward,
                enabled: true,
            },
            ContextMenuItem::Item {
                label: "Reload".into(),
                action: ContextMenuAction::Reload,
                enabled: true,
            },
        ]);

        self.show_embedder_control(
            cx,
            ControlElement::ContextMenu(ContextMenuNodes {
                node: hit_test_result.node.as_traced(),
                anchor_element: anchor_element.map(|element| element.as_traced()),
                image_element: image_element.map(|element| element.as_traced()),
                media_element: media_element.map(|element| element.as_traced()),
            }),
            // Mercury: box the context menu to bound the size of EmbedderMsg.
            EmbedderControlRequest::ContextMenu(Box::new(ContextMenuRequest {
                element_info: info,
                items,
            })),
            Some(hit_test_result.point_in_frame.map(Au::from_f32_px)),
        );
    }

    pub(crate) fn hide_tooltip(&self) {
        self.visible_elements
            .borrow_mut()
            .retain(|index, control_element| {
                if matches!(control_element, ControlElement::Tooltip(..)) {
                    let id = EmbedderControlId {
                        webview_id: self.window.webview_id(),
                        pipeline_id: self.window.pipeline_id(),
                        index: index.0,
                    };
                    self.window
                        .send_to_embedder(EmbedderMsg::HideEmbedderControl(id));
                    false
                } else {
                    true
                }
            })
    }

    pub(crate) fn show_tooltip(
        &self,
        cx: &mut JSContext,
        text: String,
        element: &HTMLElement,
        point_in_frame: Point2D<f32, CSSPixel>,
    ) {
        self.hide_tooltip();

        self.show_embedder_control(
            cx,
            ControlElement::Tooltip(Dom::from_ref(element)),
            EmbedderControlRequest::Tooltip(TooltipRequest { text }),
            Some(point_in_frame.map(Au::from_f32_px)),
        );
    }
}

#[derive(JSTraceable, MallocSizeOf)]
#[cfg_attr(crown, crown::unrooted_must_root_lint::must_root)]
pub(crate) struct ContextMenuNodes {
    /// The node that this menu was triggered on.
    node: Dom<Node>,
    /// The first inclusive ancestor of this node that is an `<a>` if one exists.
    anchor_element: Option<Dom<HTMLAnchorElement>>,
    /// The first inclusive ancestor of this node that is an `<img>` if one exists.
    image_element: Option<Dom<HTMLImageElement>>,
    /// The first inclusive ancestor of this node that is a media element if one exists.
    media_element: Option<Dom<HTMLMediaElement>>,
}

impl ContextMenuNodes {
    fn handle_context_menu_action(&self, action: Option<ContextMenuAction>, cx: &mut JSContext) {
        let Some(action) = action else {
            return;
        };

        let window = self.node.owner_window();
        let document = window.Document();
        let set_clipboard_text = |string: String| {
            if string.is_empty() {
                return;
            }
            window.send_to_embedder(EmbedderMsg::SetClipboardText(window.webview_id(), string));
        };

        match action {
            ContextMenuAction::GoBack => {
                let _ = window.History(cx).Back();
            },
            ContextMenuAction::GoForward => {
                let _ = window.History(cx).Forward();
            },
            ContextMenuAction::Reload => {
                window.Location(cx).reload_without_origin_check(cx, &window);
            },
            ContextMenuAction::CopyLink => {
                let Some(anchor_element) = &self.anchor_element else {
                    return;
                };

                let url_string = anchor_element
                    .full_href_url_for_user_interface()
                    .as_ref()
                    .map(ServoUrl::to_string)
                    .unwrap_or_else(|| String::from(anchor_element.Href(cx.no_gc())));
                set_clipboard_text(url_string);
            },
            ContextMenuAction::OpenLinkInNewWebView => {
                let Some(anchor_element) = &self.anchor_element else {
                    return;
                };
                if let Some(url) = anchor_element.full_href_url_for_user_interface() {
                    document.event_handler().open_url_in_new_webview(cx, url);
                };
            },
            ContextMenuAction::CopyImageLink => {
                let Some(image_element) = &self.image_element else {
                    return;
                };
                let url_string = image_element
                    .full_image_url_for_user_interface()
                    .as_ref()
                    .map(ServoUrl::to_string)
                    .unwrap_or_else(|| String::from(image_element.CurrentSrc()));
                set_clipboard_text(url_string);
            },
            ContextMenuAction::OpenImageInNewView => {
                let Some(image_element) = &self.image_element else {
                    return;
                };
                if let Some(url) = image_element.full_image_url_for_user_interface() {
                    document.event_handler().open_url_in_new_webview(cx, url);
                }
            },
            ContextMenuAction::Cut => {
                let editing_context = document.editing_context(cx.no_gc(), &self.node);
                document.handle_clipboard_action(cx, &editing_context, ClipboardAction::Cut);
            },
            ContextMenuAction::Copy => {
                let editing_context = document.editing_context(cx.no_gc(), &self.node);
                document.handle_clipboard_action(cx, &editing_context, ClipboardAction::Copy);
            },
            ContextMenuAction::Paste => {
                let editing_context = document.editing_context(cx.no_gc(), &self.node);
                document.handle_clipboard_action(cx, &editing_context, ClipboardAction::Paste);
            },
            ContextMenuAction::SelectAll => {
                let editing_context = document.editing_context(cx.no_gc(), &self.node);
                editing_context.select_all(cx);
            },
            // Mercury: the image's pixels go to the clipboard as a rich write (EB13).
            ContextMenuAction::CopyImage => {
                let Some(image_element) = &self.image_element else {
                    return;
                };
                let Some(image) = crate::dom::mercury_copy::image_of(image_element) else {
                    return;
                };
                crate::dom::mercury_clipboard::write_user_content(
                    &window,
                    embedder_traits::ClipboardSource::ContextMenu,
                    Vec::new(),
                    Some(image),
                    true,
                );
            },
            // Mercury: the media rows act on the element the menu was opened on (EB12).
            ContextMenuAction::Media(action) => {
                let Some(media) = &self.media_element else {
                    return;
                };
                match action {
                    MediaContextAction::PlayPause => {
                        if media.Paused() {
                            let mut realm = js::realm::CurrentRealm::assert(cx);
                            let _ = media.Play(&mut realm);
                        } else {
                            media.Pause(cx);
                        }
                    },
                    MediaContextAction::Mute => media.SetMuted(cx, !media.Muted()),
                    MediaContextAction::Loop => media.SetLoop(cx, !media.Loop()),
                    MediaContextAction::Controls => media.SetControls(cx, !media.Controls()),
                }
            },
        }
    }
}
