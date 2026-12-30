---
title: Tabs and Shortcuts
description: Keyboard shortcuts, the macOS menu bar, the browser menu, the right-click menu, page dialogs and form controls in Mercury Browser.
---

# Tabs and shortcuts

## Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| ++cmd+t++ / ++cmd+w++ | New tab / close tab |
| ++shift+cmd+t++ | Reopen the last closed tab |
| ++shift+cmd+a++ / ++alt+cmd+w++ | Search tabs / close other tabs |
| ++cmd+l++ | Go to the address bar and select it |
| ++cmd+r++ | Reload |
| ++cmd+bracket-left++ or ++cmd+left++ / ++cmd+bracket-right++ or ++cmd+right++ | Back / forward |
| ++ctrl+tab++ or ++shift+cmd+bracket-right++ | Next tab |
| ++ctrl+shift+tab++ or ++shift+cmd+bracket-left++ | Previous tab |
| ++cmd+1++ … ++cmd+8++ | Go to that tab |
| ++cmd+9++ | Go to the last tab |
| ++cmd+equal++ / ++cmd+minus++ / ++cmd+0++ | Zoom in / zoom out / actual size |
| ++cmd+f++ | Find in the page |
| ++cmd+g++ / ++shift+cmd+g++ | Next / previous match |
| ++cmd+d++ / ++shift+cmd+b++ / ++alt+cmd+b++ | Bookmark this page / show or hide the bookmarks bar / bookmarks manager |
| ++cmd+y++ / ++shift+cmd+backspace++ | History / clear browsing data |
| ++shift+cmd+m++ | Mute or unmute the active tab |
| ++cmd+s++ | Save the page |
| ++alt+cmd+u++ | View the page's source in a new tab (++ctrl+u++ on Linux) |
| ++shift+cmd+j++ | Downloads |
| ++alt+cmd+e++ | Open or close the tab bar's list of tabs |
| ++ctrl+cmd+b++ | Keep the tab bar small, or let it grow again |
| ++ctrl+cmd+f++ | Enter or leave full screen |
| ++escape++ | Leave a page's full screen |
| ++cmd+comma++ | Settings |
| ++cmd+h++ / ++alt+cmd+h++ | Hide Mercury / hide other apps |
| ++cmd+m++ | Minimise the window |
| ++cmd+q++ | Quit |

Muting the tab is ++shift+cmd+m++ because ++cmd+m++ (Minimise) and ++alt+cmd+m++ (Minimise All)
belong to the system, and Mercury leaves Control shortcuts to the page on macOS (++ctrl+m++ is a
text-editing key there). Chrome's ++shift+cmd+m++ opens its profile menu, which Mercury does not
have. On Linux it is ++ctrl+m++, as in Firefox and Edge.

++cmd+left++ and ++cmd+right++ go back and forward only when no text field has the keyboard; in a text field they move to the start or end of the line as usual. The editing keys (++cmd+z++, ++shift+cmd+z++, ++cmd+x++, ++cmd+c++, ++cmd+v++, ++cmd+a++) work in the address bar and in the page. Holding a zoom or tab-switching shortcut, ++cmd+g++ or ++shift+cmd+g++ repeats it; other shortcuts run once per press.

On Linux, ++ctrl++ takes the place of ++cmd++, ++alt+left++ and ++alt+right++ go back and forward, ++f5++ reloads, ++f3++ and ++shift+f3++ go to the next and previous match (as do ++ctrl+g++ and ++ctrl+shift+g++), ++alt+d++ goes to the address bar, ++ctrl+page-down++ and ++ctrl+page-up++ switch tabs, ++ctrl+h++ opens the history, ++ctrl+shift+delete++ clears browsing data, ++ctrl+shift+o++ opens the bookmarks manager, ++ctrl+alt+b++ shrinks or enlarges the tab bar, ++ctrl+alt+e++ opens or closes its list of tabs, and Close Other Tabs has no key. On keyboard layouts that use ++ctrl+alt++ as AltGr, ++ctrl+alt+b++ and ++ctrl+alt+e++ may type a character instead; use **View → Shrink Tab Bar** and **View → Show Tabs** there.

## The tab bar

In the Mercury layout a small bar floats over the bottom of the page. It has a planet for each tab group, and a moon called **Tabs** for the tabs that are in no group. Every group colour has its own planet.

- Click the current planet to open the list of its tabs, and click it again to close the list. Click another planet to switch to that group.
- Click a tab in the list to switch to it. Point at a tab for its close button, or middle-click the tab. The last line of the list opens a new tab in the group.
- Right-click a tab to put it in a new group, move it to another group, take it out of its group, duplicate it or close it.
- Right-click a planet to rename its group, give it another planet, ungroup its tabs, or close the group with its tabs.
- In the open list, ++up++, ++down++ and ++enter++ choose a tab, ++left++ and ++right++ go to the group beside it, and ++escape++ closes the list.
- Hold ++alt++ to see the letter of each group and the numbers of its tabs; see [Layout, tab groups and their keys](getting-started.md#layout-tab-groups-and-their-keys).

The bar gets smaller while you scroll down or type in the page, so that it covers less of it. It grows again when you scroll up, switch tabs or point at it. **View → Shrink Tab Bar** (++ctrl+cmd+b++) keeps it small.

The Classic layout has a tab strip instead. You can turn the tab bar on there as well, or off in either layout, in **Settings → Appearance**.

## The address bar

The address bar does more than open addresses and searches:

- **Answers.** Typing arithmetic (`2*(3+4)`), a unit conversion (`5 km to mi`, `100 f in c`) or a time question (`time in tokyo`, `3pm new york to london`) shows the answer as the first row. ++return++ (or a click) on it copies the answer; nothing is opened and the answer is not kept in your history. Phone numbers, dates, versions and IP addresses are never taken for arithmetic.
- **Scopes.** `@tabs`, `@bookmarks`, `@history` and `@actions` at the start of what you type narrow the list to that source: open tabs, bookmarks, history, or browser actions (`mute`, `search-tabs`, `downloads`, `clear-data`, `settings`, filtered by what follows the scope word).
- **Tab to search.** With a whole engine keyword or its bare name typed (`@wikipedia` or `wikipedia`), or a unique `@` prefix (`@wik`), ++tab++ turns it into `@wikipedia `. `@` alone lists the scopes and engines; choosing one fills the field.
- **Switch to tab.** Typing text that matches another open tab shows up to three **Switch to tab** rows above history; choosing one goes to that tab. A tab's exact address puts it first.
- **Recent searches.** Focusing the empty field lists your recent searches, newest first; typing filters them by their start; the × on a row forgets it. They are cleared with your browsing data.
- **Search terms kept.** On your search engine's results page the field shows the terms you searched for, not the engine's address.
- **Paste and Go** (Edit menu, when the address bar has the keyboard) opens the address on the clipboard, opens each line of a list of addresses in its own tab (up to 20), or searches the text. A `javascript:` or `data:` clipboard is ignored.

++return++ with a modifier opens what you typed elsewhere:

| Keys (macOS) | Keys (Linux) | Action |
| --- | --- | --- |
| ++return++ | ++return++ | Open here (on the selected row, if any) |
| ++cmd+return++ | ++ctrl+return++ (on a bare word: adds `www.` and `.com`) | Open in a new tab in the background |
| ++alt+return++ | ++alt+return++ | Open in a new tab in front |
| ++shift+cmd+return++ | ++alt+shift+return++ | Open in a new tab in front |
| ++shift+return++ | ++shift+return++ | Open in a new window (a new tab in front today) |
| ++ctrl+return++ | | Add `www.` and `.com` to a bare word |

++shift+return++ on a bare engine keyword (`@wikipedia`) opens that engine's home page here instead. A combination not in the table acts as plain ++return++.

## The menu bar

| Menu | Items |
| --- | --- |
| Mercury Browser | About Mercury Browser, Settings…, Services, Hide, Hide Others, Show All, Quit |
| File | New Tab, Duplicate Tab, Open Location…, Close Tab, Close Other Tabs, Reopen Closed Tab, Import… |
| Edit | Undo, Redo, Cut, Copy, Paste, Paste and Go, Select All, Find…, Find Next, Find Previous |
| View | Reload Page, Stop, Actual Size, Zoom In, Zoom Out, View Source, Block Images on This Site, Show Images on This Site, Show Tabs, Shrink Tab Bar (Enlarge Tab Bar while it is small), Enter Full Screen |
| History | Back, Forward, Show All History, Clear Browsing Data…, Restore Previous Session |
| Bookmarks | Bookmark This Page…, Show Bookmarks Bar, Bookmarks Manager, then one item per bookmark or folder on the bookmarks bar |
| Window | Minimize, Zoom, Show Next Tab, Show Previous Tab, Search Tabs…, Move Tab Left, Move Tab Right, Pin Tab, Unpin Tab, then one item per open tab |
| Develop | Enable Remote Debugging, Disable Remote Debugging, Show JavaScript Console, Clear Console |
| Help | Mercury Browser Help (opens this site in a new tab) |

Some items are greyed out:

- **Reopen Closed Tab** until you have closed a tab, and **Restore Previous Session** unless the last run's tabs are still waiting to be restored.
- **Undo**, **Redo** and **Select All** while the page has the keyboard: Servo offers only cut, copy and paste to Mercury.
- **View Source** unless the tab shows a web page (`http` or `https`) that has loaded: a new tab, a file, one of Mercury's own pages, an error page and the source page itself have no source to view.
- **Show Tabs** and **Shrink Tab Bar** (**Enlarge Tab Bar**) while the window has no tab bar, as in the Classic layout unless you turn it on. Their keys do nothing then either.
- **Block Images on This Site** and **Show Images on This Site**: exactly one of them is available at a time, and neither on a page that is not a web page. See [Images on one site](privacy-and-security.md#images-on-one-site).
- **Enable Remote Debugging** while it is already on, and **Disable Remote Debugging** while it is off.

**About Mercury Browser** shows the version, the engine, media and GPU versions, the copyright and licence, and three links: **Licence**, **Third-party notices** (the page packaged with the app, which lists the licence text and copyright of every library built into it and works offline; a build run straight from the source tree has none and opens the notices on GitHub instead) and **Source code** (the repository at the tag of your version, where the source of the MPL-2.0 parts is; a build of a version that is not released yet has no tag, and GitHub says the page is not found).

## The browser menu

The ⋮ button at the end of the toolbar opens the browser menu: New Tab, Search Tabs…, Duplicate Tab, Pin Tab (Unpin Tab while the tab is pinned), Close Other Tabs, Toggle Remote Debugging, JavaScript Console, Clear Console, a zoom row with the current zoom, Find…, Settings, About Mercury Browser, Help and Quit. The arrow keys move through it, ++return++ chooses and ++escape++ closes it.

## The right-click menu

Right-click (or Control-click) in a page:

- on a link: **Open link in new tab** (in the background) and **Copy link address**;
- on an image: **Open image in new tab** and **Copy image address**;
- on a password field, when logins are saved for the site: **Fill login…** at the top (see [Saved passwords](privacy-and-security.md#saved-passwords));
- below those, and anywhere else in the page: Cut, Copy, Paste, Select all, Back, Forward and Reload, each greyed out when it doesn't apply there;
- after Reload, in a menu for the page itself (not on a link or an image), when the page is a web page: **View page source**.

`javascript:` and `blob:` addresses are neither opened nor copied, and `data:` addresses can be copied but not opened.

## View source

**View → View Source** (++alt+cmd+u++, ++ctrl+u++ on Linux) and **View page source** in the right-click menu open the source of the page in a new tab right after the current one, and switch to it. You can also type or paste an address that starts with `view-source:`, such as `view-source:https://example.com/`. Only `http` and `https` pages have a source to view: `view-source:file:…`, `view-source:data:…` and the like are refused. A page cannot open a `view-source:` address itself, by a link or by a script; only you can.

The source page shows the text with line numbers and colours: HTML (with the JavaScript in `<script>` and the CSS in `<style>` coloured as such), JavaScript files, CSS files, and XML and SVG, which are coloured like HTML. JSON and any other text are shown without colours. The **Wrap long lines** tick box at the top turns wrapping off and on (it starts on, and is not remembered). In an HTML source, the addresses in `href` and `src` attributes are links that open the source of that address. The colours follow the light or dark appearance of the system. The page has no script of its own.

What to know:

- **It is a fresh copy.** Mercury fetches the address again; it does not show the exact bytes the page was drawn from. A page that came from a form (a POST), that changes at every request, that was built with a one-time token, or that the engine showed from its cache can differ from its source. The page says so at the top. Mercury sends your cookies for the site, but it cannot send what only the engine holds: a certificate you accepted with **Continue anyway** (the source page then says "The secure connection to the server failed."), a name and password you typed into a sign-in sheet, and the copy in the HTTP cache. It stores no cookie the server sets. The cookies are the ones the engine would send for a top-level request you typed to that address, under your cookie settings (the network policy: cookies it blocks are not sent, and a cookie marked `SameSite=Strict` is not sent after a redirect from another site). If Global Privacy Control is on, the request carries it, as every request of the browser does.
- **It is a plain GET, and so is every link.** Mercury only ever reads: it sends a GET with your cookies for the site, never a form. Following a link in the source page fetches that address the same way, so a one-time link (a sign-in or an unsubscribe link) is used up by looking at its source.
- **The same rules as for a page.** The address is checked as a page would be: a site that asked browsers to use only HTTPS (HSTS) is fetched over HTTPS even if you typed `http://`, **Load pages over HTTPS only** upgrades a public `http` address (and leaves your own computer and local network alone), and the ports browsers refuse (such as 22 and 25) are refused. The same checks are made for every redirect. A refused address shows "This address is refused by the same rules that apply to pages (HTTPS-only mode, blocked ports)." The address bar keeps the address you typed, without a user name or password, even when the source of an upgraded address is shown.
- **It follows your proxy.** The fetch goes through the same proxy settings as the pages (see [Proxy servers](privacy-and-security.md#proxy-servers)), and when a proxy applies to the address and cannot fetch it, the source page says "The proxy could not fetch the page." instead of connecting directly.
- **Limits.** At most 2 MiB of the source is fetched and shown, at most 50,000 lines are shown, and a source over 512 KiB is not coloured; the page says when the text was cut. A file that is not text (an image, a PDF, a font) is not shown: the page gives its size.
- **Nothing is kept.** A source tab is not recorded in the history and is not restored the next time Mercury starts.

## Developer tools

**Develop → Enable Remote Debugging** lets Firefox's developer tools connect to Mercury. It listens on `127.0.0.1:7000` only: this Mac, never another machine on the network. Turning it on applies at the next start of Mercury (like **Send the Global Privacy Control signal**), so the row that is available changes at once but the server starts with the new run; the two rows, Enable and Disable, are shown one at a time. Turning it off takes effect at once: the running server stops, every client you allowed is disconnected, and new connections are refused.

If another program already uses port 7000 (a second Mercury, say), the server cannot start: the JavaScript console opens with a message saying so, and remote debugging stays off for that run.

Every client that connects is a stranger until you say otherwise: a sheet asks **Allow remote debugging connection?** with **Allow** and **Deny** (Escape denies). A connected client can inspect and change the pages you have open, so only allow one while you are debugging. Nothing is allowed by pressing Return; allowing takes a deliberate click on Allow, and the sheet ignores clicks for half a second after it appears, so a click meant for the page cannot land on Allow.

To connect, open Firefox's developer tools' remote debugging screen (about:debugging, or Tools → Browser Tools → Connect) and point it at `127.0.0.1:7000`.

**Develop → Show JavaScript Console** (++alt+cmd+j++, ++ctrl+shift+j++ on Linux) opens the JavaScript console of the active tab in a window of its own: every line the page writes with `console.log`, `console.warn`, `console.error` and the like, and every uncaught error, oldest first. The window follows the active tab, keeps at most 1,000 lines and 256 KiB of text per tab (the oldest lines go first, and one very long message is shortened), and shows how many of them are errors at the top. Control characters and right-to-left overrides in a page's message are shown as escapes, so one line cannot look like another. **Clear Console** empties the active tab's lines, and closing the window keeps them.

What to know:

- The console shows the page's messages only, not the output of the remote debugging protocol; that one goes to the connected Firefox.
- A line is plain text: `console.log` of an object is the engine's text for it, not a tree you can expand.
- The lines of a tab are not kept across runs and are dropped when the tab closes.

## Dialogs and prompts from pages

- **Alerts, confirmations and text prompts** appear as a sheet headed "*site* says" over the dimmed page. They don't put the cursor in a text field until you click it or press ++tab++. If a page keeps showing dialogs, the second one offers **Don't allow this page to show more dialogs**.
- **HTTP sign-in** shows a sheet asking for a user name and password for the site. The address bar never shows them afterwards.
- **"Leave this page?"** prompts appear when a page asks for them on a reload or a navigation. The sheet is headed "Leave this page?" (buttons **Leave** and **Stay**) and says "Changes you made may not be saved."; when your own navigation was a reload, it is headed "Reload this page?" (buttons **Reload** and **Stay**). Closing a tab skips them.
- **Permission prompts** appear under the address bar; see [Privacy and security](privacy-and-security.md#permissions).

None of these take the keyboard from the address bar or the page while you type.

## Form controls

- **Drop-down lists** open under the control. The arrow keys, ++home++, ++end++ and typing a letter move the highlight; ++return++ chooses and ++escape++ leaves the choice unchanged.
- **Colour inputs** open a colour picker with swatches and a hex field.
- **Date and week inputs** open a calendar, and **month inputs** the twelve months of a year; the arrows beside the title change the month or the year. **Time inputs** open an hour and a minute with small arrows that change them by one, and **date and time inputs** open both the calendar and the time. **Done** or ++return++ fills the field in; **Cancel** or ++escape++ leaves it unchanged.
- **Keys in the calendar:** the arrow keys move by a day or a week, ++page-up++ and ++page-down++ by a month. Among the months of a year they move by a month, by a row and by a year. In a time input ++arrow-up++ and ++arrow-down++ change the minute, the other arrow keys and ++page-up++ and ++page-down++ the hour.
- **File inputs** open the macOS open panel as a sheet on the window.

A page can open the colour picker or the file panel only in response to a click or key press in it. One requested from a timer is ignored.

## Text input

Mercury passes key presses, modifier keys, repeats and input-method composition to Servo, so dead keys and input methods for other languages work in pages. If typing works in the address bar but not in the page, click the page first.

## Containers

A container is a name, a colour and an icon for tabs that belong together. Mercury comes with four: Personal (the default), Work, Shopping and Banking. **Tools → Workspaces & Containers…** lists them and opens a new tab in one.

!!! warning "Containers do not keep sign-ins apart yet"
    A container only labels its tabs so far. Every tab shares the same cookies, site data and sign-ins, whichever container it is in. To keep two sign-ins apart, use a [private window](privacy-and-security.md#private-windows) or another [profile](getting-started.md#profiles-and-web-apps).

## Workspaces

A workspace is a named set of tabs with its own icon. You can make, switch and delete workspaces in **Tools → Workspaces & Containers…**. Switching does not change which tabs you see yet: the tab bar and the tab strip show every tab of the window. To sort your tabs, use [tab groups](#the-tab-bar).

## Split view, glance and panels

None of these is in the interface yet. The code already has the layout of two to four panes in place of one page, with nested splits, dividers and a focus order. A glance (a floating preview of a link), a sidebar panel for a site and a small window that stays on top are planned too.

## Reader mode

Reader mode shows an article without the rest of the page: Mercury finds the main text, cleans it, and shows it on a page of its own. **Tools → Toggle Reader Mode** turns it on for the current page, and off again.

**Tools → Reading List & Reader…** holds the pages you keep to read later.

## Capture and QR codes

**File → Save Full-Page Screenshot…** saves the whole page as a picture, with the parts you would have to scroll to.

Capturing only part of a page, showing its address as a QR code and copying the text in a picture are in the code, but nothing in the interface starts them yet.

## Customising the toolbar

**Tools → Workspaces & Containers…** lists the toolbar's buttons and remembers which ones you hide and the order you give them. The toolbar does not follow that choice yet. You can show or hide the home button in **Settings → Appearance**.

## Page extras

**Tools → Boosts, Notes & Watches…** has four small tools:

- **Boosts** change how a site looks or behaves, each time one of its pages loads.
- **Notes** are kept with a page or on their own.
- **Bookmarklets** are small scripts that run on the current page when you click them.
- **Watched pages** are only a list so far: Mercury does not check them for changes yet.
