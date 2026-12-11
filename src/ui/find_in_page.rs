//! Chrome-style Find-in-Page.
//!
//! Searches the currently visible page (the `CentralPanel` plus the Missions
//! `LeftRail`), highlights every match in place behind the text glyphs, and
//! offers a sleek non-modal floating bar (`Cmd+F` / `Ctrl+F`) with live match
//! counting, next/prev navigation, and auto-scrolling to off-screen matches.
//!
//! Architecture:
//! - [`FindInPageState`] is plain app state (query, matches, active index).
//! - [`begin_frame`] publishes per-pass temp data (scan intent + registries).
//! - [`searchable_scroll_area`] wraps the page's `ScrollArea`s: during a full
//!   discovery scan it expands the clip rect along the scroll axis so off-screen
//!   text paints (and is therefore discoverable), then restores the clip and
//!   clamps the painted shapes back to the real viewport before returning.
//! - [`finish_frame`] runs after the page renders each pass: on the scan pass it
//!   collects the complete ordered match list and requests a discard so the very
//!   next pass re-renders with 100% normal clip rects; on normal passes it
//!   injects the yellow/orange highlight shapes behind matching text, paints
//!   scrollbar tick marks, and schedules auto-scrolling to the active match.

use egui::epaint::{RectShape, TextShape};
use egui::layers::ShapeIdx;
use egui::scroll_area::ScrollAreaOutput;
use egui::text::CharIndex;
use egui::text_edit::TextEditState;
use egui::{
    Align, Align2, Area, Color32, Context, CornerRadius, Frame, Id, LayerId, Margin, Order, Pos2,
    Rect, RichText, ScrollArea, Shadow, Shape, Stroke, StrokeKind, TextEdit, Ui,
};

use super::icon::UiIcon;
use super::motion::{DURATION_FAST, entrance_progress};
use super::theme::{ThemeTokens, color_with_alpha};
use super::widgets::{ButtonTone, StyledButton, restore_focus_id};

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

/// Which page region a match belongs to. Central panel matches always sort
/// before left rail matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchRegion {
    Central,
    LeftRail,
}

/// One discovered match on the current page.
///
/// `content_rect` is scroll-invariant: for matches inside a scroll area it is
/// the screen rect translated by that scroll area's content origin, so it stays
/// stable no matter how far the user scrolls.
#[derive(Debug, Clone)]
pub struct PageMatch {
    pub region: MatchRegion,
    pub scroll_key: Option<&'static str>,
    pub parent_scroll_key: Option<&'static str>,
    pub char_range: (usize, usize),
    pub content_rect: Rect,
}

impl Default for PageMatch {
    fn default() -> Self {
        Self {
            region: MatchRegion::Central,
            scroll_key: None,
            parent_scroll_key: None,
            char_range: (0, 0),
            content_rect: Rect::ZERO,
        }
    }
}

/// App-level Find-in-Page state.
#[derive(Debug, Clone, Default)]
pub struct FindInPageState {
    pub is_open: bool,
    pub query: String,
    pub active_index: usize,
    /// Complete ordered match list for the current page (central panel first,
    /// then left rail; each in top-to-bottom, left-to-right reading order).
    pub matches: Vec<PageMatch>,
    restore_focus_id: Option<egui::Id>,
    focus_and_select_input: bool,
    open_generation: u64,
    needs_full_scan: bool,
    active_jump_pending: bool,
    last_scan_query: String,
    last_page_signature: u64,
    last_viewport_size: egui::Vec2,
}

impl FindInPageState {
    /// Opens the find bar, remembering `prev_focus` for restoration on close.
    /// Re-opening with an existing query triggers a fresh full scan (Chrome
    /// re-finds when you re-open the bar).
    pub fn open_with_restore(&mut self, prev_focus: Option<egui::Id>) {
        let was_open = self.is_open;
        self.is_open = true;
        if !was_open {
            self.open_generation = self.open_generation.wrapping_add(1);
            self.restore_focus_id = prev_focus;
        }
        self.focus_and_select_input = true;
        if !self.query.is_empty() {
            self.needs_full_scan = true;
        }
    }

    pub fn close(&mut self) {
        self.is_open = false;
        self.matches.clear();
        self.active_index = 0;
        self.active_jump_pending = false;
        self.needs_full_scan = false;
        self.last_scan_query.clear();
    }

    /// Re-focuses the find input and selects the whole query (Chrome behavior
    /// for pressing `Cmd+F` while the bar is already open).
    pub fn refocus_input(&mut self) {
        if self.is_open {
            self.focus_and_select_input = true;
        }
    }

    pub fn take_restore_focus(&mut self) -> Option<egui::Id> {
        self.restore_focus_id.take()
    }

    fn take_focus_and_select_input(&mut self) -> bool {
        std::mem::take(&mut self.focus_and_select_input)
    }

    pub fn mark_needs_scan(&mut self) {
        if self.is_open && !self.query.is_empty() {
            self.needs_full_scan = true;
        }
    }

    pub fn next_match(&mut self) {
        if self.matches.is_empty() {
            return;
        }
        self.active_index = (self.active_index + 1) % self.matches.len();
        self.active_jump_pending = true;
    }

    pub fn prev_match(&mut self) {
        if self.matches.is_empty() {
            return;
        }
        self.active_index = if self.active_index == 0 {
            self.matches.len() - 1
        } else {
            self.active_index - 1
        };
        self.active_jump_pending = true;
    }

    pub fn match_count(&self) -> usize {
        self.matches.len()
    }

    /// 1-based index of the active match, for the `N / M` counter.
    pub fn active_match_one_based(&self) -> usize {
        if self.matches.is_empty() {
            0
        } else {
            self.active_index + 1
        }
    }
}

/// Stable id of the find bar's `TextEdit` input.
pub fn find_input_id() -> Id {
    Id::unique("shipdeck_find_input")
}

// ---------------------------------------------------------------------------
// Per-frame temp-data plumbing
// ---------------------------------------------------------------------------

fn temp_id(part: &str) -> Id {
    Id::unique(("shipdeck_find_in_page", part))
}

/// One registered scroll area for the current pass.
#[derive(Debug, Clone)]
struct ScrollRecord {
    key: &'static str,
    parent: Option<&'static str>,
    layer_id: LayerId,
    start_idx: usize,
    end_idx: usize,
    viewport: Rect,
    content_origin: Pos2,
    content_size: egui::Vec2,
    vertical: bool,
}

/// A pending "scroll this scroll area to the active match" request, published
/// by `finish_frame` and consumed by `searchable_scroll_area` on a later pass.
#[derive(Debug, Clone)]
struct PendingScrollTarget {
    scroll_key: &'static str,
    content_rect: Rect,
}

impl Default for PendingScrollTarget {
    fn default() -> Self {
        Self {
            scroll_key: "",
            content_rect: Rect::ZERO,
        }
    }
}

#[derive(Clone, Copy)]
struct ScanMarker;

/// Shape range capture for the searchable page regions. The TopBar, find bar,
/// modals, and toasts all live outside these ranges (different ranges in the
/// same layer, or entirely different layers) and are never searched.
#[derive(Debug, Clone, Copy)]
pub struct PageLayerCapture {
    pub layer_id: LayerId,
    pub central: (usize, usize),
    pub rail: Option<(usize, usize)>,
}

/// Current shape count of `layer_id`'s paint list.
pub fn paint_index(ctx: &Context, layer_id: LayerId) -> usize {
    ctx.graphics(|g| g.get(layer_id).map_or(0, |list| list.next_idx().0))
}

/// Frame bookkeeping: publish per-pass temp data and decide whether this pass
/// is a full discovery scan. Runs once per pass, before any page panels render.
pub fn begin_frame(
    ctx: &Context,
    state: &mut FindInPageState,
    page_signature: u64,
    content_dirty: bool,
) {
    ctx.data_mut(|d| {
        d.insert_temp(temp_id("registry"), Vec::<ScrollRecord>::new());
        d.insert_temp(temp_id("consumed"), Vec::<&'static str>::new());
        d.insert_temp(temp_id("parent_stack"), Vec::<&'static str>::new());
        d.insert_temp(temp_id("active"), state.is_open);
    });

    if !state.is_open {
        // Drop any stale pending scroll target so it can't fire later.
        ctx.data_mut(|d| {
            d.remove_temp::<PendingScrollTarget>(temp_id("pending_scroll"));
        });
        state.needs_full_scan = false;
        return;
    }

    if content_dirty {
        state.needs_full_scan = true;
    }

    let viewport = ctx.content_rect().size().round();
    if !state.query.is_empty() {
        if state.last_scan_query != state.query
            || state.last_page_signature != page_signature
            || state.last_viewport_size != viewport
        {
            state.needs_full_scan = true;
        }
    } else {
        state.needs_full_scan = false;
    }

    if state.needs_full_scan && ctx.current_pass_index() == 0 {
        // Keyed by the current pass index so the flag is only ever visible to
        // this one pass.
        let key = temp_id("scan").with(ctx.current_pass_index());
        ctx.data_mut(|d| d.insert_temp(key, ScanMarker));
    }
}

fn find_active(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(temp_id("active")).unwrap_or(false))
}

fn scan_active(ctx: &Context) -> bool {
    let key = temp_id("scan").with(ctx.current_pass_index());
    ctx.data(|d| d.get_temp::<ScanMarker>(key)).is_some()
}

// ---------------------------------------------------------------------------
// Searchable ScrollArea wrapper
// ---------------------------------------------------------------------------

/// Which axis a scroll area scrolls along (controls the scan-pass clip
/// expansion).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindAxis {
    Vertical,
    Horizontal,
}

/// Wraps a page `ScrollArea` so Find-in-Page can discover off-screen content.
///
/// - Keeps the exact existing `id_salt`/behavior: when the find bar is closed
///   this is a plain `scroll.show(...)`.
/// - During a full discovery scan it expands the clip rect along the scroll
///   axis inside the closure (so off-screen widgets emit their `TextShape`s),
///   then — immediately before returning — restores the real clip rect and
///   clamps every shape painted inside the closure back to that real clip, so
///   `ScrollArea::end()` and any presentation sees a perfectly normal frame.
/// - On normal passes it consumes pending "jump to match" targets by calling
///   `ui.scroll_to_rect`, and — for nested scroll areas — also scrolls the
///   parent so the inner viewport is brought into view.
pub fn searchable_scroll_area<R>(
    scroll: ScrollArea,
    ui: &mut Ui,
    key: &'static str,
    axis: FindAxis,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> ScrollAreaOutput<R> {
    let ctx = ui.ctx().clone();
    if !find_active(&ctx) {
        return scroll.show(ui, add_contents);
    }

    let scan = scan_active(&ctx);
    let parent: Option<&'static str> = ctx.data(|d| {
        d.get_temp::<Vec<&'static str>>(temp_id("parent_stack"))
            .and_then(|stack| stack.last().copied())
    });
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Vec<&'static str>>(temp_id("parent_stack"))
            .push(key);
    });

    let layer_id = ui.layer_id();
    let start_idx = paint_index(&ctx, layer_id);
    let mut content_origin = Pos2::ZERO;

    let out = scroll.show(ui, |content_ui| {
        let real_clip = content_ui.clip_rect();
        content_origin = content_ui.max_rect().min;

        if scan {
            let mut expanded = real_clip;
            match axis {
                FindAxis::Vertical => {
                    expanded.min.y = -1.0e6;
                    expanded.max.y = 1.0e6;
                }
                FindAxis::Horizontal => {
                    expanded.min.x = -1.0e6;
                    expanded.max.x = 1.0e6;
                }
            }
            content_ui.set_clip_rect(expanded);
        } else if let Some(pending) = take_pending_scroll(&ctx, key) {
            // Scroll this area so the pending match rect becomes visible.
            let target = pending.content_rect.translate(content_origin.to_vec2());
            content_ui.scroll_to_rect(target, Some(Align::Center));
            mark_scroll_consumed(&ctx, key);
        }

        let inner = add_contents(content_ui);

        if scan {
            // Clamp everything painted under the expanded clip back to the real
            // viewport clip, then restore the clip so ScrollArea::end() sees
            // the exact normal viewport.
            let end_idx = paint_index(&ctx, layer_id);
            ctx.graphics_mut(|g| {
                if let Some(list) = g.get_mut(layer_id) {
                    for idx in start_idx..end_idx {
                        list.mutate_shape(ShapeIdx(idx), |clipped| {
                            clipped.clip_rect = clipped.clip_rect.intersect(real_clip);
                        });
                    }
                }
            });
            content_ui.set_clip_rect(real_clip);
        } else {
            // If a nested scroll area jumped this pass, scroll this (outer) area
            // so the child viewport itself becomes visible.
            let child_viewports: Vec<Rect> = ctx.data(|d| {
                let consumed = d
                    .get_temp::<Vec<&'static str>>(temp_id("consumed"))
                    .unwrap_or_default();
                let registry = d
                    .get_temp::<Vec<ScrollRecord>>(temp_id("registry"))
                    .unwrap_or_default();
                consumed
                    .iter()
                    .filter_map(|k| {
                        registry
                            .iter()
                            .find(|r| r.key == *k && r.parent == Some(key))
                            .map(|r| r.viewport)
                    })
                    .collect()
            });
            for child_viewport in child_viewports {
                content_ui.scroll_to_rect(child_viewport, Some(Align::Center));
            }
        }

        inner
    });

    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Vec<&'static str>>(temp_id("parent_stack")).pop();
    });

    let end_idx = paint_index(&ctx, layer_id);
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Vec<ScrollRecord>>(temp_id("registry"))
            .push(ScrollRecord {
                key,
                parent,
                layer_id,
                start_idx,
                end_idx,
                viewport: out.inner_rect,
                content_origin,
                content_size: out.content_size,
                vertical: axis == FindAxis::Vertical,
            });
    });

    out
}

fn take_pending_scroll(ctx: &Context, key: &str) -> Option<PendingScrollTarget> {
    ctx.data_mut(|d| {
        let pending = d
            .get_temp::<PendingScrollTarget>(temp_id("pending_scroll"))
            .filter(|pending| pending.scroll_key == key)?;
        d.remove_temp::<PendingScrollTarget>(temp_id("pending_scroll"));
        Some(pending)
    })
}

fn mark_scroll_consumed(ctx: &Context, key: &'static str) {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Vec<&'static str>>(temp_id("consumed"))
            .push(key);
    });
}

// ---------------------------------------------------------------------------
// Matching + galley geometry
// ---------------------------------------------------------------------------

/// Case-insensitive, Unicode-safe literal substring search.
///
/// Returns non-overlapping left-to-right `(start_char, end_char)` ranges in
/// **original character indices** of `haystack`. The needle is never trimmed;
/// an empty needle matches nothing. Characters whose `to_lowercase()` expands
/// into multiple characters (e.g. `İ`) are handled without panicking: match
/// positions map back onto whole original characters.
pub fn find_case_insensitive_char_ranges(haystack: &str, needle: &str) -> Vec<(usize, usize)> {
    if needle.is_empty() {
        return Vec::new();
    }

    // Lowercase both sides, remembering which original character each
    // lowercased character came from.
    let mut hay_lower: Vec<char> = Vec::with_capacity(haystack.chars().count());
    let mut origin_index: Vec<usize> = Vec::with_capacity(haystack.chars().count());
    for (idx, ch) in haystack.chars().enumerate() {
        for lower in ch.to_lowercase() {
            hay_lower.push(lower);
            origin_index.push(idx);
        }
    }

    let needle_lower: Vec<char> = needle.chars().flat_map(char::to_lowercase).collect();
    if needle_lower.is_empty() || needle_lower.len() > hay_lower.len() {
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut start = 0usize;
    while start + needle_lower.len() <= hay_lower.len() {
        if hay_lower[start..start + needle_lower.len()] == needle_lower[..] {
            let last_lower = start + needle_lower.len() - 1;
            out.push((origin_index[start], origin_index[last_lower] + 1));
            start += needle_lower.len();
        } else {
            start += 1;
        }
    }
    out
}

/// Exact per-row highlight rects (screen space) for the characters
/// `start_char..end_char` of a laid-out `TextShape`.
///
/// Walks the galley's placed rows and produces crisp per-line rects for
/// wrapped paragraphs, text edits, buttons, badges, and cards — padded 1px
/// horizontally and translated by the text shape's position.
pub fn galley_match_rects(text_shape: &TextShape, start_char: usize, end_char: usize) -> Vec<Rect> {
    if start_char >= end_char {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut row_start = 0usize;
    for row in &text_shape.galley.rows {
        let row_len = row.char_count_including_newline().0;
        let row_end = row_start + row_len;
        if row_end > start_char && row_start < end_char {
            let local_start = start_char.saturating_sub(row_start);
            let local_end = (end_char - row_start).min(row.char_count_excluding_newline().0);
            if local_end > local_start {
                let x0 = row.pos.x + row.x_offset(CharIndex(local_start));
                let x1 = row.pos.x + row.x_offset(CharIndex(local_end));
                let rect = Rect::from_min_max(
                    Pos2::new(
                        (x0 - 1.0 + text_shape.pos.x).min(x1 + 1.0 + text_shape.pos.x),
                        row.min_y() + text_shape.pos.y,
                    ),
                    Pos2::new(
                        (x1 + 1.0 + text_shape.pos.x).max(x0 - 1.0 + text_shape.pos.x),
                        row.max_y() + text_shape.pos.y,
                    ),
                );
                if rect.is_positive() {
                    out.push(rect);
                }
            }
        }
        row_start = row_end;
        if row_start >= end_char {
            break;
        }
    }
    out
}

fn for_each_text_shape(shape: &Shape, visit: &mut impl FnMut(&TextShape)) {
    match shape {
        Shape::Text(text_shape) => visit(text_shape),
        Shape::Vec(children) => {
            for child in children {
                for_each_text_shape(child, visit);
            }
        }
        _ => {}
    }
}

fn union_rects(rects: &[Rect]) -> Option<Rect> {
    let mut iter = rects.iter();
    let first = *iter.next()?;
    Some(iter.fold(first, |acc, r| acc.union(*r)))
}

fn smallest_containing_container(
    registry: &[ScrollRecord],
    layer_id: LayerId,
    shape_idx: usize,
) -> Option<&ScrollRecord> {
    registry
        .iter()
        .filter(|record| {
            record.layer_id == layer_id && (record.start_idx..record.end_idx).contains(&shape_idx)
        })
        .min_by_key(|record| record.end_idx.saturating_sub(record.start_idx))
}

// ---------------------------------------------------------------------------
// Highlight styling
// ---------------------------------------------------------------------------

fn highlight_rect_shape(rect: Rect, active: bool, is_dark: bool) -> Shape {
    let (fill, stroke, radius) = if is_dark {
        if active {
            (
                Color32::from_rgba_unmultiplied(0xF9, 0x73, 0x16, 190),
                Stroke::new(
                    1.5,
                    Color32::from_rgba_unmultiplied(0xFD, 0xBA, 0x74, 240),
                ),
                CornerRadius::same(3),
            )
        } else {
            (
                Color32::from_rgba_unmultiplied(0xF5, 0x9E, 0x0B, 90),
                Stroke::new(
                    0.75,
                    Color32::from_rgba_unmultiplied(0xFB, 0xBF, 0x24, 130),
                ),
                CornerRadius::same(2),
            )
        }
    } else if active {
        (
            Color32::from_rgba_unmultiplied(0xFB, 0x92, 0x3C, 225),
            Stroke::new(
                1.5,
                Color32::from_rgba_unmultiplied(0xEA, 0x58, 0x0C, 245),
            ),
            CornerRadius::same(3),
        )
    } else {
        (
            Color32::from_rgba_unmultiplied(0xFD, 0xE0, 0x47, 195),
            Stroke::new(
                0.75,
                Color32::from_rgba_unmultiplied(0xCA, 0x8A, 0x04, 140),
            ),
            CornerRadius::same(2),
        )
    };
    Shape::Rect(RectShape::new(rect, radius, fill, stroke, StrokeKind::Middle))
}

struct HighlightCtx<'a> {
    query: &'a str,
    region: MatchRegion,
    registry: &'a [ScrollRecord],
    active: Option<&'a PageMatch>,
    is_dark: bool,
    layer_id: LayerId,
    shape_idx: usize,
}

impl HighlightCtx<'_> {
    /// Is this visible match (screen rect + char range) the active page match?
    /// Compares scroll-invariant content coordinates with a graceful tolerance
    /// in case content shifted slightly since the last full scan.
    fn is_active_match(&self, screen_union_rect: Rect, char_range: (usize, usize)) -> bool {
        let Some(active) = self.active else {
            return false;
        };
        if active.region != self.region || active.char_range != char_range {
            return false;
        }
        let container = smallest_containing_container(self.registry, self.layer_id, self.shape_idx);
        if container.map(|record| record.key) != active.scroll_key {
            return false;
        }
        let content_rect = match container {
            Some(record) => screen_union_rect.translate(-record.content_origin.to_vec2()),
            None => screen_union_rect,
        };
        (content_rect.min - active.content_rect.min).length() < 6.0
            && (content_rect.max - active.content_rect.max).length() < 6.0
    }

    fn shape_highlights(&self, text_shape: &TextShape) -> Vec<Shape> {
        let mut out = Vec::new();
        let text = text_shape.galley.text();
        for (start_char, end_char) in find_case_insensitive_char_ranges(text, self.query) {
            let rects = galley_match_rects(text_shape, start_char, end_char);
            let Some(union_rect) = union_rects(&rects) else {
                continue;
            };
            let active = self.is_active_match(union_rect, (start_char, end_char));
            for rect in rects {
                out.push(highlight_rect_shape(rect, active, self.is_dark));
            }
        }
        out
    }
}

/// Wraps every matching `TextShape` in-place (including ones nested inside
/// `Shape::Vec`) as `Shape::Vec([highlights..., text])`, so the highlights are
/// painted behind the glyphs while automatically inheriting the exact clip rect
/// and `transform_after_tessellation` of the surrounding `ClippedShape`.
fn wrap_shape_highlights(shape: &mut Shape, hctx: &HighlightCtx<'_>) {
    match shape {
        Shape::Text(text_shape) => {
            let highlights = hctx.shape_highlights(text_shape);
            if !highlights.is_empty() {
                let text = text_shape.clone();
                let mut wrapped = highlights;
                wrapped.push(Shape::Text(text));
                *shape = Shape::Vec(wrapped);
            }
        }
        Shape::Vec(children) => {
            for child in children.iter_mut() {
                wrap_shape_highlights(child, hctx);
            }
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Frame finish: full scan / highlight injection / ticks / jump scheduling
// ---------------------------------------------------------------------------

/// Runs once per pass after the whole page has rendered.
pub fn finish_frame(
    ctx: &Context,
    tokens: &ThemeTokens,
    state: &mut FindInPageState,
    page_signature: u64,
    capture: &PageLayerCapture,
) {
    if !state.is_open {
        return;
    }

    let registry: Vec<ScrollRecord> = ctx
        .data(|d| d.get_temp::<Vec<ScrollRecord>>(temp_id("registry")))
        .unwrap_or_default();

    if scan_active(ctx) {
        if !state.query.is_empty() {
            run_full_scan(ctx, state, page_signature, capture, &registry);
        } else {
            state.needs_full_scan = false;
            state.last_scan_query.clear();
        }
        return;
    }

    if state.query.is_empty() {
        if !state.matches.is_empty() {
            state.matches.clear();
            state.active_index = 0;
        }
        state.last_scan_query.clear();
        return;
    }

    let active = state.matches.get(state.active_index).cloned();
    let query = state.query.clone();
    let is_dark = tokens.is_dark;
    let active_index = state.active_index;
    let matches = state.matches.clone();

    ctx.graphics_mut(|g| {
        let Some(list) = g.get_mut(capture.layer_id) else {
            return;
        };
        let regions = [
            (capture.central, MatchRegion::Central),
            (
                capture.rail.unwrap_or((capture.central.1, capture.central.1)),
                MatchRegion::LeftRail,
            ),
        ];
        for (range, region) in regions {
            for idx in range.0..range.1 {
                let hctx = HighlightCtx {
                    query: &query,
                    region,
                    registry: &registry,
                    active: active.as_ref(),
                    is_dark,
                    layer_id: capture.layer_id,
                    shape_idx: idx,
                };
                list.mutate_shape(ShapeIdx(idx), |clipped| {
                    wrap_shape_highlights(&mut clipped.shape, &hctx);
                });
            }
        }

        // Chrome-style scrollbar tick marks: yellow ticks for normal matches,
        // and a brighter orange tick painted last so it always sits on top.
        if !matches.is_empty() {
            let inactive_color = if is_dark {
                Color32::from_rgba_unmultiplied(0xF5, 0x9E, 0x0B, 170)
            } else {
                Color32::from_rgba_unmultiplied(0xCA, 0x8A, 0x04, 170)
            };
            let active_color = if is_dark {
                Color32::from_rgba_unmultiplied(0xF9, 0x73, 0x16, 235)
            } else {
                Color32::from_rgba_unmultiplied(0xEA, 0x58, 0x0C, 235)
            };
            for record in &registry {
                if !record.vertical
                    || record.content_size.y <= record.viewport.height() + 1.0
                    || record.content_size.y <= 0.0
                    || !record.viewport.is_finite()
                {
                    continue;
                }
                let mut active_tick = None;
                for (match_idx, m) in matches.iter().enumerate() {
                    if m.scroll_key != Some(record.key) {
                        continue;
                    }
                    let frac =
                        (m.content_rect.center().y / record.content_size.y).clamp(0.0, 1.0);
                    let y = record.viewport.top() + frac * record.viewport.height();
                    if match_idx == active_index {
                        active_tick = Some(Rect::from_center_size(
                            Pos2::new(record.viewport.right() - 3.5, y),
                            egui::vec2(3.0, 9.0),
                        ));
                    } else {
                        let tick = Rect::from_center_size(
                            Pos2::new(record.viewport.right() - 3.5, y),
                            egui::vec2(2.5, 7.0),
                        );
                        list.add(
                            record.viewport,
                            Shape::rect_filled(tick, CornerRadius::same(1), inactive_color),
                        );
                    }
                }
                if let Some(tick) = active_tick {
                    list.add(
                        record.viewport,
                        Shape::rect_filled(tick, CornerRadius::same(1), active_color),
                    );
                }
            }
        }
    });

    // Schedule auto-scrolling to the active match when the user jumps.
    if state.active_jump_pending {
        state.active_jump_pending = false;
        if let Some(m) = state.matches.get(state.active_index)
            && let Some(key) = m.scroll_key
        {
            ctx.data_mut(|d| {
                d.insert_temp(
                    temp_id("pending_scroll"),
                    PendingScrollTarget {
                        scroll_key: key,
                        content_rect: m.content_rect,
                    },
                );
            });
            ctx.request_repaint();
        }
    }
}

/// One region's discovery output for the current scan pass.
#[derive(Default)]
struct RegionScan {
    /// Scroll-invariant reading-order `(sort_y, sort_x)` paired with its `PageMatch`.
    entries: Vec<((f32, f32), PageMatch)>,
    text_shapes: usize,
}

impl RegionScan {
    fn sort_in_reading_order(&mut self) {
        self.entries.sort_by(|a, b| {
            let row_a = (a.0.0 / 4.0).round() as i64;
            let row_b = (b.0.0 / 4.0).round() as i64;
            row_a
                .cmp(&row_b)
                .then_with(|| a.0.1.total_cmp(&b.0.1))
                .then_with(|| a.0.0.total_cmp(&b.0.0))
        });
    }
}

fn collect_region_matches(
    ctx: &Context,
    layer_id: LayerId,
    range: (usize, usize),
    region: MatchRegion,
    query: &str,
    registry: &[ScrollRecord],
    scan: &mut RegionScan,
) {
    ctx.graphics(|g| {
        let Some(list) = g.get(layer_id) else {
            return;
        };
        for (idx, clipped) in list.all_entries().enumerate() {
            if idx < range.0 || idx >= range.1 {
                continue;
            }
            for_each_text_shape(&clipped.shape, &mut |text_shape| {
                scan.text_shapes += 1;
                let text = text_shape.galley.text();
                for (start_char, end_char) in find_case_insensitive_char_ranges(text, query) {
                    let rects = galley_match_rects(text_shape, start_char, end_char);
                    let Some(screen_rect) = union_rects(&rects) else {
                        continue;
                    };
                    let container = smallest_containing_container(registry, layer_id, idx);
                    let (content_rect, sort_key) = match container {
                        Some(record) => {
                            let local = screen_rect.translate(-record.content_origin.to_vec2());
                            (
                                local,
                                (
                                    record.viewport.top() + local.min.y,
                                    record.viewport.left() + local.min.x,
                                ),
                            )
                        }
                        None => (screen_rect, (screen_rect.min.y, screen_rect.min.x)),
                    };
                    scan.entries.push((
                        sort_key,
                        PageMatch {
                            region,
                            scroll_key: container.map(|record| record.key),
                            parent_scroll_key: container.and_then(|record| record.parent),
                            char_range: (start_char, end_char),
                            content_rect,
                        },
                    ));
                }
            });
        }
    });
}

fn run_full_scan(
    ctx: &Context,
    state: &mut FindInPageState,
    page_signature: u64,
    capture: &PageLayerCapture,
    registry: &[ScrollRecord],
) {
    let query = state.query.clone();

    let mut central = RegionScan::default();
    let mut rail = RegionScan::default();
    collect_region_matches(
        ctx,
        capture.layer_id,
        capture.central,
        MatchRegion::Central,
        &query,
        registry,
        &mut central,
    );
    if let Some(rail_range) = capture.rail {
        collect_region_matches(
            ctx,
            capture.layer_id,
            rail_range,
            MatchRegion::LeftRail,
            &query,
            registry,
            &mut rail,
        );
    }
    let text_shapes = central.text_shapes + rail.text_shapes;

    // If another component already requested a discard mid-pass, egui culls
    // all painting for the rest of the pass (`ui.is_visible` is false), so the
    // scan would see no text at all. Retry on the next frame instead.
    if text_shapes == 0 && ctx.will_discard() {
        ctx.request_repaint();
        return;
    }

    central.sort_in_reading_order();
    rail.sort_in_reading_order();

    let query_changed = state.last_scan_query != query;
    let page_changed = state.last_page_signature != page_signature;
    let viewport = ctx.content_rect().size().round();

    state.matches = central
        .entries
        .into_iter()
        .chain(rail.entries)
        .map(|(_, page_match)| page_match)
        .collect();

    let total = state.matches.len();
    if query_changed || page_changed {
        state.active_index = 0;
    } else if state.active_index >= total {
        state.active_index = total.saturating_sub(1);
    }

    state.last_scan_query = query;
    state.last_page_signature = page_signature;
    state.last_viewport_size = viewport;
    state.needs_full_scan = false;

    // Chrome scrolls to the active match when it is off-screen.
    if let Some(m) = state.matches.get(state.active_index)
        && let Some(key) = m.scroll_key
        && let Some(record) = registry.iter().find(|record| record.key == key)
    {
        let screen_rect = m.content_rect.translate(record.content_origin.to_vec2());
        if !screen_rect.intersects(record.viewport) {
            state.active_jump_pending = true;
        }
    }

    ctx.request_discard("find_in_page_scan");
}

// ---------------------------------------------------------------------------
// The floating Chrome-style find bar
// ---------------------------------------------------------------------------

/// Renders the non-modal floating find bar (top-right, below the TopBar).
///
/// The bar lives in its own `Order::Foreground` area, so users can keep
/// interacting with the page behind it while it stays open, exactly like
/// Chrome.
pub fn render_find_bar(ctx: &Context, tokens: &ThemeTokens, state: &mut FindInPageState) {
    if !state.is_open {
        return;
    }

    let open_t = entrance_progress(
        ctx,
        Id::unique(("find_bar_enter", state.open_generation)),
        DURATION_FAST,
    );
    let slide_offset = (1.0 - open_t) * -14.0;
    let input_id = find_input_id();
    let total = state.match_count();

    let counter_text = if state.query.is_empty() {
        String::new()
    } else if total > 0 {
        format!("{} / {}", state.active_match_one_based(), total)
    } else {
        "0 / 0".to_string()
    };

    Area::new(Id::unique("shipdeck_find_in_page_bar"))
        .order(Order::Foreground)
        .anchor(Align2::RIGHT_TOP, egui::vec2(-16.0, 56.0 + slide_offset))
        .show(ctx, |ui| {
            let input_has_focus = ui.ctx().memory(|m| m.has_focus(input_id));
            let border = if input_has_focus {
                tokens.border_focus
            } else {
                tokens.border_subtle
            };
            let shadow_alpha = if tokens.is_dark { 150 } else { 60 };

            Frame::new()
                .fill(tokens.bg_surface)
                .stroke(Stroke::new(1.25, border))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(10, 7))
                .shadow(Shadow {
                    offset: [0, 6],
                    blur: 18,
                    spread: 0,
                    color: color_with_alpha(Color32::BLACK, shadow_alpha),
                })
                .show(ui, |ui| {
                    if open_t < 0.999 {
                        ui.multiply_opacity(open_t.clamp(0.05, 1.0));
                    }
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;

                        // 1. Query input.
                        let edit = TextEdit::singleline(&mut state.query)
                            .id(input_id)
                            .hint_text("Find in page...")
                            .desired_width(175.0)
                            .margin(Margin::symmetric(8, 5))
                            .lock_focus(true);
                        let resp = ui.add(edit);
                        if resp.changed() {
                            state.mark_needs_scan();
                            ctx.request_repaint();
                        }
                        if state.take_focus_and_select_input() {
                            resp.request_focus();
                            let query = state.query.clone();
                            if let Some(mut edit_state) = TextEditState::load(ctx, resp.id) {
                                edit_state.cursor.set_char_range(Some(
                                    egui::text::CCursorRange::select_all_str(&query),
                                ));
                                edit_state.store(ctx, resp.id);
                            }
                        }

                        // 2. Live match counter (fixed width, right-aligned).
                        if counter_text.is_empty() {
                            ui.add_space(46.0);
                        } else {
                            let color = if total > 0 {
                                tokens.text_secondary
                            } else {
                                tokens.accent_coral
                            };
                            ui.add_sized(
                                egui::vec2(46.0, 16.0),
                                egui::Label::new(
                                    RichText::new(counter_text)
                                        .monospace()
                                        .size(11.5)
                                        .color(color),
                                )
                                .selectable(false)
                                .halign(Align::RIGHT),
                            );
                        }

                        // 3. Thin vertical separator.
                        let (sep_rect, _) =
                            ui.allocate_exact_size(egui::vec2(1.0, 16.0), egui::Sense::hover());
                        ui.painter().vline(
                            sep_rect.center().x,
                            sep_rect.y_range(),
                            Stroke::new(1.0, tokens.border_subtle),
                        );

                        // 4. Previous match.
                        if ui
                            .add_enabled(
                                total > 0,
                                StyledButton::icon(tokens, UiIcon::chevron_up(), ButtonTone::Ghost)
                                    .accessible_label("Previous match")
                                    .icon_size(12.0)
                                    .corner_radius(6)
                                    .min_size(egui::vec2(24.0, 24.0))
                                    .padding(egui::vec2(4.0, 2.0)),
                            )
                            .on_hover_text("Previous match (Shift+Enter)")
                            .clicked()
                        {
                            state.prev_match();
                            ctx.request_repaint();
                        }

                        // 5. Next match.
                        if ui
                            .add_enabled(
                                total > 0,
                                StyledButton::icon(
                                    tokens,
                                    UiIcon::chevron_down(),
                                    ButtonTone::Ghost,
                                )
                                .accessible_label("Next match")
                                .icon_size(12.0)
                                .corner_radius(6)
                                .min_size(egui::vec2(24.0, 24.0))
                                .padding(egui::vec2(4.0, 2.0)),
                            )
                            .on_hover_text("Next match (Enter)")
                            .clicked()
                        {
                            state.next_match();
                            ctx.request_repaint();
                        }

                        // 6. Close.
                        if ui
                            .add(
                                StyledButton::new(tokens, "×", ButtonTone::Ghost)
                                    .accessible_label("Close find bar")
                                    .font_size(13.0)
                                    .corner_radius(6)
                                    .min_size(egui::vec2(24.0, 24.0))
                                    .padding(egui::vec2(6.0, 2.0)),
                            )
                            .on_hover_text("Close (Esc)")
                            .clicked()
                        {
                            state.close();
                            if let Some(prev) = state.take_restore_focus() {
                                restore_focus_id(ctx, prev);
                            }
                            ctx.request_repaint();
                        }
                    });
                });
        });
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_match(region: MatchRegion) -> PageMatch {
        PageMatch {
            region,
            ..Default::default()
        }
    }

    #[test]
    fn case_insensitive_ascii_matching() {
        assert_eq!(
            find_case_insensitive_char_ranges("Hello hello HELLO", "hello"),
            vec![(0, 5), (6, 11), (12, 17)]
        );
        assert_eq!(
            find_case_insensitive_char_ranges("The Quick Brown Fox", "quick brown"),
            vec![(4, 15)]
        );
    }

    #[test]
    fn unicode_lowercase_expansion_maps_back_to_whole_chars() {
        // 'İ' lowercases to two chars ('i' + combining dot); match positions
        // must map back onto whole original characters without panicking.
        assert_eq!(find_case_insensitive_char_ranges("İSTANBUL", "st"), vec![(1, 3)]);
        assert_eq!(find_case_insensitive_char_ranges("İstanbul", "i"), vec![(0, 1)]);
        assert_eq!(
            find_case_insensitive_char_ranges("Straße STRASSE", "strasse"),
            vec![(7, 14)]
        );
    }

    #[test]
    fn matches_are_non_overlapping_and_left_to_right() {
        assert_eq!(
            find_case_insensitive_char_ranges("aaaa", "aa"),
            vec![(0, 2), (2, 4)]
        );
        assert_eq!(find_case_insensitive_char_ranges("abab", "ab"), vec![(0, 2), (2, 4)]);
    }

    #[test]
    fn empty_and_whitespace_queries() {
        assert!(find_case_insensitive_char_ranges("anything", "").is_empty());
        // Literal search: the needle is never trimmed.
        assert_eq!(find_case_insensitive_char_ranges("a b", " "), vec![(1, 2)]);
        assert_eq!(find_case_insensitive_char_ranges(" hi ", "hi"), vec![(1, 3)]);
        assert_eq!(
            find_case_insensitive_char_ranges("multiple  spaces", "  "),
            vec![(8, 10)]
        );
    }

    #[test]
    fn next_prev_wrap_around_and_empty_matches() {
        let mut state = FindInPageState {
            is_open: true,
            matches: vec![
                sample_match(MatchRegion::Central),
                sample_match(MatchRegion::Central),
                sample_match(MatchRegion::LeftRail),
            ],
            ..Default::default()
        };

        state.next_match();
        assert_eq!(state.active_match_one_based(), 2);
        state.next_match();
        assert_eq!(state.active_match_one_based(), 3);
        state.next_match();
        assert_eq!(state.active_match_one_based(), 1); // wrapped around

        state.prev_match();
        assert_eq!(state.active_match_one_based(), 3); // wrapped backwards
        state.prev_match();
        assert_eq!(state.active_match_one_based(), 2);
        state.prev_match();
        assert_eq!(state.active_match_one_based(), 1);
        state.prev_match();
        assert_eq!(state.active_match_one_based(), 3); // wrapped around again
    }

    #[test]
    fn next_prev_on_empty_match_list_is_a_noop() {
        let mut state = FindInPageState {
            is_open: true,
            ..Default::default()
        };
        state.next_match();
        state.prev_match();
        assert_eq!(state.active_index, 0);
        assert_eq!(state.active_match_one_based(), 0);
        assert_eq!(state.match_count(), 0);
    }

    #[test]
    fn open_close_and_focus_helpers() {
        let mut state = FindInPageState::default();
        assert!(!state.is_open);

        state.open_with_restore(Some(egui::Id::unique(7u64)));
        assert!(state.is_open);
        assert_eq!(state.take_restore_focus(), Some(egui::Id::unique(7u64)));
        assert_eq!(state.take_restore_focus(), None);

        // Re-opening with a query triggers a fresh scan.
        state.query = "needle".into();
        state.open_with_restore(None);
        assert!(state.needs_full_scan);

        state.close();
        assert!(!state.is_open);
        assert!(state.matches.is_empty());
        assert_eq!(state.active_index, 0);
        // Chrome remembers the query after closing.
        assert_eq!(state.query, "needle");
    }
}
