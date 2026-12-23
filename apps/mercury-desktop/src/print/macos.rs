// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// SPDX-FileCopyrightText: 2026 Mrinal Joshi and the Mercury Browser contributors

//! The macOS print panel: an `NSPrintOperation` whose view draws the generated PDF with
//! CoreGraphics (`CGPDFDocument`, `CGContextDrawPDFPage`), never PDFKit. The panel is the
//! preview and chooses the printer (and offers "Save as PDF" itself).
//!
//! Only the pure parts are tested here; the panel itself is hands-on only
//! (`sdd/deferred-hands-on.md`, section H, H3): no test opens it.

use std::path::Path;

use mercury_print::backend::{PrintError, PrintJob, PrinterInfo};
use mercury_print::paper::MarginPreset;
use mercury_print::paper::{Orientation, PaperSize};
use mercury_print::ranges::PageSelection;
use mercury_print::setup::PageSetup;
use objc2::rc::Retained;
use objc2::runtime::Bool;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSGraphicsContext, NSPaperOrientation, NSPrintInfo, NSPrintOperation, NSView};
use objc2_core_foundation::CFURL;
use objc2_core_graphics::{CGContext, CGPDFBox, CGPDFDocument, CGPDFPage};
use objc2_foundation::{NSInteger, NSRange, NSRect, NSSize, NSString, NSUInteger};

use super::{PanelOutcome, Printing};

/// The PDF printing of macOS: one `NSPrintOperation` per job.
pub(super) struct MacPrintPanel;

impl Printing for MacPrintPanel {
    fn printers(&self) -> Vec<PrinterInfo> {
        // The panel lists the printers itself, and chooses one.
        Vec::new()
    }

    fn print(&self, job: PrintJob) -> Result<(), PrintError> {
        self.panel(job).map(|_| ())
    }

    fn panel(&self, job: PrintJob) -> Result<PanelOutcome, PrintError> {
        let Some(mtm) = MainThreadMarker::new() else {
            return Err(PrintError::Failed(
                "the print panel can only be shown on the main thread".to_owned(),
            ));
        };
        let document = pdf_document(&job.pdf)?;
        // The PDF holds exactly the selected pages, in selection order: the controller writes
        // only `selection.pages()` (`PrintController::pdf_bytes`). The view therefore prints the
        // document as it is; applying the selection again would print the wrong pages.
        let pages = CGPDFDocument::number_of_pages(Some(&document));
        let view = PdfPagesView::new(mtm, document, pages);
        let _ = mtm;
        let print_info = NSPrintInfo::sharedPrintInfo();
        let (width, height) = job.setup.page_points();
        print_info.setPaperSize(NSSize {
            width: f64::from(width),
            height: f64::from(height),
        });
        print_info.setOrientation(match job.setup.orientation {
            Orientation::Portrait => NSPaperOrientation::Portrait,
            Orientation::Landscape => NSPaperOrientation::Landscape,
        });
        let imageable = print_info.imageablePageBounds();
        view.setFrame(imageable);
        let operation = NSPrintOperation::printOperationWithView_printInfo(&view, &print_info);
        operation.setShowsPrintPanel(true);
        operation.setShowsProgressPanel(true);
        if !job.title.is_empty() {
            let title = NSString::from_str(&job.title);
            operation.setJobTitle(Some(&title));
        }
        // The panel runs modally; it is what the user asked for, and the answer arrives when
        // it closes. (A sheet would need a delegate object and a selector; this is its effect.)
        let printed = operation.runOperation();
        Ok(if printed {
            PanelOutcome::Printed
        } else {
            PanelOutcome::Cancelled
        })
    }

    fn print_pdf_original(&self, path: &Path) -> Result<PanelOutcome, PrintError> {
        let document = pdf_document(path)?;
        let pages = CGPDFDocument::number_of_pages(Some(&document));
        let title = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.panel(PrintJob {
            pdf: path.to_path_buf(),
            title,
            copies: 1,
            selection: PageSelection::all(pages),
            setup: PageSetup {
                paper: PaperSize::A4,
                orientation: Orientation::Portrait,
                margins: MarginPreset::Default,
                scale_percent: 100,
            },
            printer: None,
        })
    }
}

/// Opens a PDF file.
fn pdf_document(
    path: &Path,
) -> Result<objc2_core_foundation::CFRetained<CGPDFDocument>, PrintError> {
    let url = CFURL::from_file_path(path)
        .ok_or_else(|| PrintError::Failed(format!("{} is not a file path", path.display())))?;
    CGPDFDocument::with_url(Some(&*url))
        .ok_or_else(|| PrintError::Failed(format!("{} is not a PDF", path.display())))
}

/// Places a PDF page of `page` points inside an imageable area of `area` points: the scale that
/// keeps its aspect, and the offset that centres it.
pub(super) fn fit_page(page: (f64, f64), area: (f64, f64)) -> (f64, f64, f64) {
    let (page_width, page_height) = page;
    let (area_width, area_height) = area;
    if page_width <= 0.0 || page_height <= 0.0 || area_width <= 0.0 || area_height <= 0.0 {
        return (1.0, 0.0, 0.0);
    }
    let scale = (area_width / page_width).min(area_height / page_height);
    let x = (area_width - page_width * scale) / 2.0;
    let y = (area_height - page_height * scale) / 2.0;
    (scale, x, y)
}

/// The PDF page number (from 1) the n-th page printed (from 1) shows: the PDF handed to the
/// panel already holds exactly the selected pages, in selection order, so the mapping is the
/// identity within the document - never the original page number.
pub(super) fn pdf_page(printed: usize, pages: usize) -> Option<usize> {
    (1..=pages).contains(&printed).then_some(printed)
}

struct Ivars {
    document: objc2_core_foundation::CFRetained<CGPDFDocument>,
    /// The PDF's page count: the selected pages, already filtered.
    pages: usize,
}

define_class!(
    // SAFETY: NSView may be subclassed; the subclass has plain Rust ivars (dropped by the
    // generated dealloc), no extra threading rules beyond AppKit's main thread, and no `Drop`.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "MercuryPdfPagesView"]
    #[ivars = Ivars]
    struct PdfPagesView;

    impl PdfPagesView {
        // SAFETY: the signature is NSView's `- (BOOL)knowsPageRange:(NSRangePointer)range`.
        #[unsafe(method(knowsPageRange:))]
        fn knows_page_range(&self, range: *mut NSRange) -> Bool {
            let pages = self.ivars().pages as NSUInteger;
            if pages == 0 {
                return Bool::NO;
            }
            // SAFETY: AppKit passes a valid, writable NSRange pointer.
            unsafe {
                range.write(NSRange {
                    location: 1,
                    length: pages,
                });
            }
            Bool::YES
        }

        // SAFETY: the signature is NSView's `- (NSRect)rectForPage:(NSInteger)page`.
        #[unsafe(method(rectForPage:))]
        fn rect_for_page(&self, _page: NSInteger) -> NSRect {
            self.bounds()
        }

        // SAFETY: the signature is NSView's `- (void)drawRect:(NSRect)rect`.
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let Some(operation) = NSPrintOperation::currentOperation(MainThreadMarker::from(self))
            else {
                return;
            };
            let printed = operation.currentPage().max(1) as usize;
            let Some(pdf_page) = pdf_page(printed, self.ivars().pages) else {
                return;
            };
            let Some(page) = CGPDFDocument::page(Some(&*self.ivars().document), pdf_page) else {
                return;
            };
            let Some(context) = NSGraphicsContext::currentContext() else {
                return;
            };
            let context = context.CGContext();
            draw_page(&context, &page, self.bounds().size);
        }
    }
);

/// Draws `page` fitted and centred in `area`.
fn draw_page(context: &CGContext, page: &CGPDFPage, area: NSSize) {
    let media = CGPDFPage::box_rect(Some(page), CGPDFBox::MediaBox);
    let (scale, x, y) = fit_page(
        (media.size.width, media.size.height),
        (area.width, area.height),
    );
    CGContext::save_g_state(Some(context));
    CGContext::translate_ctm(Some(context), x, y);
    CGContext::scale_ctm(Some(context), scale, scale);
    CGContext::draw_pdf_page(Some(context), Some(page));
    CGContext::restore_g_state(Some(context));
}

impl PdfPagesView {
    fn new(
        mtm: MainThreadMarker,
        document: objc2_core_foundation::CFRetained<CGPDFDocument>,
        pages: usize,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars { document, pages });
        // SAFETY: NSView's designated initialiser, `- initWithFrame:`.
        unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_rect_fits_the_imageable_area() {
        // A square page in a wide area: centred horizontally, full height.
        assert_eq!(fit_page((100.0, 100.0), (200.0, 100.0)), (1.0, 50.0, 0.0));
        // A tall page in a short area: scaled to the height, centred horizontally.
        assert_eq!(fit_page((100.0, 400.0), (200.0, 200.0)), (0.5, 75.0, 0.0));
        // A4 in Letter's imageable area: the aspect is kept.
        // Height-limited here: the page is taller than the area is, relatively.
        let (scale, x, y) = fit_page((595.28, 841.89), (540.0, 720.0));
        assert!((scale - 720.0 / 841.89).abs() < 1e-9);
        assert!((x - (540.0 - 595.28 * scale) / 2.0).abs() < 1e-9);
        assert!(y.abs() < 1e-9);
        // Garbage sizes change nothing and never divide by zero.
        assert_eq!(fit_page((0.0, 10.0), (100.0, 100.0)), (1.0, 0.0, 0.0));
        assert_eq!(fit_page((10.0, 10.0), (0.0, 0.0)), (1.0, 0.0, 0.0));
    }

    #[test]
    fn the_pdf_already_holds_the_selection() {
        // "2-5" of a 6-page document is written as a 4-page PDF (original pages 2, 3, 4, 5),
        // so printed page n is PDF page n. Mapping through the selection again would print
        // originals 3, 4, 5 and a blank page.
        let selection = PageSelection::parse("2-5", 6).expect("a range");
        let pages = selection.pages().len();
        assert_eq!(pages, 4);
        assert_eq!(
            (1..=pages)
                .map(|printed| pdf_page(printed, pages))
                .collect::<Vec<_>>(),
            vec![Some(1), Some(2), Some(3), Some(4)]
        );
        assert_eq!(pdf_page(5, pages), None);
        assert_eq!(pdf_page(0, pages), None);
    }
}
