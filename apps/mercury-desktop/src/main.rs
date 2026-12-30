// SPDX-License-Identifier: MPL-2.0
use std::cell::{Cell, RefCell};
use std::error::Error;
use std::process::ExitCode;
use std::rc::Rc;

use callbacks::connect_ui_callbacks;
use cli::{CliOutcome, LaunchOptions, parse_arguments, reject_non_utf8_paths};
use engine::connect_servo_runtime;
use keyboard::connect_native_keyboard_input;
use mercury_ui::MainWindow;
use profile::{ActiveProfile, EXIT_PROFILE_IN_USE, ProfileInUse};
use screenshot::{ScreenshotResult, start_screenshot};
use slint::{BackendSelector, ComponentHandle, LogicalSize};
use talaria_core::{BrowserController, TabActivation};
use talaria_servo::{RuntimeOptions, record_browser_process_id, run_content_process_if_requested};
use ui_sync::sync_ui;

mod about;
mod accessibility; // a11y-1: the shown tab's page, read by assistive technology
#[allow(dead_code)]
mod autofill;
mod automated_render; // orbit-view
#[allow(dead_code)]
mod backup;
#[allow(dead_code)]
mod boosts;
#[allow(dead_code)]
mod breach_check;
// activation (tabs lane)
mod activation;
mod bookmarks;
mod callback_scope;
mod callbacks;
#[allow(dead_code)]
mod capture;
mod cli;
mod clipboard;
// devtools: the JavaScript console window
mod console;
mod containers;
// controls
mod controls;
mod crash_handler;
mod crash_report;
mod ctrl_tab;
mod default_browser; // input-hooks
// devtools: remote debugging's prompt and server notice
mod devtools;
#[cfg(target_os = "macos")]
mod dock_icon; // themes: the Dock icon follows the theme
mod downloads; // downloads-ui lane
mod energy; // energy-1
mod engine;
mod extensions;
mod features_ui;
mod filter_lists; // blocklists
mod find;
mod first_run;
mod focus_regions; // input-hooks
mod geolocation;
mod history_ui;
mod hook_chain; // input-hooks
mod ime; // txt-1: the IME composition state machine
mod omnibox_plus; // the address bar's smart rows, keys and recent searches
// hub-ring: installed by layout-switch (brief D7)
#[allow(dead_code)]
mod hub_ring;
mod import_ui; // import-ui lane
mod input_hooks; // input-hooks
mod keyboard;
mod keyutils;
mod layout_switch; // layout-switch
mod link_cleaning; // url-clean: cleaned links from "Copy clean link" and from other apps
#[cfg(target_os = "macos")]
mod macos_app_delegate;
#[cfg(target_os = "macos")]
mod macos_terminate;
#[cfg(target_os = "macos")]
mod macos_text_input; // txt-1: replacement ranges, emoji and dictation through winit's view
#[cfg(target_os = "macos")]
mod media_buffers;
mod option_hook; // input-hooks
mod option_keys; // key-switcher
mod secure_input; // txt-1: no input method and secure event input in password fields
// media-capture
mod media_capture;
#[cfg(target_os = "macos")]
mod media_isolation;
mod media_session;
mod menus;
mod nav; // nav-basics
mod notifications;
// openurl
mod openurl;
mod orbit; // orbit-view
#[allow(dead_code)]
mod page_extras;
mod page_info; // site-data: the Page Info window
mod page_requests; // dialogs
mod panic_hook;
mod passkeys;
#[allow(dead_code)]
mod phishing;
// private-windows
mod private;
// tabs opened and closed by pages
mod page_tabs;
mod pdf; // pdf-viewer lane
// passwords-ui
mod passwords;
mod platform; // macos-1
#[cfg(target_os = "macos")]
mod platform_macos;
mod post_run;
mod power; // energy-1
mod profile;
mod profile_data;
#[allow(dead_code)]
mod profiles;
// protections-ui: the shield panel, the per-site exceptions and the Settings Privacy block.
mod protections;
// print: the Print window, the full-page capture and the print panel
mod print;
mod quit;
#[allow(dead_code)]
mod reading;
mod rendering;
mod rich_pasteboard; // txt-2: the rich half of the system clipboard
mod screen_metrics;
mod screenshot;
#[allow(dead_code)]
mod search_suggestions;
mod session;
mod settings;
mod shortcuts;
mod shutdown;
mod split_view;
mod spotlight;
mod swipe; // gestures: the trackpad swipe recogniser's desktop side
// tabs
mod tab_close;
// tabs
mod signals;
mod site_data; // site-data: forget-on-close rules
mod site_images; // sh-pages
// site-settings-ui
mod site_settings;
// site-security
mod site_security;
#[cfg(target_os = "macos")]
mod system_proxy;
mod tab_snapshots; // tab-snapshots lane
mod tab_strip; // tabs-plus
mod tab_strip_groups; // layout-switch: the Classic strip's group labels
mod tab_switch_frame;
mod toolbar_customise;
#[allow(dead_code)]
mod translate;
mod ui_sync;
mod updates;
mod view_source; // sh-pages
mod web_apps;
#[allow(dead_code)]
mod webauthn_bridge;
mod workspaces;

fn main() -> Result<ExitCode, Box<dyn Error>> {
    // (1) Before the content-process branch, so that content processes report their crashes
    // too. These only install handlers; no thread starts.
    crash_handler::install();
    std::panic::set_hook(Box::new(panic_hook::panic_hook));
    // pdf-viewer: `--pdf-worker` makes this process the PDF helper (PDFium, one document)
    if mercury_pdfium::run_worker_if_requested() {
        return Ok(ExitCode::SUCCESS);
    }

    // (2) Media: keep the bundled GStreamer away from the user's own plugins and registry.
    // Before any thread starts; content processes are this executable and inherit it.
    #[cfg(target_os = "macos")]
    media_isolation::isolate_gstreamer_from_user_environment();

    if run_content_process_if_requested()? {
        return Ok(ExitCode::SUCCESS);
    }
    // With the early environment changes: before any thread exists, and only in the browser.
    record_browser_process_id();
    // site-security: before any thread, like the line above
    talaria_servo::record_error_page_secret(mercury_site_security::is_automated_run(
        std::env::args_os().map(|argument| argument.to_string_lossy().into_owned()),
    ));

    // (5) Media: GLib's user directories, where GStreamer writes its download buffers (copies of
    // the media being played), point into a private directory of this run under Mercury's cache;
    // content processes inherit them. Removed when this run ends (by `post_run::finish`, or
    // when dropped on an early return), and leftovers of killed runs at the next start. Before
    // any thread starts.
    #[cfg(target_os = "macos")]
    let media_buffers = media_buffers::keep_media_buffers_private();

    let arguments = std::env::args_os().skip(1).collect::<Vec<_>>();
    let parsed = reject_non_utf8_paths(&arguments).unwrap_or_else(|| {
        parse_arguments(
            arguments
                .iter()
                .map(|argument| argument.to_string_lossy().into_owned()),
        )
    });
    let options = match parsed {
        CliOutcome::Run(options) => *options,
        CliOutcome::PrintAndExit { text, code } => {
            if code == 0 {
                println!("{text}");
            } else {
                eprintln!("{text}");
            }
            return Ok(ExitCode::from(u8::try_from(code).unwrap_or(1)));
        }
    };

    // media-capture: `--fake-media-devices`; refused unless no plugin beside this executable can
    // open a real camera or microphone. Sets the content processes' environment, so before
    // any thread starts.
    #[cfg(target_os = "macos")]
    if let Err(message) = media_capture::select_fake_media_devices(options.fake_media_devices) {
        eprintln!("mercury-browser: {message}");
        return Ok(ExitCode::from(2));
    }
    #[cfg(not(target_os = "macos"))]
    if options.fake_media_devices {
        eprintln!("mercury-browser: --fake-media-devices is available on macOS only");
        return Ok(ExitCode::from(2));
    }
    // media-capture: only an interactive run asks macOS whether Mercury may use the devices.
    media_capture::set_system_access_source(if options.fake_system_denies_capture {
        media_capture::SystemAccessSource::SimulateDenied
    } else if options.is_automated() {
        media_capture::SystemAccessSource::AssumeAllowed
    } else {
        media_capture::SystemAccessSource::Query
    });

    // private-windows: the mode before anything reads it (the look, the history rule).
    private::start(options.private);

    use_automatic_gpu_selection();
    // Dropped last, after the engine has saved its data: a temporary profile is deleted then.
    let profile = match profile::open_profile(
        options.profile_dir.as_deref(),
        options.uses_temporary_profile(),
        &profile::TemporaryProfileArea::for_this_run(),
    ) {
        Ok(profile) => profile,
        Err(ProfileInUse { root }) => {
            // openurl: the running browser opens this launch's addresses.
            if openurl::hand_over_to_running_browser(&root, &options.urls) {
                return Ok(ExitCode::SUCCESS);
            }
            eprintln!(
                "mercury-browser: the profile at {} is in use by another Mercury Browser; \
                 close it or choose another --profile-dir",
                root.display()
            );
            return Ok(ExitCode::from(EXIT_PROFILE_IN_USE));
        }
    };
    // From here on a terminate, interrupt or hang-up signal quits in order.
    signals::install();
    // private-windows: the user's preferences in this private run's temporary profile, never
    // written back (the data itself stays in that profile and is deleted with it).
    private::seed_settings(&profile);
    // ML04: from here on a crash or panic leaves a report in the profile (the hooks were
    // installed before the profile was known; content processes have none and only print).
    if !options.private
        && let Some(paths) = &profile.paths
    {
        crash_report::set_profile_root(&paths.root);
    }
    // ML04: a panic that unwinds out of this guard ends the run, so only then is its report
    // kept; one caught below (Mercury catches some on purpose) leaves none.
    let _panic_report = crash_report::PanicReportGuard::new(crash_report::reports().cloned());
    // settings-ui: loaded under the profile's lock; GPU canvas and experimental features apply now.
    let settings =
        settings::SettingsHandle::start(profile.paths.as_ref().map(|p| p.root.as_path()));
    // protections-ui: the old privacy switches become the protection settings, once, before
    // the engine reads GPC.
    protections::migrate_legacy(&settings);
    let options = settings::launch_options(options, &settings);
    // passwords-ui: the login keychain only for a normal run of the default profile.
    passwords::start(
        options.is_automated(),
        options.profile_dir.is_none() && !options.private,
    );
    select_hardware_accelerated_backend(&options)?;
    #[cfg(target_os = "macos")]
    macos_terminate::end_the_run_in_order_on_terminate_requests();
    // openurl: links and files from other apps, from here on; queued until the window exists.
    openurl::receive_from_other_apps(options.is_automated());
    // macos-1: Services and the Dock menu, on the same delegate.
    platform::install(options.is_automated());

    let window = MainWindow::new()?;
    if let Some((width, height)) = options.window_size {
        window
            .window()
            .set_size(LogicalSize::new(width as f32, height as f32));
    }
    let controller = Rc::new(RefCell::new(BrowserController::default()));
    // settings-ui: search engine, zoom and colour scheme before any address is resolved.
    settings::prepare_controller(&settings, &mut controller.borrow_mut(), &options.urls);
    open_start_up_tabs(
        &mut controller.borrow_mut(),
        &settings::start_up_addresses(&settings.settings(), &options.urls),
    );
    profile_data::start(&profile, &mut controller.borrow_mut()); // history lane
    // site-settings: the per-site rules answer permission prompts from here on.
    let site_settings = site_settings::start(&settings.settings());
    controller
        .borrow_mut()
        .set_permission_decisions(Box::new(site_settings.decisions()));
    // sh-pages: the sites whose images are off, read once from the profile, before any page loads
    if let Some(paths) = &profile.paths {
        site_images::init(&paths.root);
    }
    import_ui::configure(
        options.is_automated(),
        options.import_from.as_deref(),
        profile.paths.as_ref().map(|paths| paths.root.clone()),
        options.profile_dir.is_none() && !options.is_automated() && !options.private,
    ); // import-ui lane
    // print: where the temporary PDFs go, and the paper default of the locale (A4 without one).
    print::configure(
        profile.paths.as_ref().map(|paths| paths.root.clone()),
        &std::env::var("LANG").unwrap_or_default(),
    );
    // session: begin the run, restore the saved tabs if asked to, and start saving
    let session_timer = session::start(
        &window,
        &controller,
        &profile,
        &settings,
        options.window_size.is_some(),
    );
    // ML08: the first-run sheet, if this profile has not answered it yet, over the window.
    first_run::start(
        &window,
        profile.paths.as_ref().map(|paths| paths.root.as_path()),
        options.is_automated(),
        profile.is_new_profile() && !options.private,
    );
    let web_view_focused = Rc::new(Cell::new(false));
    // clipboard: automated runs never touch the system clipboard
    clipboard::configure(options.is_automated());

    connect_servo_runtime(
        &window,
        Rc::clone(&controller),
        Rc::clone(&web_view_focused),
        // settings-ui: blocking and what to clear are known before the engine starts.
        settings::with_privacy(
            with_system_proxy(runtime_options(&options, &profile)),
            &settings,
        ),
        // energy-1: Low Power Mode is read from the system only in interactive launches.
        power::power_source(media_session::uses_system_services(&options)),
    )?;
    accessibility::install(&window); // a11y-1: the page's tree hangs from the "Page content" node
    // sh-pages: the engine learns which sites have their images off, before any page is created
    if !engine::with_runtime(site_images::attach_engine) {
        log::warn!("the engine was not reachable: images stay on for every site");
    }
    // blocklists: builds the content blocker's engine off the UI thread and updates the lists.
    filter_lists::start(&options, &profile, &settings);
    // protections-ui: the exceptions and the tally from the profile, and the engine's handle.
    protections::start(&window, &settings, &controller);
    // settings-ui
    settings::connect(&settings, &window, &controller);
    // protections-ui: the shield's callbacks and the protection settings' subscription.
    protections::connect(&window, &settings, &controller);
    // openurl
    openurl::attach(&window, Rc::clone(&controller), options.is_automated());
    // macos-1: share, Look Up, the Dock menu, the login item.
    platform::attach(&window, Rc::clone(&controller), options.is_automated());
    let handoff = openurl::listen_for_second_launches(&profile);
    sync_ui(&window, &controller.borrow());
    connect_ui_callbacks(
        &window,
        Rc::clone(&controller),
        Rc::clone(&web_view_focused),
    );
    history_ui::connect(&window, Rc::clone(&controller), options.is_automated()); // history lane
    omnibox_plus::connect(&window); // omnibox-plus: focus change and the recent-search delete
    passwords::connect_main_window(&window); // passwords-ui: a sign-in that could not be saved
    // tabs: the "Pop-up blocked" indicator
    page_tabs::connect_pop_up_indicator(&window, &controller);
    // tabs: MERCURY_ALLOW_POP_UPS only counts in automated runs
    page_tabs::configure_pop_up_blocking(options.is_automated(), {
        let settings = Rc::downgrade(&settings);
        move || {
            settings
                .upgrade()
                .is_none_or(|settings| settings.block_popups())
        }
    });
    // menus lane: the macOS menu bar and the browser menu.
    menus::connect(
        &window,
        Rc::clone(&controller),
        Rc::clone(&web_view_focused),
    );
    connect_native_keyboard_input(
        &window,
        Rc::clone(&controller),
        Rc::clone(&web_view_focused),
        &settings, // input-hooks
    );
    #[cfg(feature = "diagnostics")]
    if options.import_from.is_some() {
        import_ui::run_diagnostic_import(options.import_snapshot.clone()); // import-ui lane
    }
    // controls
    controls::connect_controls(&window, Rc::clone(&controller));
    // media-capture
    media_capture::connect_capture_callbacks(
        &window,
        Rc::clone(&controller),
        options.answer_permission_prompts,
    );
    tab_strip::connect(&window, Rc::clone(&controller)); // tabs-plus
    // layout-switch: the plan, the dock and the dial; the module keeps its state for the run.
    layout_switch::connect(
        &window,
        Rc::clone(&controller),
        &settings,
        &options,
        Rc::clone(&web_view_focused),
    );
    // layout-switch: Orbit's glue and the input-hooks seams (slice B)
    layout_switch::orbit_glue::connect(&window, Rc::clone(&controller), &settings);
    quit::quit_when_the_window_is_closed(&window);
    // nav-basics
    nav::install(&nav::Context {
        window: &window,
        controller: &controller,
        settings: &settings,
        automated: options.is_automated(),
    });
    bookmarks::connect(&window, Rc::clone(&controller), &settings); // bookmarks lane
    // media-session lane: system Now Playing and power assertions only in interactive launches.
    media_session::install(
        &window,
        Rc::clone(&controller),
        media_session::uses_system_services(&options),
        Rc::clone(&settings),
    );
    // pdf-viewer lane: PDFs open in the viewer; registers it with the downloads hand-off below.
    pdf::install(
        &window,
        Rc::clone(&controller),
        Rc::clone(&web_view_focused),
        pdf::Options {
            automated: options.is_automated(),
            diagnostics: options.pdf.clone(),
        },
    );
    downloads::start(
        &window,
        Rc::clone(&controller),
        web_view_focused,
        downloads::DownloadOptions {
            folder: options.download_dir.clone(),
            url: options.download_url.clone(),
            offer_answer: options.download_offer_answer,
            automated: options.is_automated(),
            profile_root: profile.paths.as_ref().map(|paths| paths.root.clone()),
        },
    ); // downloads-ui lane

    // find
    find::connect_find_bar(&window, Rc::clone(&controller));

    // Browser features wired into Mercury Tools and runtime hooks
    {
        let profile_root = profile.paths.as_ref().map(|paths| paths.root.as_path());
        let profiles_parent = profile_root.and_then(|root| root.parent());
        let current_exe = std::env::current_exe().ok();
        containers::install(profile_root);
        workspaces::install(profile_root);
        toolbar_customise::install(profile_root);
        reading::install(profile_root);
        boosts::install(profile_root);
        page_extras::install(profile_root);
        autofill::install(profile_root, options.private);
        profiles::install(profiles_parent);
        web_apps::install(
            profile_root.map(|root| root.join("web-apps")).as_deref(),
            current_exe.as_deref(),
        );
        passkeys::install(options.is_automated(), options.private);
        extensions::install(profile_root, options.private);
        notifications::install(options.is_automated(), options.private);
        phishing::install(profile_root, options.is_automated(), options.private);
        search_suggestions::install(profile_root, options.is_automated(), options.private);
        translate::install(profile_root);
        spotlight::install(!options.private, options.is_automated(), options.private);
        if !options.is_automated() && !options.private {
            spotlight::install_handoff_delegate();
        }
        features_ui::install(
            Rc::clone(&controller),
            profile.paths.as_ref().map(|paths| paths.root.clone()),
        );
    }

    let mut timers = Vec::new();
    timers.extend(session_timer); // session
    timers.extend(automated_render::start(&window, options.is_automated())); // orbit-view
    // find: the `--find` diagnostic's timer stops with the others, before the engine shuts down.
    #[cfg(feature = "diagnostics")]
    timers.extend(options.find.map(|diagnostic| {
        find::start_find_diagnostic(&window, Rc::clone(&controller), diagnostic)
    }));
    let screenshot_result = options.screenshot.map(|screenshot| {
        let result = Rc::new(Cell::new(ScreenshotResult::Pending));
        timers.push(start_screenshot(
            &window,
            controller,
            screenshot,
            Rc::clone(&result),
        ));
        result
    });
    timers.extend(
        options
            .exit_request
            .map(|request| quit::start_exit_request(&window, request)),
    );

    // Not `window.run()`, which hides the window as soon as the loop ends: on Wayland hiding
    // destroys the window and tears rendering down while the engine still runs.
    // `shut_down_engine` hides the window once it has taken the engine's state.
    let shown = window.show();
    // txt-1: patches winit's view once the event loop has created it; `MERCURY_NATIVE_TEXT_INPUT=0`
    // turns it off.
    #[cfg(target_os = "macos")]
    macos_text_input::install();
    post_run::prepare(post_run::RunEnd {
        window,
        timers,
        screenshot_result,
        profile,
        #[cfg(target_os = "macos")]
        media_buffers,
        settings,
    });
    let run_result = shown.and_then(|()| slint::run_event_loop());
    // openurl: no more second launches; the socket goes now (a quit signal ends the process
    // without running destructors).
    drop(handoff);

    // If the session ended (macOS log-out), the terminate handler has already ended the run
    // and AppKit exits; otherwise this ends it.
    let exit_code = post_run::finish(run_result.is_err()).unwrap_or(0);
    if let Some(signal) = signals::received() {
        // Ended by a quit signal: now that the run has ended, end the way that signal would
        // have, so the parent sees it.
        signals::end_by(signal);
    }

    run_result?;
    Ok(ExitCode::from(exit_code))
}

/// Engine settings for this run: the launch options, and the profile's Servo and HTTP cache
/// directories.
fn runtime_options(options: &LaunchOptions, profile: &ActiveProfile) -> RuntimeOptions {
    RuntimeOptions {
        gpu_canvas: options.gpu_canvas,
        config_dir: profile.servo_config_dir(),
        experimental_web_features: options.experimental_web_features,
        sandbox: options.sandbox,
        // geolocation: the system's in normal runs; off or MERCURY_FAKE_GEOLOCATION when automated
        geolocation: geolocation::setup_for_this_run(options.is_automated()),
        http_disk_cache_dir: profile.http_cache_dir(),
        // page-1: the screen wake lock's OS side (only an interactive macOS launch has one).
        display_awake: media_session::display_awake(media_session::uses_system_services(options)),
        // clipboard: refuse script clipboard reads while a password secret is on the pasteboard.
        sensitive_pasteboard_active: Some(talaria_servo::SensitivePasteboardGuard::new(
            passwords::sensitive_pasteboard_active(),
        )),
        // settings-ui: filled in by `settings::with_privacy`.
        ..RuntimeOptions::default()
    }
}

/// Adds the system's proxy settings (macOS). Elsewhere Servo reads the proxy environment
/// variables itself, which also win on macOS. The same choice is recorded for the other HTTP
/// clients (`mercury_proxy::install`), so a download or a PDF re-fetch never goes out directly
/// when the page's own request goes through a proxy.
fn with_system_proxy(runtime_options: RuntimeOptions) -> RuntimeOptions {
    #[cfg(target_os = "macos")]
    let system_proxy = system_proxy::read_system_proxy();
    #[cfg(not(target_os = "macos"))]
    let system_proxy = None;
    mercury_proxy::install(system_proxy.as_ref());
    RuntimeOptions {
        system_proxy,
        ..runtime_options
    }
}

/// The first resolvable address becomes the initial URL of the first tab; each further one
/// opens a background tab. Addresses that do not resolve are reported and skipped.
fn open_start_up_tabs(controller: &mut BrowserController, addresses: &[String]) {
    let first_tab_id = controller.active_tab_id();
    let mut first_tab_has_address = false;

    for address in addresses {
        let result = if first_tab_has_address {
            controller
                .open_tab_with(Some(address), TabActivation::Background)
                .map(|_| true)
        } else {
            controller.set_initial_address(first_tab_id, address)
        };

        match result {
            Ok(true) => first_tab_has_address = true,
            Ok(false) => {
                eprintln!("mercury-browser: skipping '{address}': the tab is already open")
            }
            Err(error) => eprintln!("mercury-browser: skipping '{address}': {error}"),
        }
    }
}

fn use_automatic_gpu_selection() {
    #[cfg(target_os = "linux")]
    {
        // DRI_PRIME is a manual Mesa device override. Inheriting a stale value
        // such as `1` on a single-GPU machine causes every GL context to try a
        // nonexistent second device before falling back to the default GPU.
        //
        // SAFETY: This runs in main before Slint, Servo, or GStreamer can create worker
        // threads or read the process environment. The work done before it (installing the
        // crash handler and panic hook, the content-process check, parsing the command line)
        // starts no threads and does not read DRI_PRIME.
        unsafe {
            std::env::remove_var("DRI_PRIME");
        }
    }
}

fn select_hardware_accelerated_backend(
    options: &LaunchOptions,
) -> Result<(), slint::platform::PlatformError> {
    let in_background = options.is_automated();
    #[cfg(target_os = "linux")]
    let settings = {
        let mut settings = slint::wgpu_29::WGPUSettings::default();
        // Linux texture sharing uses Vulkan external memory. Requiring Vulkan here keeps
        // Slint and Servo on one physical GPU and makes the transfer deterministic.
        settings.backends = slint::wgpu_29::wgpu::Backends::VULKAN;
        settings
    };
    #[cfg(not(target_os = "linux"))]
    let settings = slint::wgpu_29::WGPUSettings::default();

    let selector = BackendSelector::new()
        .backend_name("winit".to_owned())
        .require_wgpu_29(slint::wgpu_29::WGPUConfiguration::Automatic(settings));

    if in_background {
        background_window(selector).select()
    } else {
        // layout-switch: the traffic lights inside the first chrome row (macOS, interactive, the
        // interface live and no MERCURY_NATIVE_TITLEBAR).
        let integrated = layout_switch::interface_live(options)
            && layout_switch::integrated_title_bar(
                layout_switch::platform(),
                options.is_automated(),
                layout_switch::native_title_bar_from_env(),
            );
        // The hook runs for every window. Only the browser window, which is the first, leaves room
        // for the traffic lights; Settings and the others keep the system's title bar, which is
        // see-through unless the window is opaque.
        let integrated = std::cell::Cell::new(integrated);
        selector
            .with_winit_window_attributes_hook(move |attributes| {
                let integrated = integrated.take();
                let attributes = if cfg!(target_os = "macos") && !integrated {
                    attributes.with_transparent(false)
                } else {
                    attributes
                };
                layout_switch::apply_title_bar_attributes(attributes, integrated)
            })
            .select()
    }
}

/// Keeps a screenshot run from taking keyboard focus or activating the application, so that
/// it does not disturb whoever is using the machine.
fn background_window(selector: BackendSelector) -> BackendSelector {
    let selector =
        selector.with_winit_window_attributes_hook(|attributes| attributes.with_active(false));

    #[cfg(target_os = "macos")]
    let selector = {
        use slint::winit_030::winit::event_loop::EventLoop;
        use slint::winit_030::winit::platform::macos::{
            ActivationPolicy, EventLoopBuilderExtMacOS,
        };

        let mut event_loop_builder = EventLoop::with_user_event();
        event_loop_builder
            .with_activation_policy(ActivationPolicy::Accessory)
            .with_activate_ignoring_other_apps(false);
        selector.with_winit_event_loop_builder(event_loop_builder)
    };

    selector
}

#[cfg(test)]
mod tests {
    use talaria_core::LoadState;

    use super::*;

    #[test]
    fn start_up_addresses_fill_the_first_tab_then_open_background_tabs() {
        let mut controller = BrowserController::default();
        let first_tab_id = controller.active_tab_id();

        open_start_up_tabs(
            &mut controller,
            &[
                "ftp://skipped".to_owned(),
                "a.test".to_owned(),
                "b.test".to_owned(),
            ],
        );

        assert_eq!(controller.active_tab_id(), first_tab_id);
        let tabs = controller
            .tabs()
            .map(|tab| {
                (
                    tab.state().url().to_owned(),
                    tab.state().load_state().clone(),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            tabs,
            vec![
                ("https://a.test/".to_owned(), LoadState::Loading),
                ("https://b.test/".to_owned(), LoadState::Loading),
            ]
        );
        let initial_urls = controller
            .tabs()
            .map(|tab| tab.id())
            .collect::<Vec<_>>()
            .into_iter()
            .map(|tab_id| controller.take_initial_url(tab_id))
            .collect::<Vec<_>>();
        assert_eq!(
            initial_urls,
            vec![
                Some("https://a.test/".to_owned()),
                Some("https://b.test/".to_owned()),
            ]
        );
    }

    #[test]
    fn the_engine_keeps_its_data_in_the_opened_profile() {
        let root = std::env::temp_dir().join(format!(
            "mercury-runtime-options-test-{}",
            std::process::id()
        ));
        let area = profile::TemporaryProfileArea {
            directory: root.join("area"),
            ..profile::TemporaryProfileArea::for_this_run()
        };
        let profile =
            profile::open_profile(Some(&root), false, &area).expect("the profile is free");
        let options = LaunchOptions {
            gpu_canvas: false,
            experimental_web_features: false,
            ..LaunchOptions::default()
        };

        let runtime_options = runtime_options(&options, &profile);
        drop(profile);
        let _ = std::fs::remove_dir_all(&root);

        // page-1: the display wake lock exists for a launch that uses the system services
        // (interactive, macOS), and the handle is compared by presence (two handles are two
        // different trait objects).
        assert_eq!(
            runtime_options.display_awake.is_some(),
            media_session::uses_system_services(&options) && cfg!(target_os = "macos")
        );
        assert!(runtime_options.sensitive_pasteboard_active.is_some());
        assert_eq!(
            RuntimeOptions {
                display_awake: None,
                sensitive_pasteboard_active: None,
                ..runtime_options
            },
            RuntimeOptions {
                gpu_canvas: false,
                config_dir: Some(root.join("servo")),
                experimental_web_features: false,
                http_disk_cache_dir: Some(root.join("http-cache")),
                geolocation: if talaria_core::GEOLOCATION_OFFERED {
                    talaria_servo::GeolocationSetup::System
                } else {
                    talaria_servo::GeolocationSetup::Off
                },
                ..RuntimeOptions::default()
            }
        );
    }

    #[test]
    fn no_start_up_addresses_leave_a_single_blank_tab() {
        let mut controller = BrowserController::default();
        let tab_id = controller.active_tab_id();

        open_start_up_tabs(&mut controller, &[]);

        assert_eq!(controller.tabs().len(), 1);
        assert_eq!(controller.take_initial_url(tab_id), None);
    }
}
