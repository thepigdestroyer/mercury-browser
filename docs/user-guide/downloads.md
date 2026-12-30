---
title: Downloads
description: Save links, images and pages, find your downloads, and what Mercury does with files the engine cannot show.
---

# Downloads

## Saving files

- **Save page as…** (Cmd+S on macOS, Ctrl+S elsewhere) saves the page's HTML as the site
  serves it. Images, style sheets and scripts are not saved with it.
- **⌥-click (Option-click) a link** downloads what it points at instead of opening it, like
  "Save link as…" would.
- Files go to your Downloads folder. Mercury picks the name from the site's answer and never
  replaces a file that is already there: it adds a number instead.
- On macOS, every downloaded file carries the usual "downloaded from the internet" mark, so the
  system asks before opening a program for the first time.

## The downloads list

- The ↓ button appears in the toolbar once something has been downloaded in this session. While
  files are arriving it shows a progress ring, and a dot means something started or finished
  since you last looked.
- Click it, or press Cmd+Shift+J (Ctrl+J elsewhere), to see your recent downloads. From there
  you can:
  - open a file, or show it in Finder;
  - cancel a download, resume an interrupted one, or try again;
  - remove an entry, or clear the whole list.
- Programs, installers, scripts, web pages and shortcut files get no "Open" button, only "Show
  in Finder", so a download is never one click away from running.
- **Drag a finished download out of the list** to Finder or another application to move or copy
  the file there (macOS). Only a file that is still the one downloaded can be dragged.
- If you quit while files are still downloading, Mercury asks first. Downloads stopped this way
  can be resumed the next time you open Mercury, if the site allows it.
- Settings, Downloads chooses when finished entries leave the list: manually (the default),
  after a day, or when Mercury quits.

## Warnings

Mercury warns about a download before you keep it when something is wrong:

- **Dangerous files** can run code or install software: applications, installers, scripts,
  and files that open an address (`.app`, `.pkg`, `.exe`, `.sh`, `.webloc`…). The entry shows
  **Keep** and **Discard** instead of Open; keeping it lets you open or show it. A file type is
  never opened from the list while it can run code.
- **Insecure sources** are plain `http:` addresses (not `https:`), where the file could be
  changed on the way. Local addresses (`localhost`, `127.0.0.1`) are not warned about. The
  entry says so; you can still keep the file.
- **Known dangerous sites** come from the online safety lists (see Settings, Online
  services), when they are turned on: the entry says why the file was flagged.

A page that starts a download on its own gets the same warnings on its bar, where Keep and
Discard replace Download and Block.

## What to do with each file type

Settings, Downloads lists what to do with a file type (`type/subtype`, or a whole group such
as `image/*`): **Ask** shows the bar before it is fetched, **Save** downloads it (the default),
and **Open** opens it when it has finished. A type that can run code is never opened
automatically; PDF files follow the PDF files setting instead.

## Files the engine cannot show

Mercury's engine, Servo, does not download files itself. When a link leads to a file it cannot
display (a ZIP archive, an installer), Mercury notices, goes back to the page you were
on, and fetches the file again itself. The file's address is not kept in your history, and
Forward does not lead to it:

- **If you clicked the link or typed the address,** the file downloads straight away.
- **If the page started it on its own,** a bar at the top of the page asks: "<site> wants to
  download <file>", with **Download**, **Block** (no more downloads started by that site for the
  rest of the session) and **Not now**. A page in a background tab cannot start a download at
  all.
- **Some downloads cannot be saved:**
  - files sent in answer to a form (a POST), because Mercury cannot send the form again;
  - files made by the page itself (`blob:` and `data:` addresses).

  The downloads list says so.
- **PDF files are the exception.** They open in the tab, in Mercury's own PDF viewer (see
  [PDF viewer](pdf-viewer.md)), and the tab stays on the PDF's address. Settings, Downloads, **PDF
  files** changes that:
  - **Open in Mercury Browser** (the default);
  - **Open in the system's PDF app** saves the file in your Downloads folder and opens it in
    Preview, or whatever app you chose for PDFs. It does so only when you clicked the link or typed
    the address, never for a page that started it on its own, and never when Mercury is run for a
    screenshot or in the background;
  - **Download** saves a PDF like any other file.

  A site that sends a PDF as a file to save (a `Content-Disposition: attachment` header) is always
  downloaded. If the viewer is not available (its PDF library is missing), PDFs behave as the second
  choice. PDFs from a form's POST, and `blob:` and `data:` PDFs, cannot be opened, as for other
  files.
- **Links that work only once** (some download tokens and expiring links) may fail, because the
  file is fetched a second time. The list then says "The site did not send the file again;
  download it from the page".

!!! note "Files are transferred twice for now"
    The engine has already fetched the whole file by the time Mercury notices it, and that copy
    is thrown away; Mercury then fetches it again. A large download therefore uses twice the
    bandwidth. Fixing this needs a change inside the engine, which is planned.
    A PDF shown in the viewer is fetched again the same way, into a private copy (not listed
    here, and limited to 512 MiB) that is removed when you close the tab, leave the page or quit.

Files of types the engine *can* show (text, images) open in the tab even when the site marks
them as downloads. To save one, use **Save page as…**.
