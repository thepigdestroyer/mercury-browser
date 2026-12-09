// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors
//! One extension instance end to end: a host over `ExtensionState` dispatching a scripted
//! sequence through the registry, and a deterministic mutation loop that proves no random
//! request can panic the dispatcher.

use std::collections::BTreeMap;

use mercury_extensions::api::dispatch::{
    ApiHost, ApiResponse, ExtensionContext, InstallType, dispatch,
};
use mercury_extensions::api::host::ExtensionState;
use mercury_extensions::api::limits::Limits;
use mercury_extensions::api::registry::{ApiRegistry, ApiVersion};
use mercury_extensions::api::request::{ApiRequest, EventOp, validate};
use mercury_extensions::api::schema::Value;
use mercury_extensions::id::ExtensionId;
use mercury_extensions::manifest::{Manifest, ManifestLimits};
use mercury_extensions::permissions::{Defaults, ExtensionPermissionState};

const ID: &str = "abcdefghijklmnopabcdefghijklmnop";

struct TestHost {
    state: ExtensionState,
    ctx: ExtensionContext,
}

impl ApiHost for TestHost {
    fn extension(&self) -> &ExtensionContext {
        &self.ctx
    }

    fn state(&mut self) -> &mut ExtensionState {
        &mut self.state
    }

    fn now(&self) -> i64 {
        1_000_000
    }

    fn has_permission(&self, permission: &mercury_extensions::permissions::ApiPermission) -> bool {
        self.state.permissions.state.api.contains(permission)
    }
}

fn host() -> TestHost {
    let id = ExtensionId::parse(ID).unwrap();
    let manifest = Manifest::parse(
        br#"{
            "manifest_version": 3,
            "name": "End to end",
            "version": "1.0",
            "permissions": ["storage", "tabs", "alarms", "contextMenus", "declarativeNetRequest", "userScripts"],
            "action": {"default_popup": "popup.html"},
            "options_ui": {"page": "options.html"},
            "side_panel": {"default_path": "side.html"}
        }"#,
        &ManifestLimits::default(),
    )
    .unwrap();
    let ctx = ExtensionContext::new(id, manifest, InstallType::Development).unwrap();
    let permission =
        ExtensionPermissionState::new(ctx.id.clone(), &ctx.manifest, &Defaults::default());
    let state = ExtensionState::new(&ctx, permission, Limits::default(), 1_000_000);
    TestHost { state, ctx }
}

fn object(pairs: &[(&str, Value)]) -> Value {
    Value::Object(
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect(),
    )
}

fn call(host: &mut TestHost, namespace: &str, member: &str, args: Vec<Value>) -> ApiResponse {
    dispatch(
        host,
        &ApiRegistry::new(),
        &ApiRequest::call(namespace, member, args),
    )
}

fn expect_ok(response: ApiResponse) -> Value {
    match response {
        ApiResponse::Ok(value) => value,
        other => panic!("expected Ok, got {other:?}"),
    }
}

#[test]
fn the_scripted_sequence() {
    let mut host = host();

    // storage: set then get.
    expect_ok(call(
        &mut host,
        "storage",
        "local.set",
        vec![object(&[("k", Value::Str("v".into()))])],
    ));
    let ApiResponse::Ok(Value::Object(items)) = call(
        &mut host,
        "storage",
        "local.get",
        vec![Value::Str("k".into())],
    ) else {
        panic!("storage get")
    };
    assert_eq!(items.get("k"), Some(&Value::Str("v".into())));
    assert_eq!(host.state.storage.take_changes().len(), 1);

    // runtime: a message to the extension's own contexts.
    expect_ok(call(
        &mut host,
        "runtime",
        "sendMessage",
        vec![Value::Null, Value::Str("hello".into())],
    ));
    let sent = host.state.runtime.take_outgoing();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].payload, Value::Str("hello".into()));

    // runtime events: add and remove a listener.
    let listener = ApiRequest::event(
        "runtime",
        "onMessage",
        EventOp::AddListener,
        mercury_extensions::api::request::CallbackId(3),
    );
    let validated = validate(
        &ApiRegistry::new(),
        &listener,
        &ApiVersion::new(200, 0),
        |_| true,
    )
    .unwrap();
    assert_eq!(
        mercury_extensions::api::runtime::dispatch_runtime(
            &mut host.state.runtime,
            &host.ctx,
            1_000_000,
            &validated
        ),
        ApiResponse::EventAdded(true)
    );

    // tabs: create, pin, read.
    host.state.tabs.add_window(1);
    host.state.tabs.current_window = Some(1);
    let ApiResponse::Ok(Value::Object(tab)) = call(
        &mut host,
        "tabs",
        "create",
        vec![object(&[(
            "url",
            Value::Str("https://example.com/".into()),
        )])],
    ) else {
        panic!("tabs create")
    };
    let tab_id = match tab.get("id") {
        Some(Value::Int(id)) => *id,
        other => panic!("tab id: {other:?}"),
    };
    let ApiResponse::Ok(Value::Object(tab)) = call(
        &mut host,
        "tabs",
        "update",
        vec![Value::Int(tab_id), object(&[("pinned", Value::Bool(true))])],
    ) else {
        panic!("tabs update")
    };
    assert_eq!(tab.get("pinned"), Some(&Value::Bool(true)));
    host.state
        .tabs
        .navigate(
            tab_id,
            url::Url::parse("https://example.com/").unwrap(),
            Some("Example".into()),
        )
        .unwrap();

    // alarms: create, then tick at the due time.
    expect_ok(call(
        &mut host,
        "alarms",
        "create",
        vec![
            Value::Str("a".into()),
            object(&[("delayInMinutes", Value::Double(1.0))]),
        ],
    ));
    let fired = host.state.alarms.tick(1_000_000 + 60_000);
    assert_eq!(fired.len(), 1);
    assert_eq!(fired[0].name, "a");

    // contextMenus: create, build the tree, click.
    let menu_id = expect_ok(call(
        &mut host,
        "contextMenus",
        "create",
        vec![object(&[
            ("id", Value::Str("item".into())),
            ("title", Value::Str("Do it".into())),
            ("contexts", Value::List(vec![Value::Str("page".into())])),
        ])],
    ));
    assert_eq!(menu_id, Value::Str("item".into()));
    let context = mercury_extensions::api::menus::MenuContext {
        active: std::collections::BTreeSet::from([
            mercury_extensions::api::menus::ContextType::Page,
        ]),
        document_url: Some(url::Url::parse("https://example.com/").unwrap()),
        ..Default::default()
    };
    let tree = host.state.menus.build_menu(&context);
    assert_eq!(tree.len(), 1);
    let click = host.state.menus.click("item", &context).unwrap();
    assert_eq!(click.menu_item_id, "item");

    // action: badge text per tab and globally.
    expect_ok(call(
        &mut host,
        "action",
        "setBadgeText",
        vec![object(&[("text", Value::Str("3".into()))])],
    ));
    expect_ok(call(
        &mut host,
        "action",
        "setBadgeText",
        vec![object(&[
            ("text", Value::Str("T".into())),
            ("tabId", Value::Int(tab_id)),
        ])],
    ));
    let ApiResponse::Ok(Value::Str(text)) = call(
        &mut host,
        "action",
        "getBadgeText",
        vec![object(&[("tabId", Value::Int(tab_id))])],
    ) else {
        panic!("badge")
    };
    assert_eq!(text, "T");

    // views: open a popup, then getContexts sees it.
    let popup_url = host.ctx.popup_page().unwrap();
    host.state
        .runtime
        .views
        .open(
            host.ctx.id.clone(),
            mercury_extensions::api::views::ViewKind::Popup,
            mercury_extensions::api::views::ViewPlacement {
                tab: Some(tab_id),
                window: Some(1),
                incognito: false,
            },
            popup_url,
            1_000_000,
        )
        .unwrap();
    let ApiResponse::Ok(Value::List(contexts)) =
        call(&mut host, "runtime", "getContexts", vec![Value::Null])
    else {
        panic!("contexts")
    };
    assert_eq!(contexts.len(), 1);

    // permissions: contains a required one.
    let contains = object(&[("permissions", Value::List(vec![Value::Str("tabs".into())]))]);
    assert_eq!(
        call(&mut host, "permissions", "contains", vec![contains]),
        ApiResponse::Ok(Value::Bool(true))
    );

    // DNR: a block rule, then evaluate.
    expect_ok(call(
        &mut host,
        "declarativeNetRequest",
        "updateDynamicRules",
        vec![object(&[(
            "addRules",
            Value::List(vec![Value::from(serde_json::json!({
                "id": 1,
                "action": {"type": "block"},
                "condition": {"urlFilter": "ads"}
            }))]),
        )])],
    ));
    let request = mercury_dnr::request::RequestMetadata::new(
        url::Url::parse("https://example.com/ads/x").unwrap(),
        "GET",
        mercury_dnr::request::ResourceType::Script,
    );
    let verdict = host
        .state
        .dnr
        .evaluate(&request, &mercury_dnr::evaluator::FrameState::new());
    assert!(matches!(
        verdict,
        mercury_dnr::verdict::Verdict::Block { .. }
    ));

    // userScripts: allowed, then registered.
    host.state.user_scripts.access =
        mercury_extensions::api::user_scripts::UserScriptsAccess::Allowed;
    expect_ok(call(
        &mut host,
        "userScripts",
        "register",
        vec![Value::List(vec![object(&[
            ("id", Value::Str("s".into())),
            (
                "matches",
                Value::List(vec![Value::Str("https://example.com/*".into())]),
            ),
            ("js", Value::List(vec![Value::Str("1".into())])),
        ])])],
    ));
    assert_eq!(host.state.user_scripts.get_scripts().len(), 1);

    // i18n: a locale, then a message.
    host.state
        .i18n
        .add_locale("en", br#"{"hi": {"message": "Hello $1"}}"#)
        .unwrap();
    host.state.i18n.ui_language = "en".to_owned();
    let ApiResponse::Ok(Value::Str(message)) = call(
        &mut host,
        "i18n",
        "getMessage",
        vec![
            Value::Str("hi".into()),
            Value::List(vec![Value::Str("there".into())]),
        ],
    ) else {
        panic!("i18n")
    };
    assert_eq!(message, "Hello there");
}

// ---- the mutation loop ---------------------------------------------------------------------

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }
}

fn random_value(rng: &mut Rng, depth: usize) -> Value {
    let choice = rng.below(if depth >= 3 { 6 } else { 8 });
    match choice {
        0 => Value::Null,
        1 => Value::Bool(rng.next().is_multiple_of(2)),
        2 => Value::Int(match rng.below(4) {
            0 => i64::MAX,
            1 => i64::MIN,
            2 => -1,
            _ => rng.next() as i64,
        }),
        3 => Value::Double(match rng.below(4) {
            0 => f64::NAN,
            1 => f64::INFINITY,
            2 => -0.0,
            _ => rng.next() as f64 / 7.0,
        }),
        4 => {
            let pieces = [
                "",
                "x",
                "https://example.com/",
                "$1",
                "\u{0}",
                "😀",
                "all_urls",
                "*://*/*",
            ];
            Value::Str(pieces[rng.below(pieces.len())].to_owned())
        }
        5 => Value::List(
            (0..rng.below(4))
                .map(|_| random_value(rng, depth + 1))
                .collect(),
        ),
        6 => {
            let keys = [
                "active",
                "url",
                "id",
                "text",
                "name",
                "permissions",
                "origins",
                "regex",
                "path",
                "tabId",
                "world",
                "matches",
                "js",
                "color",
                "title",
                "",
            ];
            let mut map = BTreeMap::new();
            for _ in 0..rng.below(5) {
                map.insert(
                    keys[rng.below(keys.len())].to_owned(),
                    random_value(rng, depth + 1),
                );
            }
            Value::Object(map)
        }
        _ => Value::from(serde_json::json!({"nested": [1, 2.5, null, "s"]})),
    }
}

#[test]
fn mutated_requests_never_panic() {
    let registry = ApiRegistry::new();
    let version = ApiVersion::new(200, 0);
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    let members: Vec<(&str, &str)> = registry
        .namespaces()
        .iter()
        .flat_map(|ns| {
            ns.functions
                .iter()
                .map(move |f| (ns.name, f.name))
                .chain(ns.events.iter().map(move |e| (ns.name, e.name)))
        })
        .collect();
    assert!(members.len() > 100);
    for _ in 0..10_000 {
        let (namespace, member) = members[rng.below(members.len())];
        let arg_count = rng.below(5);
        let args = (0..arg_count).map(|_| random_value(&mut rng, 0)).collect();
        let request = ApiRequest {
            namespace: namespace.to_owned(),
            member: member.to_owned(),
            args,
            callback: if rng.below(2) == 0 {
                Some(mercury_extensions::api::request::CallbackId(rng.next()))
            } else {
                None
            },
            event_op: if rng.below(2) == 0 {
                Some(match rng.below(3) {
                    0 => EventOp::AddListener,
                    1 => EventOp::RemoveListener,
                    _ => EventOp::HasListener,
                })
            } else {
                None
            },
        };
        // Either a validated call or a typed error; never a panic.
        let _ = validate(&registry, &request, &version, |_| true);
    }
}

#[test]
fn mutated_requests_through_a_host_never_panic() {
    let mut host = host();
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let registry = ApiRegistry::new();
    let namespaces: Vec<&str> = registry.namespaces().iter().map(|n| n.name).collect();
    for _ in 0..2_000 {
        let namespace = namespaces[rng.below(namespaces.len())];
        let Some(ns) = registry.namespace(namespace) else {
            continue;
        };
        let member = if !ns.functions.is_empty() && rng.below(4) != 0 {
            ns.functions[rng.below(ns.functions.len())].name
        } else if !ns.events.is_empty() {
            ns.events[rng.below(ns.events.len())].name
        } else {
            continue;
        };
        let args = (0..rng.below(4))
            .map(|_| random_value(&mut rng, 0))
            .collect();
        let _ = dispatch(
            &mut host,
            &registry,
            &ApiRequest::call(namespace, member, args),
        );
    }
}
