---
title: User Guide
description: Install Mercury Browser, browse with it, play media, and understand what the preview does and does not do yet.
---

# User Guide

Mercury Browser is a desktop web browser for macOS on Apple Silicon. Servo renders the pages; Mercury provides the window, tabs, address bar, menus, settings and dialogs around them. It is a preview: many everyday features work, some are not there yet, and a few depend on things Servo does not do yet.

## Start here

1. [Install Mercury](installation.md).
2. [Start browsing](getting-started.md): the address bar, search engines, tabs and settings.
3. Learn the [shortcuts and menus](browsing.md).
4. Read what Mercury [blocks, stores and asks](privacy-and-security.md).
5. If a page or a video doesn't work, see [Media playback](media.md) and [Troubleshooting](troubleshooting.md).

## Platforms

| Platform | Status |
| --- | --- |
| macOS 13 or later on Apple Silicon (M1 or later) | The platform Mercury is built for. Media libraries are bundled with the app. |
| Linux x86-64 | Builds from source and is tested in CI. It gets less attention than macOS, and some parts are macOS only, such as the menu bar and the native file panel. |
| Windows | Not built at the moment. |
| Intel Macs | Build and run from source, in the same way as on Apple Silicon. The disk image and the app bundle are Apple Silicon only. |

## What is ready and what isn't

On the `master` branch today:

- tabs, pages that open tabs, pop-up blocking (pop-ups need a click in the page), and pages closing their own tab;
- the address bar with seven built-in search engines and keywords such as `@wikipedia`;
- a settings window for search, appearance (Light, Dark, System), the layout, the tab groups' letters, the home page and clearing data when Mercury quits;
- page dialogs, permission prompts and HTTP sign-in;
- drop-down lists, a colour picker, the macOS file panel and a right-click menu;
- the macOS menu bar and the About window;
- an orderly quit from the window, ⌘Q, the Dock, log-out or a terminal signal;
- audio and video through GStreamer 1.28, bundled with the app;
- ad and tracker blocking at the network level, with filter lists updated in the background;
- your system's proxy settings and an HTTP disk cache;
- session restore and reopening closed tabs, and pinned tabs, tab search and dragging tabs into order;
- a PDF viewer in the tab ([PDF viewer](pdf-viewer.md)): scroll, zoom, find and copy text, with no forms or annotations, and no screen-reader access to the text of the pages;
- printing and saving a page as a PDF ([Printing](printing.md)), and full-page screenshots;
- the history window and address-bar suggestions, bookmarks, importing from other browsers, the downloads list, find in page, and opening links from other apps;
- the tab audio indicator and Now Playing;
- saved logins in the Keychain, managed in Settings, with a manual fill from the right-click menu;
- site information, error pages for network and certificate problems, and an HTTPS-only mode;
- camera, microphone and location on macOS, after you allow them;
- cut, copy and paste in pages, and the clipboard API that pages can use (`navigator.clipboard`);
- web pages for a screen reader (headings, links, text, form controls with their names and states, and the content of frames, for the tab you are looking at), written into the code. The logic is covered by automated tests; the tests that read a live page have not been run yet, and nobody has tried it with VoiceOver; reading by character or line, the text cursor, live announcements and tables are not there yet;
- screen-reader labels for Mercury's own windows (the toolbar, tabs, address bar, menus, dialogs, Settings and the other windows), written into the code, covered by automated tests and read back through macOS's accessibility interface by a test program, but not yet tried with VoiceOver by a person. Known limits: in a long list, such as your history or the bookmarks manager, a screen reader reaches only the rows that are on screen until scrolling with the arrow keys is added, so scroll with the trackpad or narrow the list with its search field; and a password field never tells a screen reader what you typed.

Not in the app yet: video calls (WebRTC), and asking where to save each download. Mercury doesn't fill in or save the logins you type into a page's own sign-in form on its own.

Planned: containers that keep their own cookies, split view, filling in forms, and releases signed with an Apple Developer ID.

## What Servo can't do yet

These come from the engine, so Mercury can't offer them either:

- DRM-protected video, spell-checking, picture-in-picture and WebRTC video calls.
- Some pages look or behave differently from other browsers. Site compatibility is whatever Servo implements.

## Is Mercury for you?

Good uses today:

- trying Servo on real websites in a native Mac app;
- following the project, testing builds and reporting problems;
- working on the browser itself.

Not yet:

- passwords, payments, banking or anything sensitive: the engine is young, and on Linux the operating system does not sandbox its content processes;
- your only browser: some sites need features Servo doesn't have.
