# Private windows

**File → New Private Window** (⇧⌘N on macOS, Ctrl+Shift+N elsewhere) opens a private window.
A private window is a second Mercury process with its own temporary profile: when it closes,
the profile is deleted, together with everything the window kept in it.

## What a private window does not keep

- Cookies, site storage, cache and HTTP credentials: they live in the temporary profile and are
  deleted when the window closes.
- History: pages you visit in a private window are not recorded, and they do not appear in the
  History window of that private session either.
- The download list: downloads made in a private window are listed there only while it is open.
  The files themselves stay where you saved them (or wherever the download went), so delete
  them yourself if you want them gone.
- The session: a private window never restores the tabs of your normal window, and its own tabs
  are not restored next time.

## The look

A private window has a fixed violet look with a magenta accent, the same in light and dark
mode: it does not follow your theme or the system's colour scheme, so it can never be mistaken
for a normal window. The Dock icon follows it too.

## What still applies

- Your preferences: a private window reads a copy of your `settings.json` (search engine,
  blocking, HTTPS-only mode, start-up behaviour and so on). Changes you make to the settings
  from a private window apply to that window only and are gone with it.
- Content blocking, from the lists bundled with the program. A private window does not update
  the filter lists over the network.

## What is not shared with your normal window

A private window starts clean: your bookmarks, history suggestions, saved passwords and site
settings are not available in it. That is a consequence of running in a separate temporary
profile, and it is deliberate for now.

## Limits

A private window hides what is kept on this computer. It does not hide your activity from
your network, your internet provider, or the sites you visit, and it is not Tor. Downloads
and files you upload are saved outside the private profile; a bookmark you add in a private
window goes into its temporary profile and disappears with it.

Locking private windows (with Touch ID), the "fire button" that ends a private session in
place, and a separate search engine for private windows are planned, not available yet.
