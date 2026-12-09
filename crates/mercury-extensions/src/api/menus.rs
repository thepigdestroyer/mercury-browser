// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! `chrome.contextMenus`/`menus` (EE34): the menu items an extension adds, the tree the shell
//! renders, and the click information `onClicked` gets.
//!
//! Behaviour per Chrome's `chrome.contextMenus` reference (<https://developer.chrome.com/docs/extensions/reference/api/contextMenus>)
//! and MDN's `menus` pages: items nest by `parentId`, show by context (`all`, `page`, `selection`,
//! `link`, `image`, ...) and by document/target URL patterns, radio items are exclusive among
//! their siblings, and a click reports the item and where it happened. The Slint menu is the
//! window's; this is the model behind it.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use url::Url;

use crate::match_pattern::MatchPattern;

use super::dispatch::{ApiResponse, ExtensionContext, field, field_bool, field_str, get_object};
use super::limits::Limits;
use super::request::{ApiError, CallbackId, ValidatedCall};
use super::schema::Value;

/// Where a menu item shows (Chrome's `ContextType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ContextType {
    /// Every context.
    All,
    /// The page itself (not a link, image, ...).
    Page,
    /// A frame.
    Frame,
    /// Selected text.
    Selection,
    /// A link.
    Link,
    /// An editable field.
    Editable,
    /// An image.
    Image,
    /// A video.
    Video,
    /// Audio.
    Audio,
    /// The launcher (ChromeOS).
    Launcher,
    /// The MV2 browser action.
    BrowserAction,
    /// The MV2 page action.
    PageAction,
    /// The toolbar action.
    Action,
    /// A tab strip entry.
    Tab,
}

impl ContextType {
    /// Chrome's name.
    pub fn name(self) -> &'static str {
        match self {
            ContextType::All => "all",
            ContextType::Page => "page",
            ContextType::Frame => "frame",
            ContextType::Selection => "selection",
            ContextType::Link => "link",
            ContextType::Editable => "editable",
            ContextType::Image => "image",
            ContextType::Video => "video",
            ContextType::Audio => "audio",
            ContextType::Launcher => "launcher",
            ContextType::BrowserAction => "browser_action",
            ContextType::PageAction => "page_action",
            ContextType::Action => "action",
            ContextType::Tab => "tab",
        }
    }

    /// From Chrome's name.
    pub fn parse(s: &str) -> Option<ContextType> {
        Some(match s {
            "all" => ContextType::All,
            "page" => ContextType::Page,
            "frame" => ContextType::Frame,
            "selection" => ContextType::Selection,
            "link" => ContextType::Link,
            "editable" => ContextType::Editable,
            "image" => ContextType::Image,
            "video" => ContextType::Video,
            "audio" => ContextType::Audio,
            "launcher" => ContextType::Launcher,
            "browser_action" => ContextType::BrowserAction,
            "page_action" => ContextType::PageAction,
            "action" => ContextType::Action,
            "tab" => ContextType::Tab,
            _ => return None,
        })
    }
}

/// What a menu item is (Chrome's `ItemType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ItemType {
    /// A normal item.
    #[default]
    Normal,
    /// A checkable item.
    Checkbox,
    /// A radio item, exclusive among its siblings.
    Radio,
    /// A separator line.
    Separator,
}

impl ItemType {
    /// Chrome's name.
    pub fn name(self) -> &'static str {
        match self {
            ItemType::Normal => "normal",
            ItemType::Checkbox => "checkbox",
            ItemType::Radio => "radio",
            ItemType::Separator => "separator",
        }
    }

    /// From Chrome's name.
    pub fn parse(s: &str) -> Option<ItemType> {
        Some(match s {
            "normal" => ItemType::Normal,
            "checkbox" => ItemType::Checkbox,
            "radio" => ItemType::Radio,
            "separator" => ItemType::Separator,
            _ => return None,
        })
    }
}

/// The fields `create` and `update` accept.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MenuProps {
    /// The id; one is generated when absent.
    pub id: Option<String>,
    /// The parent.
    pub parent_id: Option<String>,
    /// The label (empty for a separator).
    pub title: Option<String>,
    /// Where it shows (default: `page`).
    pub contexts: Option<Vec<ContextType>>,
    /// What it is.
    pub item_type: Option<ItemType>,
    /// Checked state.
    pub checked: Option<bool>,
    /// Enabled.
    pub enabled: Option<bool>,
    /// Visible.
    pub visible: Option<bool>,
    /// Show only on documents matching these patterns.
    pub document_url_patterns: Option<Vec<String>>,
    /// Show only when the clicked target matches these patterns.
    pub target_url_patterns: Option<Vec<String>>,
    /// The callback that runs on a click.
    pub onclick: Option<CallbackId>,
    /// A command that runs instead.
    pub command: Option<String>,
}

/// One registered menu item.
#[derive(Debug, Clone, PartialEq)]
pub struct MenuItem {
    /// The id.
    pub id: String,
    /// The parent.
    pub parent_id: Option<String>,
    /// The label.
    pub title: String,
    /// Where it shows.
    pub contexts: Vec<ContextType>,
    /// What it is.
    pub item_type: ItemType,
    /// Checked.
    pub checked: bool,
    /// Enabled.
    pub enabled: bool,
    /// Visible.
    pub visible: bool,
    /// Document URL filters.
    pub document_url_patterns: Vec<String>,
    /// Target URL filters.
    pub target_url_patterns: Vec<String>,
    /// The click callback.
    pub onclick: Option<CallbackId>,
    /// The command.
    pub command: Option<String>,
    /// Creation order, for a stable menu.
    pub order: u64,
}

impl MenuItem {
    /// The JSON of Chrome's `MenuItem`.
    pub fn to_value(&self) -> Value {
        let mut o = BTreeMap::new();
        o.insert("id".to_owned(), Value::Str(self.id.clone()));
        if let Some(parent) = &self.parent_id {
            o.insert("parentId".to_owned(), Value::Str(parent.clone()));
        }
        o.insert("title".to_owned(), Value::Str(self.title.clone()));
        o.insert(
            "type".to_owned(),
            Value::Str(self.item_type.name().to_owned()),
        );
        o.insert("checked".to_owned(), Value::Bool(self.checked));
        o.insert("enabled".to_owned(), Value::Bool(self.enabled));
        o.insert("visible".to_owned(), Value::Bool(self.visible));
        o.insert(
            "contexts".to_owned(),
            Value::List(
                self.contexts
                    .iter()
                    .map(|c| Value::Str(c.name().to_owned()))
                    .collect(),
            ),
        );
        Value::Object(o)
    }
}

/// What the user right-clicked, for filtering and for `onClicked`.
#[derive(Debug, Clone, Default)]
pub struct MenuContext {
    /// The active contexts (`page`, plus `link`, `selection`, `image`, ... as applicable).
    pub active: BTreeSet<ContextType>,
    /// The document URL.
    pub document_url: Option<Url>,
    /// The link/image/media URL under the cursor.
    pub target_url: Option<Url>,
    /// The tab.
    pub tab: Option<i64>,
    /// Selected text.
    pub selection: Option<String>,
    /// Whether the click was in an editable field.
    pub editable: bool,
}

/// A rendered menu: one item and its children.
#[derive(Debug, Clone, PartialEq)]
pub struct MenuNode {
    /// The item.
    pub item: MenuItem,
    /// Its children, in order.
    pub children: Vec<MenuNode>,
}

/// The information `onClicked` gets (Chrome's `OnClickData`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct OnClickData {
    /// The item's id.
    pub menu_item_id: String,
    /// Its parent's id.
    pub parent_menu_item_id: Option<String>,
    /// `image`, `video`, `audio` or none.
    pub media_type: Option<String>,
    /// The link URL, if a link was clicked.
    pub link_url: Option<String>,
    /// The image/media source URL.
    pub src_url: Option<String>,
    /// The page URL.
    pub page_url: Option<String>,
    /// The frame URL.
    pub frame_url: Option<String>,
    /// Selected text.
    pub selection_text: Option<String>,
    /// Whether the click was in an editable field.
    pub editable: bool,
    /// The checked state after the click.
    pub checked: Option<bool>,
    /// The checked state before the click.
    pub was_checked: Option<bool>,
}

impl OnClickData {
    /// The JSON Chrome passes.
    pub fn to_value(&self) -> Value {
        let mut o = BTreeMap::new();
        o.insert(
            "menuItemId".to_owned(),
            Value::Str(self.menu_item_id.clone()),
        );
        if let Some(parent) = &self.parent_menu_item_id {
            o.insert("parentMenuItemId".to_owned(), Value::Str(parent.clone()));
        }
        for (name, v) in [
            ("mediaType", &self.media_type),
            ("linkUrl", &self.link_url),
            ("srcUrl", &self.src_url),
            ("pageUrl", &self.page_url),
            ("frameUrl", &self.frame_url),
            ("selectionText", &self.selection_text),
        ] {
            if let Some(v) = v {
                o.insert(name.to_owned(), Value::Str(v.clone()));
            }
        }
        o.insert("editable".to_owned(), Value::Bool(self.editable));
        if let Some(checked) = self.checked {
            o.insert("checked".to_owned(), Value::Bool(checked));
        }
        if let Some(was) = self.was_checked {
            o.insert("wasChecked".to_owned(), Value::Bool(was));
        }
        Value::Object(o)
    }
}

/// The menu items of one extension.
#[derive(Debug, Clone)]
pub struct MenuRegistry {
    /// By id.
    pub items: BTreeMap<String, MenuItem>,
    /// Clicks not delivered to the shell yet.
    pub clicks: VecDeque<OnClickData>,
    /// The caps.
    pub limits: Limits,
    next_order: u64,
    next_generated: u64,
}

impl MenuRegistry {
    /// An empty registry.
    pub fn new(limits: Limits) -> MenuRegistry {
        MenuRegistry {
            items: BTreeMap::new(),
            clicks: VecDeque::new(),
            limits,
            next_order: 1,
            next_generated: 1,
        }
    }

    fn depth(&self, id: &str) -> usize {
        let mut depth = 1;
        let mut current = self.items.get(id).and_then(|i| i.parent_id.as_deref());
        while let Some(parent) = current {
            depth += 1;
            if depth > self.limits.max_menu_depth {
                break;
            }
            current = self.items.get(parent).and_then(|i| i.parent_id.as_deref());
        }
        depth
    }

    /// `create`: returns the id.
    pub fn create(&mut self, props: &MenuProps) -> Result<String, ApiError> {
        if self.items.len() >= self.limits.max_menus {
            return Err(ApiError::TooMany {
                what: "menu items",
                limit: self.limits.max_menus,
            });
        }
        let id = match &props.id {
            Some(id) => {
                if self.items.contains_key(id) {
                    return Err(ApiError::AlreadyExists { what: "menu item" });
                }
                if id.is_empty() || id.len() > 256 {
                    return Err(ApiError::BadRequest {
                        message: "invalid menu id",
                    });
                }
                id.clone()
            }
            None => loop {
                let id = format!("mercury-{}", self.next_generated);
                self.next_generated = self.next_generated.saturating_add(1);
                if !self.items.contains_key(&id) {
                    break id;
                }
            },
        };
        if let Some(parent) = &props.parent_id
            && !self.items.contains_key(parent)
        {
            return Err(ApiError::NotFound {
                what: "parent menu item",
            });
        }
        if let Some(parent) = &props.parent_id
            && self.depth(parent) + 1 > self.limits.max_menu_depth
        {
            return Err(ApiError::TooMany {
                what: "menu nesting levels",
                limit: self.limits.max_menu_depth,
            });
        }
        let item_type = props.item_type.unwrap_or_default();
        let title = props.title.clone().unwrap_or_default();
        if item_type != ItemType::Separator && title.is_empty() {
            return Err(ApiError::BadRequest {
                message: "a menu item needs a title",
            });
        }
        if item_type == ItemType::Separator && props.parent_id.is_none() {
            return Err(ApiError::BadRequest {
                message: "a separator needs a parent",
            });
        }
        let contexts = match &props.contexts {
            Some(list) if !list.is_empty() => list.clone(),
            _ => vec![ContextType::Page],
        };
        let item = MenuItem {
            id: id.clone(),
            parent_id: props.parent_id.clone(),
            title,
            contexts,
            item_type,
            checked: props.checked.unwrap_or(false),
            enabled: props.enabled.unwrap_or(true),
            visible: props.visible.unwrap_or(true),
            document_url_patterns: props.document_url_patterns.clone().unwrap_or_default(),
            target_url_patterns: props.target_url_patterns.clone().unwrap_or_default(),
            onclick: props.onclick,
            command: props.command.clone(),
            order: self.next_order,
        };
        self.next_order = self.next_order.saturating_add(1);
        self.items.insert(id.clone(), item);
        Ok(id)
    }

    /// `update`.
    pub fn update(&mut self, id: &str, props: &MenuProps) -> Result<(), ApiError> {
        let item = self
            .items
            .get_mut(id)
            .ok_or(ApiError::NotFound { what: "menu item" })?;
        if let Some(title) = &props.title {
            item.title = title.clone();
        }
        if let Some(contexts) = &props.contexts
            && !contexts.is_empty()
        {
            item.contexts = contexts.clone();
        }
        if let Some(item_type) = props.item_type {
            item.item_type = item_type;
        }
        if let Some(checked) = props.checked {
            item.checked = checked;
        }
        if let Some(enabled) = props.enabled {
            item.enabled = enabled;
        }
        if let Some(visible) = props.visible {
            item.visible = visible;
        }
        if let Some(onclick) = props.onclick {
            item.onclick = Some(onclick);
        }
        if let Some(patterns) = &props.document_url_patterns {
            item.document_url_patterns = patterns.clone();
        }
        if let Some(patterns) = &props.target_url_patterns {
            item.target_url_patterns = patterns.clone();
        }
        Ok(())
    }

    /// `get`.
    pub fn get(&self, id: &str) -> Option<&MenuItem> {
        self.items.get(id)
    }

    /// `remove`: the item and its subtree; how many were removed.
    pub fn remove(&mut self, id: &str) -> usize {
        if !self.items.contains_key(id) {
            return 0;
        }
        let mut doomed = BTreeSet::from([id.to_owned()]);
        loop {
            let children: Vec<String> = self
                .items
                .values()
                .filter(|i| i.parent_id.as_ref().is_some_and(|p| doomed.contains(p)))
                .map(|i| i.id.clone())
                .collect();
            let before = doomed.len();
            doomed.extend(children);
            if doomed.len() == before {
                break;
            }
        }
        let count = doomed.len();
        for id in doomed {
            self.items.remove(&id);
        }
        count
    }

    /// `removeAll`: how many were removed.
    pub fn remove_all(&mut self) -> usize {
        let n = self.items.len();
        self.items.clear();
        n
    }

    /// Every item, parents before children, in creation order.
    pub fn items(&self) -> Vec<&MenuItem> {
        let mut out: Vec<&MenuItem> = self.items.values().collect();
        out.sort_by_key(|i| i.order);
        out
    }

    fn context_matches(item: &MenuItem, context: &MenuContext) -> bool {
        item.contexts.contains(&ContextType::All)
            || item.contexts.contains(&ContextType::Page)
                && !context.active.contains(&ContextType::Action)
            || item.contexts.iter().any(|c| context.active.contains(c))
    }

    fn url_matches(patterns: &[String], url: Option<&Url>) -> bool {
        if patterns.is_empty() {
            return true;
        }
        let Some(url) = url else {
            return false;
        };
        patterns.iter().any(|p| {
            MatchPattern::parse(p)
                .map(|pattern| pattern.matches(url))
                .unwrap_or(false)
        })
    }

    /// The menu the shell renders for this context: visible items whose context and URL filters
    /// match, nested under their parents, in creation order.
    pub fn build_menu(&self, context: &MenuContext) -> Vec<MenuNode> {
        fn children(
            registry: &MenuRegistry,
            parent: Option<&str>,
            context: &MenuContext,
        ) -> Vec<MenuNode> {
            let mut items: Vec<&MenuItem> = registry
                .items
                .values()
                .filter(|i| i.parent_id.as_deref() == parent)
                .filter(|i| i.visible && MenuRegistry::context_matches(i, context))
                .filter(|i| {
                    MenuRegistry::url_matches(
                        &i.document_url_patterns,
                        context.document_url.as_ref(),
                    )
                })
                .filter(|i| {
                    MenuRegistry::url_matches(&i.target_url_patterns, context.target_url.as_ref())
                })
                .collect();
            items.sort_by_key(|i| i.order);
            items
                .into_iter()
                .map(|item| MenuNode {
                    item: item.clone(),
                    children: children(registry, Some(&item.id), context),
                })
                .collect()
        }
        children(self, None, context)
    }

    /// A click on an item: toggles checkboxes and radios and returns the click info, if the item
    /// is visible and enabled.
    pub fn click(&mut self, id: &str, context: &MenuContext) -> Result<OnClickData, ApiError> {
        let item = self
            .items
            .get(id)
            .cloned()
            .ok_or(ApiError::NotFound { what: "menu item" })?;
        if !item.visible || !item.enabled || item.item_type == ItemType::Separator {
            return Err(ApiError::InvalidState {
                message: "the menu item is not clickable",
            });
        }
        let was_checked = item.checked;
        let mut checked = item.checked;
        match item.item_type {
            ItemType::Checkbox => {
                checked = !checked;
                if let Some(item) = self.items.get_mut(id) {
                    item.checked = checked;
                }
            }
            ItemType::Radio => {
                checked = true;
                let siblings: Vec<String> = self
                    .items
                    .values()
                    .filter(|i| i.parent_id == item.parent_id && i.item_type == ItemType::Radio)
                    .map(|i| i.id.clone())
                    .collect();
                for sibling in siblings {
                    if let Some(sibling_item) = self.items.get_mut(&sibling) {
                        sibling_item.checked = sibling == id;
                    }
                }
            }
            _ => {}
        }
        let data = OnClickData {
            menu_item_id: item.id.clone(),
            parent_menu_item_id: item.parent_id.clone(),
            media_type: None,
            link_url: if context.active.contains(&ContextType::Link) {
                context.target_url.as_ref().map(Url::to_string)
            } else {
                None
            },
            src_url: if context.active.contains(&ContextType::Image)
                || context.active.contains(&ContextType::Video)
                || context.active.contains(&ContextType::Audio)
            {
                context.target_url.as_ref().map(Url::to_string)
            } else {
                None
            },
            page_url: context.document_url.as_ref().map(Url::to_string),
            frame_url: context.document_url.as_ref().map(Url::to_string),
            selection_text: context.selection.clone(),
            editable: context.editable,
            checked: match item.item_type {
                ItemType::Checkbox | ItemType::Radio => Some(checked),
                _ => None,
            },
            was_checked: match item.item_type {
                ItemType::Checkbox | ItemType::Radio => Some(was_checked),
                _ => None,
            },
        };
        if self.clicks.len() >= 1_000 {
            self.clicks.pop_front();
        }
        self.clicks.push_back(data.clone());
        Ok(data)
    }

    /// Drains the click log.
    pub fn take_clicks(&mut self) -> Vec<OnClickData> {
        self.clicks.drain(..).collect()
    }
}

fn contexts_of(object: &BTreeMap<String, Value>) -> Result<Option<Vec<ContextType>>, ApiError> {
    match object.get("contexts") {
        None => Ok(None),
        Some(Value::List(items)) => items
            .iter()
            .map(|v| match v {
                Value::Str(s) => ContextType::parse(s).ok_or(ApiError::BadRequest {
                    message: "invalid context type",
                }),
                _ => Err(ApiError::BadRequest {
                    message: "contexts must be strings",
                }),
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Some),
        Some(_) => Err(ApiError::BadRequest {
            message: "contexts must be an array",
        }),
    }
}

fn string_list(
    object: &BTreeMap<String, Value>,
    name: &str,
) -> Result<Option<Vec<String>>, ApiError> {
    match object.get(name) {
        None => Ok(None),
        Some(Value::List(items)) => items
            .iter()
            .map(|v| match v {
                Value::Str(s) => Ok(s.clone()),
                _ => Err(ApiError::BadRequest {
                    message: "patterns must be strings",
                }),
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Some),
        Some(_) => Err(ApiError::BadRequest {
            message: "patterns must be an array",
        }),
    }
}

fn props_from(object: &BTreeMap<String, Value>) -> Result<MenuProps, ApiError> {
    let item_type = match field_str(object, "type")? {
        None => None,
        Some(s) => Some(ItemType::parse(&s).ok_or(ApiError::BadRequest {
            message: "invalid menu item type",
        })?),
    };
    let onclick = match field(object, "onclick") {
        Some(Value::Int(i)) => Some(CallbackId(u64::try_from(*i).map_err(|_| {
            ApiError::BadRequest {
                message: "invalid callback id",
            }
        })?)),
        Some(_) => {
            return Err(ApiError::BadRequest {
                message: "onclick must be a callback id",
            });
        }
        None => None,
    };
    Ok(MenuProps {
        id: field_str(object, "id")?,
        parent_id: field_str(object, "parentId")?,
        title: field_str(object, "title")?,
        contexts: contexts_of(object)?,
        item_type,
        checked: field_bool(object, "checked")?,
        enabled: field_bool(object, "enabled")?,
        visible: field_bool(object, "visible")?,
        document_url_patterns: string_list(object, "documentUrlPatterns")?,
        target_url_patterns: string_list(object, "targetUrlPatterns")?,
        onclick,
        command: field_str(object, "command")?,
    })
}

/// Handles one validated `contextMenus`/`menus` call.
pub fn dispatch_menus(
    state: &mut MenuRegistry,
    _ctx: &ExtensionContext,
    call: &ValidatedCall,
) -> ApiResponse {
    match dispatch_menus_inner(state, call) {
        Ok(response) => response,
        Err(error) => ApiResponse::Error(error),
    }
}

fn dispatch_menus_inner(
    state: &mut MenuRegistry,
    call: &ValidatedCall,
) -> Result<ApiResponse, ApiError> {
    if call.event().is_some() {
        return Ok(ApiResponse::EventAdded(true));
    }
    let response = match call.member {
        "create" => {
            let object = get_object(&call.args, 0, "createProperties")?;
            let props = props_from(&object)?;
            ApiResponse::Ok(Value::Str(state.create(&props)?))
        }
        "update" => {
            let id = match call.args.first() {
                Some(Value::Str(s)) => s.clone(),
                Some(Value::Int(i)) => i.to_string(),
                _ => {
                    return Err(ApiError::BadRequest {
                        message: "a menu id is required",
                    });
                }
            };
            let object = get_object(&call.args, 1, "updateProperties")?;
            let props = props_from(&object)?;
            state.update(&id, &props)?;
            ApiResponse::Ok(Value::Null)
        }
        "remove" => {
            let id = match call.args.first() {
                Some(Value::Str(s)) => s.clone(),
                Some(Value::Int(i)) => i.to_string(),
                _ => {
                    return Err(ApiError::BadRequest {
                        message: "a menu id is required",
                    });
                }
            };
            state.remove(&id);
            ApiResponse::Ok(Value::Null)
        }
        "removeAll" => {
            state.remove_all();
            ApiResponse::Ok(Value::Null)
        }
        "get" => {
            let id = match call.args.first() {
                Some(Value::Str(s)) => s.clone(),
                Some(Value::Int(i)) => i.to_string(),
                _ => {
                    return Err(ApiError::BadRequest {
                        message: "a menu id is required",
                    });
                }
            };
            match state.get(&id) {
                Some(item) => ApiResponse::Ok(item.to_value()),
                None => ApiResponse::Ok(Value::Null),
            }
        }
        _ => {
            return Err(ApiError::Unsupported {
                namespace: "menus",
                member: call.member,
            });
        }
    };
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::dispatch::InstallType;
    use crate::api::registry::ApiRegistry;
    use crate::api::request::{ApiRequest, validate};
    use crate::id::ExtensionId;
    use crate::manifest::{Manifest, ManifestLimits};

    fn ctx() -> ExtensionContext {
        let id = ExtensionId::parse("abcdefghijklmnopabcdefghijklmnop").unwrap();
        let manifest = Manifest::parse(
            br#"{"manifest_version":3,"name":"T","version":"1","permissions":["contextMenus"]}"#,
            &ManifestLimits::default(),
        )
        .unwrap();
        ExtensionContext::new(id, manifest, InstallType::Normal).unwrap()
    }

    fn registry() -> MenuRegistry {
        MenuRegistry::new(Limits::default())
    }

    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    fn page_context() -> MenuContext {
        MenuContext {
            active: BTreeSet::from([ContextType::Page]),
            document_url: Some(url("https://example.com/page")),
            tab: Some(1),
            ..MenuContext::default()
        }
    }

    fn props(id: &str, title: &str) -> MenuProps {
        MenuProps {
            id: Some(id.to_owned()),
            title: Some(title.to_owned()),
            ..MenuProps::default()
        }
    }

    #[test]
    fn create_generates_an_id_when_absent() {
        let mut r = registry();
        let id = r
            .create(&MenuProps {
                title: Some("X".into()),
                ..MenuProps::default()
            })
            .unwrap();
        assert_eq!(id, "mercury-1");
        let second = r
            .create(&MenuProps {
                title: Some("Y".into()),
                ..MenuProps::default()
            })
            .unwrap();
        assert_eq!(second, "mercury-2");
    }

    #[test]
    fn a_duplicate_id_is_refused() {
        let mut r = registry();
        r.create(&props("a", "A")).unwrap();
        assert!(matches!(
            r.create(&props("a", "B")),
            Err(ApiError::AlreadyExists { .. })
        ));
    }

    #[test]
    fn a_child_of_a_missing_parent_is_refused() {
        let mut r = registry();
        let mut p = props("child", "C");
        p.parent_id = Some("nope".into());
        assert!(matches!(r.create(&p), Err(ApiError::NotFound { .. })));
    }

    #[test]
    fn a_title_is_required_unless_it_is_a_separator() {
        let mut r = registry();
        assert!(
            r.create(&MenuProps {
                id: Some("a".into()),
                ..MenuProps::default()
            })
            .is_err()
        );
        let mut sep = MenuProps {
            id: Some("s".into()),
            item_type: Some(ItemType::Separator),
            ..MenuProps::default()
        };
        assert!(r.create(&sep).is_err());
        r.create(&props("parent", "P")).unwrap();
        sep.parent_id = Some("parent".into());
        assert!(r.create(&sep).is_ok());
    }

    #[test]
    fn the_menu_cap_and_depth_are_enforced() {
        let mut r = registry();
        r.limits.max_menus = 1;
        r.create(&props("a", "A")).unwrap();
        assert!(matches!(
            r.create(&props("b", "B")),
            Err(ApiError::TooMany { .. })
        ));

        let mut r = registry();
        r.limits.max_menu_depth = 2;
        r.create(&props("a", "A")).unwrap();
        let mut b = props("b", "B");
        b.parent_id = Some("a".into());
        r.create(&b).unwrap();
        let mut c = props("c", "C");
        c.parent_id = Some("b".into());
        assert!(matches!(r.create(&c), Err(ApiError::TooMany { .. })));
    }

    #[test]
    fn update_changes_the_fields_it_is_given() {
        let mut r = registry();
        r.create(&props("a", "A")).unwrap();
        r.update(
            "a",
            &MenuProps {
                title: Some("B".into()),
                enabled: Some(false),
                ..MenuProps::default()
            },
        )
        .unwrap();
        let item = r.get("a").unwrap();
        assert_eq!(item.title, "B");
        assert!(!item.enabled);
        assert!(matches!(
            r.update("nope", &MenuProps::default()),
            Err(ApiError::NotFound { .. })
        ));
    }

    #[test]
    fn remove_takes_the_subtree() {
        let mut r = registry();
        r.create(&props("a", "A")).unwrap();
        let mut b = props("b", "B");
        b.parent_id = Some("a".into());
        r.create(&b).unwrap();
        let mut c = props("c", "C");
        c.parent_id = Some("b".into());
        r.create(&c).unwrap();
        assert_eq!(r.remove("b"), 2);
        assert!(r.get("a").is_some());
        assert!(r.get("c").is_none());
        assert_eq!(r.remove("nope"), 0);
        assert_eq!(r.remove_all(), 1);
        assert!(r.items().is_empty());
    }

    #[test]
    fn items_are_in_creation_order_with_parents_first() {
        let mut r = registry();
        r.create(&props("b", "B")).unwrap();
        r.create(&props("a", "A")).unwrap();
        let ids: Vec<&str> = r.items().iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, vec!["b", "a"]);
    }

    #[test]
    fn build_menu_nests_and_filters_by_context() {
        let mut r = registry();
        r.create(&props("a", "A")).unwrap();
        let mut b = props("b", "B");
        b.parent_id = Some("a".into());
        b.contexts = Some(vec![ContextType::Link]);
        r.create(&b).unwrap();
        let page = r.build_menu(&page_context());
        assert_eq!(page.len(), 1);
        assert_eq!(page[0].item.id, "a");
        assert!(page[0].children.is_empty());
        let mut link_context = page_context();
        link_context.active.insert(ContextType::Link);
        let link = r.build_menu(&link_context);
        assert_eq!(link[0].children.len(), 1);
    }

    #[test]
    fn build_menu_filters_by_url_patterns() {
        let mut r = registry();
        let mut a = props("a", "A");
        a.document_url_patterns = Some(vec!["https://example.com/*".into()]);
        r.create(&a).unwrap();
        assert_eq!(r.build_menu(&page_context()).len(), 1);
        let mut other = page_context();
        other.document_url = Some(url("https://other.example/"));
        assert!(r.build_menu(&other).is_empty());
        let mut unknown = page_context();
        unknown.document_url = None;
        assert!(r.build_menu(&unknown).is_empty());
    }

    #[test]
    fn an_invisible_or_disabled_item_cannot_be_clicked() {
        let mut r = registry();
        r.create(&props("a", "A")).unwrap();
        r.update(
            "a",
            &MenuProps {
                enabled: Some(false),
                ..MenuProps::default()
            },
        )
        .unwrap();
        assert!(matches!(
            r.click("a", &page_context()),
            Err(ApiError::InvalidState { .. })
        ));
        r.update(
            "a",
            &MenuProps {
                enabled: Some(true),
                visible: Some(false),
                ..MenuProps::default()
            },
        )
        .unwrap();
        assert!(matches!(
            r.click("a", &page_context()),
            Err(ApiError::InvalidState { .. })
        ));
    }

    #[test]
    fn a_separator_cannot_be_clicked() {
        let mut r = registry();
        r.create(&props("parent", "P")).unwrap();
        let sep = MenuProps {
            id: Some("sep".into()),
            parent_id: Some("parent".into()),
            item_type: Some(ItemType::Separator),
            ..MenuProps::default()
        };
        r.create(&sep).unwrap();
        assert!(matches!(
            r.click("sep", &page_context()),
            Err(ApiError::InvalidState { .. })
        ));
    }

    #[test]
    fn a_checkbox_click_toggles_and_reports() {
        let mut r = registry();
        r.create(&MenuProps {
            id: Some("c".into()),
            title: Some("C".into()),
            item_type: Some(ItemType::Checkbox),
            ..MenuProps::default()
        })
        .unwrap();
        let data = r.click("c", &page_context()).unwrap();
        assert_eq!(data.was_checked, Some(false));
        assert_eq!(data.checked, Some(true));
        assert!(r.get("c").unwrap().checked);
        let data = r.click("c", &page_context()).unwrap();
        assert_eq!(data.checked, Some(false));
    }

    #[test]
    fn a_radio_click_unchecks_its_siblings() {
        let mut r = registry();
        for id in ["one", "two"] {
            r.create(&MenuProps {
                id: Some(id.into()),
                title: Some(id.into()),
                item_type: Some(ItemType::Radio),
                ..MenuProps::default()
            })
            .unwrap();
        }
        r.click("one", &page_context()).unwrap();
        assert!(r.get("one").unwrap().checked);
        r.click("two", &page_context()).unwrap();
        assert!(!r.get("one").unwrap().checked);
        assert!(r.get("two").unwrap().checked);
    }

    #[test]
    fn the_click_info_has_the_context() {
        let mut r = registry();
        r.create(&props("a", "A")).unwrap();
        let mut context = page_context();
        context.active.insert(ContextType::Link);
        context.target_url = Some(url("https://example.com/target"));
        context.selection = Some("words".into());
        context.editable = true;
        let data = r.click("a", &context).unwrap();
        assert_eq!(data.link_url.as_deref(), Some("https://example.com/target"));
        assert_eq!(data.page_url.as_deref(), Some("https://example.com/page"));
        assert_eq!(data.selection_text.as_deref(), Some("words"));
        assert!(data.editable);
        let Value::Object(o) = data.to_value() else {
            panic!("object")
        };
        assert_eq!(o.get("menuItemId"), Some(&Value::Str("a".into())));
        assert_eq!(
            o.get("linkUrl"),
            Some(&Value::Str("https://example.com/target".into()))
        );
        assert_eq!(r.take_clicks().len(), 1);
    }

    #[test]
    fn an_image_target_is_the_source_url() {
        let mut r = registry();
        r.create(&props("a", "A")).unwrap();
        let mut context = page_context();
        context.active.insert(ContextType::Image);
        context.target_url = Some(url("https://example.com/i.png"));
        let data = r.click("a", &context).unwrap();
        assert_eq!(data.src_url.as_deref(), Some("https://example.com/i.png"));
        assert_eq!(data.link_url, None);
    }

    #[test]
    fn the_handlers_reach_the_registry() {
        let mut r = registry();
        let c = ctx();
        let call = |r: &mut MenuRegistry, member: &str, args: Vec<Value>| {
            let request = ApiRequest::call("contextMenus", member, args);
            let validated =
                validate(&ApiRegistry::new(), &request, &Default::default(), |_| true).unwrap();
            dispatch_menus(r, &c, &validated)
        };
        let create = Value::Object(BTreeMap::from([
            ("id".to_owned(), Value::Str("a".into())),
            ("title".to_owned(), Value::Str("A".into())),
        ]));
        assert_eq!(
            call(&mut r, "create", vec![create]),
            ApiResponse::Ok(Value::Str("a".into()))
        );
        assert!(!call(&mut r, "get", vec![Value::Str("a".into())]).is_error());
        let update = Value::Object(BTreeMap::from([(
            "title".to_owned(),
            Value::Str("B".into()),
        )]));
        assert!(!call(&mut r, "update", vec![Value::Str("a".into()), update]).is_error());
        assert!(!call(&mut r, "remove", vec![Value::Str("a".into())]).is_error());
        assert!(!call(&mut r, "removeAll", vec![]).is_error());
    }
}
