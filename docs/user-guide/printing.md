---
title: Printing
description: Print a page with ⌘P or the File menu, save it as a PDF, choose paper and pages, and save a full-page screenshot.
---

# Printing

## Printing a page

Press **⌘P** (or **File ▸ Print…**) to open the Print window for the page you are looking at. A
page can also ask to print itself (`window.print()`); a second request while the window is open
only brings it forward.

The Print window shows the pages on the left and the options on the right:

- **Destination**: Save as PDF, or a printer (Print…).
- **Pages**: All, or ranges such as `1-3, 5, 8-`.
- **Copies**: 1 to 99.
- **Paper size**: A4, Letter, Legal, A3, A5 or Tabloid (A4 by default; Letter where your locale is US, Canada, Mexico and other Letter countries).
- **Orientation**: portrait or landscape.
- **Margins**: default (10 mm), none, or minimum (5 mm).
- **Scale**: 50% to 200%.

Changing paper, orientation, margins or scale lays the page out again at the new width after a
short pause; changing the destination, pages or copies does not.

The pages are pictures of the page as it looks on screen. **Text in the PDF cannot be selected
or searched**; that is what the line under the options says. While the pages are being prepared,
the window says **Preparing…** and only Cancel works.

**Save as PDF…** asks where to save, suggesting a name from the page's title (in your Downloads
folder). **Print…** on macOS opens the system print panel, which is also the preview and can
itself save a PDF; on Linux the job goes to CUPS.

Printing does not change the tab: the page is put back at its size, zoom and scroll position when
the print ends, also after an error or when you cancel. The page gets the usual `beforeprint` and
`afterprint` events.

## Saving a full-page screenshot

**File ▸ Save Full-Page Screenshot…** saves the whole page, not just the visible part, as a PNG
at the tab's width. Very tall pages are cut at a height limit and the log says so. A page with
sticky headers repeats them in every part of the picture (they are drawn where the screen would
show them).
