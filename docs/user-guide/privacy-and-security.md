---
title: Privacy and Security
description: What Mercury Browser blocks, what it asks, what it stores and clears, which outside services it contacts, and why it is not yet safe for sensitive browsing.
---

# Privacy and security

Mercury blocks ads and trackers by default, contacts no outside service except the publishers of its filter lists (to update them, which you can turn off), and asks before pages get extra permissions. It is not yet a hardened browser: its content processes have no operating-system sandbox. Both facts matter.

## Do not use Mercury for sensitive browsing yet

!!! danger "Content processes are not sandboxed"
    Each page runs in a separate Servo content process, but the operating system does not restrict what those processes can do. A page that exploits a bug in the engine could act with your user account's permissions. Until that changes, don't use Mercury for passwords, payments, banking, private documents or account recovery.

Servo's option to confine content processes (`sandbox`) is off on every platform. Turning it on, and testing that navigation, rendering, input, media and quitting still work with it, is open work.

The app is also signed only ad hoc, not with an Apple Developer ID, and is not notarised by Apple, so macOS warns the first time you open it and there are no automatic updates. See [Install Mercury](installation.md).

## Content blocking

Mercury blocks ads and trackers at the network level, using the network rules of five filter lists:

- EasyList and EasyPrivacy (by the EasyList authors, https://easylist.to/, used under CC BY-SA 3.0);
- Brave's first-party, site-specific and unbreak lists (MPL 2.0).

Lists available only under the GPL, such as the uBlock Origin filters, are not included. Element-hiding (cosmetic) rules are not used.

A request from a page that matches a rule is cancelled before anything is fetched. The page itself (the document in the address bar) is never blocked, because Mercury has no page yet that could explain why a blocked page is empty.

The lists ship with Mercury as separate files, not inside the program. At start-up Mercury prepares them in the background; until that is done (usually a fraction of a second) nothing is blocked, so the very first page of a session may load a few trackers.

**Updates.** With **Settings → Privacy and security → Update filter lists automatically** on (the default), Mercury asks each list's publisher for a newer version about a minute after start-up and then at most once a day: easylist.to for EasyList and EasyPrivacy, GitHub for the Brave lists. If a check cannot reach a publisher (no network, a time-out or a server error), Mercury tries again sooner: after 1 hour, then after 2, 4, 8 and 16 hours, and then daily until a check gets through. Only the lists are downloaded, nothing about you is sent beyond an ordinary web request, and an unchanged list costs no download (Mercury sends back the list's `ETag` and date, which a publisher could in principle use to recognise repeat requests from the same profile). A download that is damaged, looks like a web page, or has fewer than half the rules of the list in use or of the copy that shipped with Mercury is ignored, so a failed update never turns blocking off. **Update now** checks at once; the section shows when the lists were last updated and each list's version. Updated lists are kept in your profile.

Turn blocking off and on in **Settings → Privacy and security → Block ads and trackers**. The change applies to everything loaded afterwards; reload a page to apply it there.

## Protections: levels, the shield and per-site exceptions

The shield before the site-information icon shows how many requests were blocked on the page you are on (the number beside it; none when nothing was). Click it for the protections panel:

- **Protections on this site**: off means everything is off for this site (the shield is slashed) until you turn it back on.
- **Level**: Standard (the default), Strict or Custom for this site. Standard blocks third-party ads and trackers; Strict also blocks first-party ones and applies each protection's stricter form.
- **Each protection** (ads and trackers, social trackers, cross-site cookies, fingerprinting, cryptominers, cookie banners, bounce tracking, tracking parameters, local network) with its count on this page. Switch one off for this site, or back on.
- **Blocked on this page**: the hosts that were blocked, by protection.
- **Reset this site**: removes everything you set for it.

The panel's count is for the page: it starts again when the page loads a new document. The week's total (the last seven days) is beside it and in the settings.

**Settings → Privacy and security** has the same choices for every site: the level, the nine protections of the Custom level, Global Privacy Control, third-party cookie blocking and local-network access.

Not available yet: hiding page elements (cosmetic filtering) and a protections dashboard of its own.

## Cookies and tracking signals

Mercury blocks **third-party cookies** by default. A cookie is third party when it belongs to a different site than the page you are on (the site is the registrable domain, such as `example.co.uk`, ignoring the scheme and any subdomain). For such a request Mercury sends no cookies, ignores the cookies in the answer, and hides them from the page's scripts (`document.cookie` reads empty and writes are dropped); the same goes for WebSocket connections. If Mercury cannot tell which page a request belongs to, it treats the request as third party. Cookies that Mercury itself reads (the site information, downloads, the PDF viewer) are not affected.

- **SameSite.** A cookie that says `SameSite=Strict` is sent only when the request comes from the same site, and `SameSite=Lax` also when you follow a link or type an address (a top-level navigation that reads a page). `SameSite=None` is accepted only together with `Secure`. A cookie with no `SameSite` attribute is treated as `None`, as Firefox and Safari do.
- **Global Privacy Control.** Mercury sends `Sec-GPC: 1` with every request and sets `navigator.globalPrivacyControl` to `true` in pages and workers, which tells sites that you do not want your data sold or shared. Sites are not obliged to honour it everywhere.
- **Referrers.** A page cannot make Mercury send more of its address than the origin to another site: the policies `unsafe-url`, `no-referrer-when-downgrade` and `origin-when-cross-origin` are treated as `strict-origin-when-cross-origin`. Stricter policies are kept.
- **Sign-in prompts.** A page's own `fetch` or `XMLHttpRequest` that gets a 401 from the page's own site now shows the sign-in prompt (at most one at a time, and not again for a minute after you cancel); requests to other sites and proxy sign-ins are answered as before.

Some embedded content stops working while its cookies are blocked: sign-in buttons of other sites, comment systems and some video logins. Turn **Cross-site cookies** off for one site in the shield's panel (or untick **Block third-party cookies** in Settings) to allow them there. Partitioned cookies (CHIPS) are blocked like others for now, and local storage, IndexedDB and cached files of third-party frames are **not** yet separated by site, so a tracker can still recognise you through them.

## Link tracking

Mercury removes tracking parameters from the links you follow, unwraps redirect and AMP links, and gives you a clean copy of a link to share. Three settings under the privacy section control it, all on by default (`strip_tracking_params`, `debounce_redirects` and `de_amp`):

- `strip_tracking_params` removes the parameters that identify a visit (such as `utm_source` and `fbclid`).
- `debounce_redirects` goes straight to the address a redirect would send you to.
- `de_amp` loads the publisher's own page instead of the AMP viewer or cache address.

Only a top-level page you open by clicking a link (or that the page itself navigates to with a script), or a link another app hands to Mercury, is cleaned. An address you type or paste, a bookmark, a restored session, a reload, back and forward, a `POST` form and the frames inside a page are loaded exactly as written. Mercury stops rewriting a link after two rewrites within ten seconds, so a page cannot loop.

**Copy clean link** in the page menu copies the address of a link without its tracking, whatever the three switches say. It appears only when there is something to remove.

## Pop-ups

A page may open a new tab or window only in response to a click or key press in that page. Otherwise Mercury blocks it and shows **Pop-up blocked** in the toolbar with a button to allow pop-ups from that site until Mercury quits. Turn blocking off in **Settings → Privacy and security → Block pop-up windows**.

The same rule applies to the colour picker and the file panel: a page cannot open them without a click or key press.

## Permissions

When a page asks to **store data permanently on this device**, a prompt appears under the address bar with **Block** and **Allow**. It never takes the keyboard from you; use the mouse, or ++tab++ to reach the buttons. With **Remember for this visit** ticked, the answer also applies to later requests from the same site until you leave it. A longer answer is not offered for this permission: Servo 0.8 does not say which frame asked, so an answer given to an embedded frame would otherwise be kept for the whole site; the prompt says what the answer applies to instead.

On macOS, a page that asks to use your **camera** or **microphone** gets a prompt too, with **Block** and **Allow**; see [Camera and microphone](camera-and-microphone.md). On other systems those requests are refused.

Your saved answers are listed in **Settings → Site settings**, beside the defaults of every setting: a site you allowed (or blocked) can be reset there, and a default can be changed for every site. The site-information button beside the address bar opens the same page for the site you are on, with **Settings for this website…**.

Every other permission a page can ask for is refused without a prompt, because Mercury doesn't support the feature behind it yet: location, notifications and push messages, speakers and media device lists, MIDI, Bluetooth, game controllers, background sync and keeping the screen on. Location stays off until a Servo patch lets Mercury refuse requests from other sites' frames: Servo 0.8 doesn't say which frame asked. Pages get at the clipboard only through your own Cut, Copy and Paste: `navigator.clipboard` is off (see [Clipboard](#clipboard)).

## Notifications

A page can show a notification only after you allow it. When it does, the notification appears as a toast at the bottom right of the page area, with the site's name, the title, the body and a close button; it never takes the keyboard. At most three are shown at once, each goes away after six seconds unless the page asked to keep it until you close it, and a new notification with the same tag from the same site replaces the old one. Title and body are cut to a fixed length.

In this preview the toast policy and the notifier seam are unmerged work; pages are still refused notification permission, so no toast appears in a normal run, and system notifications through macOS's notification centre are not there yet.

## Site security

The icon before the address says how the page was loaded:

- **A padlock:** an HTTPS page whose certificate Mercury could verify.
- **A warning mark:** the connection is not safe. The heading of **site information** says which case it is. **Not secure** is plain HTTP to any site that is not on this computer, including a device on your network at a private address such as `192.168.1.2` or a name such as `printer.local` (`data:` pages are marked the same way). **Not secure: the certificate is not valid** is the certificate-error page itself, which shows the mark before you have chosen anything. **Not secure: you allowed an invalid certificate** is an HTTPS page you opened by continuing past that error.
- **A circled "i":** neither a padlock nor a warning. It marks **Page on this computer** (plain HTTP to `localhost` or another loopback address such as `127.0.0.1`), **File on this computer**, and **Mercury Browser page** (one of Mercury's own error pages).
- **Nothing:** a new tab.

Click the icon for **site information**: the permissions the site has been given (each with **Reset**), the cookies and site data it holds (with **Clear**), any exception you made for the site, and, for a web page, whether its images are shown or blocked (see [Images on one site](#images-on-one-site)).

### HTTPS-only mode

With **Settings → Privacy and security → Load pages over HTTPS only** on, Mercury opens the HTTPS address instead of the HTTP address of a page you open or follow a link to, except for your own computer and the local network (the first item below). If the site has no HTTPS version, Mercury shows **The secure version of this site is not available** with **Go back** and **Continue to the site (not secure)**; nothing else is loaded over HTTP until you choose to. Some things are outside it:

- Your own computer and the local network. Their addresses load over HTTP as usual, because devices at home seldom have a certificate a browser accepts, and the mode does not protect them: `localhost` and other loopback addresses, private and link-local addresses such as `192.168.1.1`, and names of one word (`router`) or ending in `.local`, `.localhost`, `.internal`, `.lan` or `.home.arpa` (`printer.local`). The address bar still marks such a page **Not secure**, or **Page on this computer** for `localhost` and loopback addresses.
- Only the page itself is upgraded. Images, scripts and frames a page loads over HTTP are loaded as the page asks.
- A page whose HTTPS address keeps redirecting to an HTTP address, so that no load ever finishes, is upgraded up to five times and then stopped, and Mercury shows the same **The secure version of this site is not available** page. A page that finishes loading and then sends you back to its HTTP address with a script or a meta refresh is upgraded again each time, for as long as it keeps doing that; you can leave it at any time.
- If you choose **Continue** after Mercury blocked a form that was being sent, the page is opened again with a plain request: the form's data is not sent a second time.
- A page that a link opened in a new tab may lose its connection to the page that opened it when it is upgraded.

Apart from that setting, and whether or not it is on, Mercury opens over HTTPS the sites that asked browsers in advance to be opened only that way. The list of them (the HSTS preload list) comes from the Chromium project and is updated before each Mercury release. It applies to an `http://` address you type or follow, to a redirect to one, and to the images, scripts and frames a page loads from such a site. If the certificate of such a site is not valid, Mercury does not let you continue past the error (see [Certificate errors](#certificate-errors)).

### Certificate errors

When a site's certificate is not valid, Mercury shows an error page instead of the site. Under **Details**, a **Continue anyway** button is offered only for your own computer and the local network (`localhost`, private addresses, and names such as `printer.local`), and only for a page of its own, not a frame inside another page. For every other site there is no way past the error. Mercury also refuses it for a site that has told browsers to use only secure connections (HSTS), whatever its name.

What **Continue anyway** accepts is narrow:

- **One site and one certificate.** Mercury accepts the certificate the error was about, for the name in the address (`printer.local`), and for nothing else. If the site later presents a different certificate under that name, Mercury shows the error page again and asks again. The same certificate under another name is not accepted: the same device reached by its address instead of its name (`192.168.1.20` for `printer.local`), another site on the same network, or a name above or below the one you accepted (`www.printer.local` for `printer.local`). Capital letters and a final dot do not make a different name.
- **The name, not the port.** An exception is for a site's name. Another port on the same name is accepted too, if it presents the same certificate.
- **Until Mercury quits.** Mercury does not save an exception. There is no **Remove** button yet: to forget an exception, quit Mercury. A button would not be reliable until Mercury can also close the connections that are already open, because they stay trusted after an exception is removed.
- **The warning stays.** While an exception lasts, the address bar keeps its warning mark for that name, and the site information says that you allowed an invalid certificate.
- **No HSTS from that name.** Many devices with their own certificate (routers, network storage) ask browsers to use only secure connections for their name. Mercury does not remember such a request from a name you continued on, for as long as Mercury runs, because that connection was trusted only on your say-so (RFC 6797, section 8.1). It also ignores the name's request on a later connection with a valid certificate in the same session, and learns it in the next one. So the name is not locked, and after a restart you can continue again. Other sites are not affected.

Continue only for devices you control. An exception means Mercury trusts whoever holds that certificate's key when you visit that name.

Mercury binds an accepted certificate to the exact name you accepted it for. The connection layer accepts a certificate that fails the normal checks only when the exact pair (name, certificate) is the one you accepted, and it still checks the signature, so the server must hold that certificate's key. The same certificate under another name, or another certificate under the same name, is refused and the error page returns, as the bullets above describe. The exception lasts until Mercury quits, and a connection already open under it stays trusted after it is revoked, which is why there is no **Remove** button yet. Continue only for a device you control: whoever holds the accepted certificate's key can stand in for that device at that name.

## Images on one site

You can turn images off for one site, for a page that loads slowly, costs data or is full of pictures you don't want. Open **site information** (the icon before the address) and press **Block** in the **Images** row, or choose **View → Block Images on This Site**. The row says **Blocked** or **Shown**, and the other button turns them back on (**View → Show Images on This Site**). Mercury then loads the page again, because pictures already drawn would stay.

- **What is blocked.** Every image the page and the frames inside it ask for, from the load of the page on (while a tab goes to the site from another one, the images of that navigation are judged by the site it goes to; an automated count of this is on the hands-on list, not yet run): pictures in the page, in its style sheets, video posters and SVG images, including those from other sites (a picture from a content network is blocked too). Mercury answers each request itself, so the picture is not downloaded. Text, scripts, style sheets, fonts, video and frames are not touched.
- **The tab icon goes too.** Pages ask for their icon as an image, and Mercury cannot tell it from the others, so a site with images off shows the default tab icon.
- **Which site.** The exact host of the page in the tab: blocking `mail.example.com` does not blank `maps.example.com`, and `example.com` is not `www.example.com`. The port and `http` against `https` make no difference. Only web pages have a site: the row and the menu items are not there for a new tab, a file or one of Mercury's own pages.
- **A page that is open elsewhere.** The choice applies to every tab and window showing the site, from the next load of each. Only the page you changed is reloaded for you.
- **Where it is kept.** In `site-images.json` in the profile (see below), so it lasts across runs. A damaged file is moved aside and images are on everywhere; a file written by a newer Mercury is read as empty and left alone. At most 1,000 sites can have images off.
- **Not here yet.** A switch for all sites, a list of the sites in Settings and a choice for private windows.

## What Mercury stores

| What | Where |
| --- | --- |
| Settings | `~/Library/Application Support/Mercury Browser/Default/settings.json` |
| The sites whose images are turned off | `site-images.json` in the same profile |
| History, bookmarks and the downloads list | `places.sqlite` in the same profile |
| Open and recently closed tabs (addresses and titles), for restoring them | `session.json` in the same profile, with `session.previous.json` and `session.recovery.json` |
| Updated filter lists (only after an update has downloaded a newer version) | the `filter-lists` folder in the same profile |
| Cookies and site data (local and session storage, IndexedDB, Cache Storage) | the `servo` folder in the same profile |
| The HTTP cache | `~/Library/Caches/io.github.thepigdestroyer.mercury-browser/Default/http-cache` |
| Copies of media while it plays | `~/Library/Caches/io.github.thepigdestroyer.mercury-browser/media-buffers/`, removed when Mercury quits ([details](media.md#how-the-bundled-gstreamer-is-kept-separate)) |

Cookies without an expiry date (session cookies) are removed when Mercury quits. Runs with `--screenshot` or `--background` use a temporary profile that is removed when they end, unless `--profile-dir` names another one.

Saved logins are not in the profile: they are in your login keychain (see [Saved passwords](#saved-passwords)).

### Clearing data when Mercury quits

In **Settings → Privacy and security → When Mercury Browser quits, clear** you can choose:

- **Browsing and download history**;
- **Cookies and site data**;
- **Cached files** (the HTTP cache).

They are cleared when Mercury quits, or at the next start if Mercury did not quit normally (for history, only if the quit had begun). The **Clear browsing data…** button (also in the **History** menu) clears now: choose a time range and what to clear. Cookies, site data and cached files are always cleared for all time, because the engine cannot clear them by date. Bookmarks, downloaded files and the saved tabs are kept.

## Spotlight indexing

Mercury can put your bookmarks and the most relevant history pages into Spotlight, so you find them from Spotlight and open them in a Mercury tab. It is off by default; one setting, **Include browsing history and bookmarks in Spotlight**, turns it on. Only `http` and `https` addresses are indexed, never an address with a user name or password, never a private window or a temporary profile. Each profile has its own index and domain, so two profiles never see or delete each other's items. A new visit, a title change or a deleted history entry, site or bookmark is mirrored, and turning the setting off deletes everything Mercury indexed for that profile.

In this preview the model that decides what is indexed and how the index changes is in the code; the setting and the macOS indexing code are not in the interface yet.

## Private windows

**File → New Private Window** (⇧⌘N) opens a window that runs in its own temporary profile: cookies, site data, cache and the download list live only while it is open and are deleted when it closes, and the pages you visit are not added to your history. It reads a copy of your settings, so your search engine, blocking and HTTPS-only choices still apply; changes made inside it die with the window. It has a fixed violet look, the same in light and dark mode, so it is never mistaken for a normal window. Bookmarks, history suggestions, saved logins and site settings are not available in it.

A private window hides what is kept on this computer, not your activity from your network, your internet provider or the sites you visit, and it is not Tor. Downloads and files you upload are saved outside the private profile.

In this preview none of private windows is available yet: the private mode rules and the fixed palette are in the code, and the `--private` option, the second-process launch and the Dock menu entry are still being built.

### Site data, and per-site rules

**Settings → Site data** lists every site the engine holds data for, with what it holds (cookies, local storage, session storage). Search the list, remove one site, or remove a host from the HSTS list or a certificate exception accepted this session. Two rules can be set per site there, or from the **Page Info** window (++cmd+i++, or **Page Info…** in the site-information popover):

- **Keep this site when clearing at exit**: when "Cookies and site data" is cleared at quit (or at the next start after an unclean quit), this site is kept. The HTTP cache has no per-site exception and is still cleared whole.
- **Forget this site when its last tab closes**: the site's cookies and web storage are removed as soon as no tab shows it any more.

An entry is an origin (`https://example.com`) and covers its host, its subdomains and the parent domain of its host, because the engine stores data per site, not per origin. A kept site survives the file clean-up too: while any site is kept, Mercury does not delete the engine's storage files at quit, so a crash can leave unkept data behind - clearing again removes it.

## Outside services

Mercury sends nothing to any server of its own: no crash reports, no usage statistics, no update checks for the app, no search suggestions. The requests are the ones you cause (the pages you open, and your search engine when you search from the address bar) and the filter-list updates: with **Update filter lists automatically** on, Mercury asks easylist.to and GitHub (raw.githubusercontent.com) for newer versions of the filter lists, as described under [Content blocking](#content-blocking). Turn that setting off and Mercury contacts them only when you press **Update now**. **Help** opens this documentation site in a tab.

The setting for search suggestions is greyed out because that feature isn't there yet. Phishing protection, password breach checks, translation and update checks are planned; each will say which service it uses and can be turned off.

## Saved passwords

Mercury keeps saved logins in your login keychain. Open **Settings > Passwords** to search them, open one, copy its user name or password, edit or delete it, generate a new password, or import and export a CSV file (Chrome, Edge, Brave, Firefox and Safari exports are read; Chrome's format is written).

- **Showing, copying or exporting a password** asks for Touch ID or your Mac's login password first. Once you have confirmed, Mercury does not ask again for a minute while the Settings window stays open. Mercury asks macOS to keep a copied password on this Mac rather than send it to your other devices through Universal Clipboard, and to mark it as secret for clipboard managers that respect that. It is removed from the clipboard after a minute or when Mercury quits, unless you have copied something else since.
- **Filling a login into a page:** right-click (or Control-click) the page's password field and choose **Fill login…**, then the login. Mercury fills the password and the user-name field before it, only on the page's own site, and never into a frame embedded from another site. Nothing is filled on its own when a page loads.
- **Sites that ask through Mercury's sign-in sheet** (HTTP authentication): the sheet starts with your saved user name for that site; leave the password empty and press **Sign in** to use the saved password; if it cannot be read, the sheet stays open and asks you to type it. An empty password field always uses the saved password for that user name, so a saved login whose password is genuinely empty cannot be re-entered empty from the sheet; type any password to override. **Save the user name and password in Mercury Browser** saves what you type once the sign-in has worked; if it cannot be saved, Mercury says so under the toolbar and offers **Retry**. Nothing is filled in or saved for a proxy server's sign-in. **Offer to save passwords** and **Never save passwords for** in Settings control this.
- Saving what you type into a page's own sign-in form is not available yet: it needs a later version of the web engine.
- An exported file holds every password in clear text and is readable only by you. Delete it once you no longer need it, and do not open it in a spreadsheet.
- Runs with `--profile-dir`, `--screenshot` or `--background` keep logins only until Mercury quits and never use the keychain.

## Passkeys

A passkey is a sign-in credential a site creates for your account in place of a password: the site keeps the public half, and Mercury (or a USB security key) keeps the private half and signs in for you after you approve. Mercury's own manager keeps passkeys in your login keychain on this Mac, one Keychain item each, and not in iCloud Keychain: Mercury has no Apple platform passkeys. Approving a passkey is meant to mean Touch ID or your Mac's login password, the same check as for a saved password; that prompt is not built yet.

- **Creating one:** a site offers to create a passkey; Mercury makes one with its built-in authenticator or on a plugged-in security key. It creates ES256 passkeys only, so a site that accepts only another algorithm gets a "not supported" error. A passkey a site says already exists is refused instead of being overwritten, and a second passkey for the same account does not replace the first.
- **Using one:** the site's sign-in prompt asks for a passkey; Mercury lists the ones it holds for that site, or asks you to choose one when several match, and signs in after your approval. A USB security key asks for its touch (and PIN) instead.
- **Removing one:** passkeys can be listed and removed per site, or all at once, and the removal needs the same approval. Removing one here does not remove the site's copy of the account: do that on the site as well.
- **Limits:** there is no sync, so a passkey exists only on this Mac (and in whatever backup of your keychain you keep). Import and export use the FIDO Credential Exchange Format, and an export contains the private keys in clear text (in a file only you can read), so treat it like a password. Security keys work on macOS only, and phone sign-in and an encrypted export are not there yet. A site sees no attestation and an all-zero AAGUID, so it cannot tell which model of security key you used.

In this preview the passkey storage, the built-in authenticator and the security-key code are in the code; the pages' passkey API, the approval prompt and the screens that list, remove, import and export passkeys are not in the interface yet.

## Autofill

When you sign in to a site with a password form, Mercury can offer to save it: a prompt under the toolbar names the site and shows the user name and a masked password, with **Save**, **Never for this site** and **Not now**. With a saved login for the page, the key icon in the address bar lists them and fills the one you pick. On a sign-up form Mercury can offer to generate a strong password; it also remembers what you type into ordinary form fields (and can forget it), and fills saved addresses (from Contacts) and cards into their fields.

Nothing is filled on its own: Mercury fills only when you pick an entry, and only into the page whose origin the entry belongs to. A field inside a frame from another site names that frame's origin, and fills only after you pick.

In this preview the field classification and candidate ranking are in the code; the save prompt, the key icon, the address and card menus and the new Settings rows are not in the interface yet.

## Clipboard

Cut, Copy and Paste work in pages as usual: with their shortcuts, from the page's context menu, and from the Edit menu while the page has keyboard focus.

A page sees what is on your clipboard only when you paste into it, and it can change your clipboard only through your own Cut or Copy. Mercury does not yet offer pages the clipboard API (`navigator.clipboard`): a site's own **Copy** button, which uses it, does not work yet (select the text and copy it yourself), and no script can read or overwrite your clipboard on its own.

The reason is that Mercury cannot yet tell which frame of a page is asking. With the API on, a frame from another site inside the page (an advert, for example) would be treated like the page itself: it could put text on your clipboard shortly after you click, and it could read what you are pasting, such as a password you copied from the password manager. The API will be offered once the engine can tell the frames apart.

## Proxy servers

On macOS, Mercury uses the proxies set in **System Settings > Network > (your network) > Details > Proxies**, read when Mercury starts; a change takes effect at the next start. The `http_proxy`, `https_proxy` and `no_proxy` environment variables, if set, are used instead (on Linux they are the only source).

Used:

- **Web proxy (HTTP)** and **Secure web proxy (HTTPS)**, with the list of hosts and domains that bypass them. `localhost` and `127.0.0.1` always bypass the proxy.

Not used:

- **Automatic proxy configuration** (a PAC file) and **Auto proxy discovery** (WPAD). If your network depends on them, set the web proxies by hand.
- **SOCKS proxy.** With only a SOCKS proxy set, Mercury connects **directly**, not through it.
- **Exclude simple hostnames**, and bypass entries with a wildcard in the middle (such as `www.*.example`).
- **Proxies that ask for a password.** Mercury cannot prompt for one; the page fails with a connection error. A user name and password in `http_proxy` (`http://user:password@host:port`) do work.

Mercury sends plain `http://` addresses through the proxy with `CONNECT` as well, so a proxy that allows `CONNECT` only to port 443 refuses them. Mercury writes a warning to its log at start when the system asks for something it does not use.

**View source** fetches the page again with the same three proxy settings, and never goes around a proxy that applies to the address: if the proxy cannot fetch it, the source page says so. Unlike the pages, that fetch sends a plain `http://` address to the proxy as an ordinary proxy request, not with `CONNECT`.

## Reporting a security problem

Don't put exploit details in a public issue. Contact the maintainer through the GitHub profile linked from the repository first, so the problem can be handled privately and passed on to Servo or a dependency when it belongs there.
