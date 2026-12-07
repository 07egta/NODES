//! In-memory paper-space layout, independent of the modelling camera and saved project.
//! Model coordinates are millimetres; sheet coordinates are millimetres from the lower left.
//! Output windows are masks on the physical sheet, never instructions to fit or rescale it.
//! The paper scene currently has no clipping/text primitives or file writers. A consumer must
//! honor the print window and each detail's clip, and use paper-sized annotation styles.

use crate::drawing_sheet::{DrawingBorderProfile, Sheet, SheetLayout};
use crate::drawing_view::{Scale, ViewFrame};
use crate::paper::{self, Prepared, Scene};
use crate::section::MAX_NUMBER;
use crate::title_block::{TitleBlock, TitleBlockLayout};
use crate::{Aabb2, Plane, Seg2, Vec2, Vec3};

pub const MAX_SHEETS: usize = 128;
pub const MAX_DETAILS_PER_SHEET: usize = 128;
const MIN_WINDOW_MM: f64 = 1e-6;
const POINTS_PER_MM: f64 = 72.0 / 25.4;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("drawing layout: {0}")]
pub struct Invalid(pub &'static str);

type Result<T> = std::result::Result<T, Invalid>;

fn require(ok: bool, reason: &'static str) -> Result<()> {
    if ok { Ok(()) } else { Err(Invalid(reason)) }
}

fn valid_rect(rect: Aabb2) -> bool {
    rect.min.is_finite() && rect.max.is_finite() && rect.size().x >= MIN_WINDOW_MM && rect.size().y >= MIN_WINDOW_MM
}

fn inside(outer: Aabb2, inner: Aabb2) -> bool {
    valid_rect(inner) && outer.contains(inner.min) && outer.contains(inner.max)
}

fn overlaps(a: Aabb2, b: Aabb2) -> bool {
    let intersection = a.intersection(&b);
    !intersection.is_empty() && intersection.size().x > 0.0 && intersection.size().y > 0.0
}

/// A rectangular detail with an explicit, immutable model-to-paper scale.
/// The clip is sheet-space; the centre is in the orthographic view's model plane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Detail {
    id: u64,
    clip_mm: Aabb2,
    centre_model_mm: Vec2,
    frame: ViewFrame,
}

impl Detail {
    pub fn new(id: u64, clip_mm: Aabb2, basis: Plane, scale: Scale, centre_model_mm: Vec2) -> Result<Self> {
        require(id != 0, "detail id must be nonzero")?;
        let limit = Vec2::new(paper::MAX_SIDE_MM, paper::MAX_SIDE_MM);
        require(inside(Aabb2 { min: Vec2::ZERO, max: limit }, clip_mm), "detail rectangle must be on paper")?;
        let frame = ViewFrame::new(basis, scale, centre_model_mm, clip_mm.center()).map_err(|e| Invalid(e.0))?;
        let detail = Self { id, clip_mm, centre_model_mm, frame };
        let window = detail.model_plane_window();
        require(
            [window.min, window.max].into_iter().all(|p| p.is_finite() && p.x.abs() <= MAX_NUMBER && p.y.abs() <= MAX_NUMBER)
                && !window.is_empty()
                && window.size().x > 0.0
                && window.size().y > 0.0,
            "detail model window exceeds precision or coordinate limits",
        )?;
        // Large translated model coordinates at high magnification can lose the paper offset.
        // Refuse such a frame rather than presenting a nominal scale with misplaced geometry.
        let tolerance = 1e-8_f64.min(clip_mm.size().x.min(clip_mm.size().y) * 1e-3);
        let map = frame.paper_map();
        require(
            map.apply(window.min).dist(clip_mm.min) <= tolerance && map.apply(window.max).dist(clip_mm.max) <= tolerance,
            "detail mapping loses paper-coordinate precision",
        )?;
        Ok(detail)
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn clip_mm(&self) -> Aabb2 {
        self.clip_mm
    }

    pub fn frame(&self) -> ViewFrame {
        self.frame
    }

    /// A larger or smaller paper rectangle changes the visible extent, never the scale.
    pub fn resized(&self, clip_mm: Aabb2) -> Result<Self> {
        Self::new(self.id, clip_mm, self.frame.basis(), self.frame.scale(), self.centre_model_mm)
    }

    /// View-plane coordinates, not a three-dimensional model bounding box.
    pub fn model_plane_window(&self) -> Aabb2 {
        let half = self.clip_mm.size() * (0.5 / self.frame.scale().factor());
        Aabb2 { min: self.centre_model_mm - half, max: self.centre_model_mm + half }
    }

    /// Projection alone does not clip: the consumer may need the outside endpoints for clipping.
    pub fn project_point(&self, p: Vec3) -> Result<Vec2> {
        require(p.is_finite() && [p.x, p.y, p.z].into_iter().all(|v| v.abs() <= MAX_NUMBER), "invalid model point")?;
        let q = self.frame.to_paper(p);
        require(q.is_finite(), "non-finite paper point")?;
        Ok(q)
    }

    /// Clip the centreline of an already projected straight model-plane segment to the detail.
    /// This is not curve tessellation or a stroke-outline clip; a writer still clips the ink.
    pub fn clip_line(&self, a: Vec2, b: Vec2) -> Result<Option<[Vec2; 2]>> {
        require(
            [a, b].into_iter().all(|p| p.is_finite() && p.x.abs() <= MAX_NUMBER && p.y.abs() <= MAX_NUMBER),
            "invalid model line",
        )?;
        let map = self.frame.paper_map();
        let (a, b) = (map.apply(a), map.apply(b));
        require(
            [a, b].into_iter().all(|p| p.is_finite() && p.x.abs() <= paper::MAX_COORDINATE_MM && p.y.abs() <= paper::MAX_COORDINATE_MM),
            "paper line exceeds scene coordinate limits",
        )?;
        let delta = b - a;
        let mut enter: f64 = 0.0;
        let mut leave: f64 = 1.0;
        for (start, direction, min, max) in [
            (a.x, delta.x, self.clip_mm.min.x, self.clip_mm.max.x),
            (a.y, delta.y, self.clip_mm.min.y, self.clip_mm.max.y),
        ] {
            if direction == 0.0 {
                if start < min || start > max {
                    return Ok(None);
                }
            } else {
                let t0 = (min - start) / direction;
                let t1 = (max - start) / direction;
                enter = enter.max(t0.min(t1));
                leave = leave.min(t0.max(t1));
                if enter >= leave {
                    return Ok(None);
                }
            }
        }
        // Clamp only roundoff at the boundary; never change the view scale.
        let at = |t: f64| {
            let p = a + delta * t;
            Vec2::new(p.x.clamp(self.clip_mm.min.x, self.clip_mm.max.x), p.y.clamp(self.clip_mm.min.y, self.clip_mm.max.y))
        };
        let (from, to) = (at(enter), at(leave));
        Ok((from != to).then_some([from, to]))
    }

    /// Map an already projected model-plane curve using the existing exact similarity.
    /// Stroke width is a physical paper width and is deliberately not multiplied by the scale.
    /// The result is not clipped and must not be emitted without the detail clip.
    pub fn project_stroke(&self, path: &[Seg2], closed: bool, width_mm: f64) -> Result<paper::Item> {
        require(!path.is_empty() && path.len() <= paper::MAX_RECORDS - 2, "invalid stroke piece count")?;
        require(width_mm.is_finite() && width_mm > 0.0 && width_mm <= paper::MAX_LINE_MM, "invalid paper stroke width")?;
        let mut mapped = Vec::with_capacity(path.len());
        for seg in path {
            seg.check(MAX_NUMBER).map_err(Invalid)?;
            let q = self.frame.seg_to_paper(seg);
            q.check(paper::MAX_COORDINATE_MM).map_err(Invalid)?;
            mapped.push(q);
        }
        require(mapped.windows(2).all(|w| w[0].end().dist(w[1].start()) <= crate::EPS), "disconnected paper stroke")?;
        if closed {
            require(mapped.first().zip(mapped.last()).is_some_and(|(a, b)| a.start().dist(b.end()) <= crate::EPS), "open closed stroke")?;
        }
        Ok(paper::Item::Stroke { path: mapped, closed, width_mm })
    }
}

/// Convert an already validated rectangle into an exact paper-space outline.
fn outline(rect: Aabb2, width_mm: f64) -> paper::Item {
    let corners = [rect.min, Vec2::new(rect.max.x, rect.min.y), rect.max, Vec2::new(rect.min.x, rect.max.y), rect.min];
    let path = corners.windows(2).map(|w| Seg2::Line { a: w[0], b: w[1] }).collect();
    paper::Item::Stroke { path, closed: true, width_mm }
}

/// Print only the selected area, keeping the full sheet's media dimensions and 1:1 paper units.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum PrintRange {
    #[default]
    EntireSheet,
    DrawingArea,
    Window(Aabb2),
}

fn resolve_range(range: PrintRange, layout: &SheetLayout) -> Result<Aabb2> {
    let window = match range {
        PrintRange::EntireSheet => layout.sheet_border,
        PrintRange::DrawingArea => layout.drawing_border,
        PrintRange::Window(window) => window,
    };
    require(inside(layout.sheet_border, window), "print window must be a nonempty rectangle within the sheet")?;
    Ok(window)
}

/// A page owns its border/title definition's resolved layout and ordered details.
/// The ID is independent of the page's position in a book.
#[derive(Clone, Debug)]
pub struct SheetPage {
    id: u64,
    sheet: Sheet,
    layout: SheetLayout,
    title: Option<TitleBlockLayout>,
    details: Vec<Detail>,
    print_range: PrintRange,
}

impl SheetPage {
    pub fn new(id: u64, sheet: Sheet, border: &DrawingBorderProfile, title: Option<&TitleBlock>) -> Result<Self> {
        require(id != 0, "sheet id must be nonzero")?;
        let layout = border.layout(&sheet).map_err(|e| Invalid(e.0))?;
        let title = title.map(|block| block.layout(&layout)).transpose().map_err(|e| Invalid(e.0))?;
        Ok(Self { id, sheet, layout, title, details: Vec::new(), print_range: PrintRange::EntireSheet })
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn sheet(&self) -> Sheet {
        self.sheet
    }

    pub fn layout(&self) -> &SheetLayout {
        &self.layout
    }

    pub fn title(&self) -> Option<&TitleBlockLayout> {
        self.title.as_ref()
    }

    /// Actual closed border stroke in the existing paper scene's native item type.
    /// The other marks/labels remain available through layout(); this is just the outline.
    pub fn drawing_border_stroke(&self) -> paper::Item {
        outline(self.layout.drawing_border, self.layout.drawing_border_line_mm)
    }

    /// Title block outline only; cells, labels and value boxes remain in title().
    pub fn title_outline_stroke(&self) -> Option<paper::Item> {
        self.title.as_ref().map(|t| outline(t.outline, t.outline_line_mm))
    }

    pub fn details(&self) -> &[Detail] {
        &self.details
    }

    pub fn print_range(&self) -> PrintRange {
        self.print_range
    }

    pub fn set_print_range(&mut self, range: PrintRange) -> Result<()> {
        resolve_range(range, &self.layout)?;
        self.print_range = range;
        Ok(())
    }

    fn validate_detail(&self, detail: &Detail) -> Result<()> {
        require(inside(self.layout.drawing_border, detail.clip_mm), "detail must fit inside drawing border")?;
        require(self.title.as_ref().is_none_or(|t| !overlaps(t.outline, detail.clip_mm)), "detail overlaps title block")
    }

    pub fn add_detail(&mut self, detail: Detail) -> Result<()> {
        require(self.details.len() < MAX_DETAILS_PER_SHEET, "too many details")?;
        require(!self.details.iter().any(|d| d.id == detail.id), "duplicate detail id")?;
        self.validate_detail(&detail)?;
        self.details.push(detail);
        Ok(())
    }

    pub fn replace_detail(&mut self, detail: Detail) -> Result<()> {
        let index = self.details.iter().position(|d| d.id == detail.id).ok_or(Invalid("unknown detail id"))?;
        self.validate_detail(&detail)?;
        self.details[index] = detail;
        Ok(())
    }

    pub fn remove_detail(&mut self, id: u64) -> Result<Detail> {
        let index = self.details.iter().position(|d| d.id == id).ok_or(Invalid("unknown detail id"))?;
        Ok(self.details.remove(index))
    }

    /// Atomic page resize/reorientation: reject if an existing view or print window no longer
    /// fits. Do not move a view, reset its scale, or silently discard the previous configuration.
    pub fn reconfigure(&mut self, sheet: Sheet, border: &DrawingBorderProfile, title: Option<&TitleBlock>) -> Result<()> {
        let mut candidate = Self::new(self.id, sheet, border, title)?;
        candidate.set_print_range(self.print_range)?;
        for detail in &self.details {
            candidate.add_detail(*detail)?;
        }
        *self = candidate;
        Ok(())
    }

    /// Validate an existing paper scene against this physical sheet, without cloning it.
    /// The consumer is responsible for constructing scene contents and honoring both clip levels.
    /// This does not claim that a PDF/SVG writer or text layout engine exists.
    pub fn prepare_output<'a>(&'a self, scene: &'a Scene) -> Result<PreparedPage<'a>> {
        require(scene.size_mm == self.layout.sheet_border.size(), "scene size differs from physical sheet size")?;
        let prepared = scene.prepare().map_err(|e| Invalid(e.0))?;
        Ok(PreparedPage { page: self, scene: prepared, print_window_mm: resolve_range(self.print_range, &self.layout)? })
    }
}

/// Writer-facing borrowed contract, deliberately not an encoder.
#[derive(Clone, Copy, Debug)]
pub struct PreparedPage<'a> {
    page: &'a SheetPage,
    scene: Prepared<'a>,
    print_window_mm: Aabb2,
}

impl<'a> PreparedPage<'a> {
    pub fn page(&self) -> &'a SheetPage {
        self.page
    }

    pub fn scene(&self) -> Prepared<'a> {
        self.scene
    }

    pub fn print_window_mm(&self) -> Aabb2 {
        self.print_window_mm
    }

    /// SVG physical width/height and viewBox units use these millimetres at 1:1.
    pub fn size_mm(&self) -> Vec2 {
        self.scene.size_mm()
    }

    /// PDF media box dimensions in points (72 per inch); no fit-to-page factor.
    pub fn size_pt(&self) -> Vec2 {
        self.size_mm() * POINTS_PER_MM
    }
}

/// Bounded ordered sheet collection. No persistence or shared model mutation.
#[derive(Clone, Debug, Default)]
pub struct LayoutBook {
    pages: Vec<SheetPage>,
}

impl LayoutBook {
    pub fn pages(&self) -> &[SheetPage] {
        &self.pages
    }

    pub fn page(&self, id: u64) -> Option<&SheetPage> {
        self.pages.iter().find(|p| p.id == id)
    }

    /// Replace only an existing ID. Unlike returning a mutable page reference, this cannot
    /// introduce another page's ID by assignment through that reference.
    pub fn replace_page(&mut self, page: SheetPage) -> Result<()> {
        let index = self.pages.iter().position(|p| p.id == page.id).ok_or(Invalid("unknown sheet id"))?;
        self.pages[index] = page;
        Ok(())
    }

    pub fn push(&mut self, page: SheetPage) -> Result<()> {
        require(self.pages.len() < MAX_SHEETS, "too many sheets")?;
        require(self.page(page.id).is_none(), "duplicate sheet id")?;
        self.pages.push(page);
        Ok(())
    }

    pub fn remove(&mut self, id: u64) -> Result<SheetPage> {
        let index = self.pages.iter().position(|p| p.id == id).ok_or(Invalid("unknown sheet id"))?;
        Ok(self.pages.remove(index))
    }

    /// Move to the final zero-based index, preserving stable IDs.
    pub fn move_page(&mut self, id: u64, index: usize) -> Result<()> {
        require(index < self.pages.len(), "page index out of range")?;
        let page = self.remove(id)?;
        self.pages.insert(index, page);
        Ok(())
    }

    /// Explicit ordered print selection; reject duplicate and unknown sheet IDs.
    /// No partial selection is returned on error.
    pub fn select(&self, ids: &[u64]) -> Result<Vec<&SheetPage>> {
        require(!ids.is_empty() && ids.len() <= self.pages.len(), "invalid sheet selection count")?;
        let mut pages = Vec::with_capacity(ids.len());
        for &id in ids {
            require(!pages.iter().any(|p: &&SheetPage| p.id == id), "duplicate selected sheet")?;
            pages.push(self.page(id).ok_or(Invalid("unknown selected sheet"))?);
        }
        Ok(pages)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing_sheet::{Orientation, PaperSize, SheetSize};
    use crate::drawing_view::NamedView;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Aabb2 {
        Aabb2 { min: Vec2::new(x, y), max: Vec2::new(x + w, y + h) }
    }

    fn sheet(size: PaperSize) -> Sheet {
        Sheet::standard(size, Orientation::Landscape)
    }

    fn page(id: u64, size: PaperSize) -> SheetPage {
        SheetPage::new(id, sheet(size), &DrawingBorderProfile::iso(), None).unwrap()
    }

    fn detail(id: u64, clip: Aabb2, denominator: f64) -> Detail {
        Detail::new(id, clip, NamedView::Top.basis(), Scale::new(1.0, denominator).unwrap(), Vec2::ZERO).unwrap()
    }

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-9, "{a} != {b}");
    }

    #[test]
    fn fixed_scale_and_paper_width_are_independent_of_detail_size() {
        let d = detail(1, rect(20.0, 30.0, 100.0, 80.0), 10.0);
        let a = d.project_point(Vec3::ZERO).unwrap();
        let b = d.project_point(Vec3::new(500.0, 0.0, 0.0)).unwrap();
        assert_eq!(a, Vec2::new(70.0, 70.0));
        near(a.dist(b), 50.0);
        assert_eq!(d.model_plane_window().size(), Vec2::new(1000.0, 800.0));
        let larger = d.resized(rect(20.0, 30.0, 200.0, 100.0)).unwrap();
        assert_eq!(larger.frame().scale(), d.frame().scale());
        near(larger.project_point(Vec3::ZERO).unwrap().dist(larger.project_point(Vec3::new(500.0, 0.0, 0.0)).unwrap()), 50.0);
        let line = Seg2::Line { a: Vec2::ZERO, b: Vec2::new(500.0, 0.0) };
        for denominator in [1.0, 10.0, 100.0] {
            let view = detail(2, rect(20.0, 30.0, 100.0, 80.0), denominator);
            let stroke = view.project_stroke(&[line], false, 0.35).unwrap();
            assert!(matches!(stroke, paper::Item::Stroke { .. }));
            if let paper::Item::Stroke { path, width_mm, .. } = stroke {
                near(path[0].length(), 500.0 / denominator);
                near(width_mm, 0.35);
            }
        }
    }

    #[test]
    fn paper_media_sizes_and_windows_keep_scale_a4_to_a0() {
        for (size, w, h) in [
            (PaperSize::A4, 297.0, 210.0),
            (PaperSize::A3, 420.0, 297.0),
            (PaperSize::A2, 594.0, 420.0),
            (PaperSize::A1, 841.0, 594.0),
            (PaperSize::A0, 1189.0, 841.0),
            (PaperSize::ArchE, 1219.2, 914.4),
        ] {
            let mut p = page(1, size);
            let scene = Scene {
                size_mm: p.layout().sheet_border.size(),
                groups: vec![paper::Group { object: 1, kind: paper::ObjectKind::DrawingBorder, items: vec![p.drawing_border_stroke()] }],
            };
            p.set_print_range(PrintRange::DrawingArea).unwrap();
            let out = p.prepare_output(&scene).unwrap();
            assert_eq!(out.scene().groups().len(), 1);
            near(out.size_mm().x, w);
            near(out.size_mm().y, h);
            near(out.size_pt().x, w * 72.0 / 25.4);
            near(out.size_pt().y, h * 72.0 / 25.4);
            near(out.print_window_mm().size().x, w - 20.0);
            near(out.print_window_mm().size().y, h - 20.0);
            p.set_print_range(PrintRange::Window(rect(20.0, 20.0, 50.0, 60.0))).unwrap();
            let cropped = p.prepare_output(&scene).unwrap();
            assert_eq!(cropped.size_mm(), scene.size_mm);
            assert_eq!(cropped.print_window_mm(), rect(20.0, 20.0, 50.0, 60.0));
        }
        let custom = Sheet { size: SheetSize::Custom { sides_mm: [1200.0, 2400.0] }, orientation: Orientation::Landscape };
        let p = SheetPage::new(1, custom, &DrawingBorderProfile::iso(), None).unwrap();
        assert_eq!(p.layout().sheet_border.size(), Vec2::new(2400.0, 1200.0));
    }

    #[test]
    fn reconfigure_and_invalid_inputs_leave_previous_layout_intact() {
        let mut p = page(7, PaperSize::A3);
        let d = detail(1, rect(280.0, 40.0, 80.0, 100.0), 20.0);
        p.add_detail(d).unwrap();
        assert!(p.add_detail(d).is_err());
        assert!(p.add_detail(detail(2, rect(0.0, 0.0, 30.0, 30.0), 1.0)).is_err());
        assert!(p.set_print_range(PrintRange::Window(rect(400.0, 10.0, 30.0, 20.0))).is_err());
        assert_eq!(p.print_range(), PrintRange::EntireSheet);
        assert!(p.reconfigure(sheet(PaperSize::A4), &DrawingBorderProfile::iso(), None).is_err());
        assert_eq!(p.sheet(), sheet(PaperSize::A3));
        assert_eq!(p.details(), &[d]);
        p.reconfigure(sheet(PaperSize::A2), &DrawingBorderProfile::iso(), None).unwrap();
        assert_eq!(p.details(), &[d]);
        assert!(p.prepare_output(&Scene { size_mm: Vec2::new(297.0, 210.0), groups: Vec::new() }).is_err());
        assert!(Detail::new(3, rect(f64::NAN, 10.0, 10.0, 10.0), NamedView::Top.basis(), d.frame().scale(), Vec2::ZERO).is_err());
        assert!(d.project_point(Vec3::new(f64::INFINITY, 0.0, 0.0)).is_err());
        assert!(d.project_stroke(&[], false, 0.35).is_err());
    }

    #[test]
    fn title_block_and_border_use_existing_layout_and_physical_strokes() {
        let title = TitleBlock { size_mm: Vec2::new(80.0, 25.0), outline_line_mm: 0.5, cell_line_mm: 0.25, cells: Vec::new() };
        let mut p = SheetPage::new(1, sheet(PaperSize::A4), &DrawingBorderProfile::iso(), Some(&title)).unwrap();
        assert_eq!(p.title().unwrap().outline, rect(207.0, 10.0, 80.0, 25.0));
        assert!(p.add_detail(detail(1, rect(200.0, 20.0, 50.0, 50.0), 10.0)).is_err());
        p.add_detail(detail(2, rect(30.0, 30.0, 80.0, 80.0), 10.0)).unwrap();
        let scene = Scene {
            size_mm: p.layout().sheet_border.size(),
            groups: vec![
                paper::Group { object: 1, kind: paper::ObjectKind::DrawingBorder, items: vec![p.drawing_border_stroke()] },
                paper::Group { object: 2, kind: paper::ObjectKind::TitleBlock, items: vec![p.title_outline_stroke().unwrap()] },
            ],
        };
        assert_eq!(p.prepare_output(&scene).unwrap().scene().groups().len(), 2);
    }

    #[test]
    fn detail_line_clips_at_fixed_scale_without_turning_outside_lines_into_ink() {
        let d = detail(1, rect(20.0, 30.0, 100.0, 80.0), 10.0);
        let clipped = d.clip_line(Vec2::new(-1000.0, 0.0), Vec2::new(1000.0, 0.0)).unwrap().unwrap();
        assert_eq!(clipped, [Vec2::new(20.0, 70.0), Vec2::new(120.0, 70.0)]);
        let reversed = d.clip_line(Vec2::new(1000.0, 0.0), Vec2::new(-1000.0, 0.0)).unwrap().unwrap();
        assert_eq!(reversed, [clipped[1], clipped[0]]);
        assert!(d.clip_line(Vec2::new(-1000.0, 500.0), Vec2::new(1000.0, 500.0)).unwrap().is_none());
        assert!(d.clip_line(Vec2::ZERO, Vec2::ZERO).unwrap().is_none());
        assert!(d.clip_line(Vec2::new(f64::NAN, 0.0), Vec2::ZERO).is_err());
    }

    #[test]
    fn book_selection_is_stable_ordered_bounded_and_atomic() {
        let mut book = LayoutBook::default();
        book.push(page(5, PaperSize::A4)).unwrap();
        book.push(page(9, PaperSize::A0)).unwrap();
        assert!(book.push(page(5, PaperSize::A3)).is_err());
        assert!(book.replace_page(page(6, PaperSize::A3)).is_err());
        book.replace_page(page(5, PaperSize::A3)).unwrap();
        assert_eq!(book.pages()[0].sheet(), sheet(PaperSize::A3));
        assert!(book.select(&[5, 5]).is_err());
        assert!(book.select(&[5, 99]).is_err());
        assert!(book.select(&[]).is_err());
        book.move_page(9, 0).unwrap();
        assert_eq!(book.pages()[0].id(), 9);
        let selected = book.select(&[5, 9]).unwrap();
        assert_eq!(selected.iter().map(|p| p.id()).collect::<Vec<_>>(), [5, 9]);
        assert!(book.move_page(5, 2).is_err());
        assert_eq!(book.pages()[1].id(), 5);
        for id in 10..136 {
            book.push(page(id, PaperSize::A4)).unwrap();
        }
        assert_eq!(book.pages().len(), MAX_SHEETS);
        assert!(book.push(page(999, PaperSize::A4)).is_err());
    }
}
