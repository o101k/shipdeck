use std::hash::Hash;

use egui::{
    Color32, CornerRadius, CursorIcon, Id, LayerId, Modifiers, Order, Pos2, Rect, Response, Sense,
    Stroke, StrokeKind, Ui, Vec2,
};

use super::theme::{ThemeTokens, blend_color, color_with_alpha};
use super::widgets::finalize_interactive_response;

/// Minimum pointer travel (in logical pixels) before a press becomes an active
/// reorder drag. Keeps normal clicks on draggable cards snappy and unambiguous.
const DRAG_THRESHOLD_PX: f32 = 4.0;

/// A completed reorder operation within a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReorderEvent {
    pub from: usize,
    pub to: usize,
}

/// Applies a [`ReorderEvent`] to a `Vec` in place.
/// Returns `true` if the vector was modified.
pub fn apply_reorder<T>(items: &mut Vec<T>, event: ReorderEvent) -> bool {
    if event.from == event.to || event.from >= items.len() || event.to >= items.len() {
        return false;
    }
    let item = items.remove(event.from);
    items.insert(event.to, item);
    true
}

/// Updates a tracked item index (such as an active inline editor index) after
/// [`apply_reorder`] has moved `event.from` to `event.to`.
pub fn remap_index_after_reorder(idx: usize, event: ReorderEvent) -> usize {
    if event.from == event.to {
        return idx;
    }
    if idx == event.from {
        event.to
    } else if event.from < idx && idx <= event.to {
        idx - 1
    } else if event.to <= idx && idx < event.from {
        idx + 1
    } else {
        idx
    }
}

#[derive(Clone, Debug)]
struct SortableDragState {
    source_idx: usize,
    press_origin: Pos2,
    active: bool,
    item_width: f32,
    item_height: f32,
    grab_offset_y: f32,
}

/// Reusable vertical drag-and-drop sortable list controller.
///
/// Stores ephemeral drag state in `egui::Context` temp memory keyed by `id`, so
/// callers need no extra state fields. Supports:
/// - Dedicated 6-dot grip handles (`drag_handle`) with keyboard `ArrowUp`/`ArrowDown`
///   reordering when focused.
/// - Optional whole-row/card drag triggers (`register_item(..., Some(&card_resp))`).
/// - Crisp insertion bar + floating ghost preview + source dimming while dragging.
/// - Escape to cancel an active drag.
pub struct SortableList {
    id: Id,
    item_count: usize,
    drag_state: Option<SortableDragState>,
    item_rects: Vec<Option<Rect>>,
    pending_handle_start: Option<(usize, Pos2)>,
    keyboard_move: Option<ReorderEvent>,
    /// True when this list had an active drag on entry to this frame (used by
    /// callers to suppress click activation on the release frame).
    was_active_on_entry: bool,
}

impl SortableList {
    /// Begins tracking a sortable vertical list of `item_count` items.
    pub fn begin(ui: &Ui, id_source: impl Hash + std::fmt::Debug, item_count: usize) -> Self {
        let id = Id::unique(("shipdeck_sortable_list", id_source));
        let mut drag_state = ui.ctx().data(|d| d.get_temp::<SortableDragState>(id));
        if let Some(ref state) = drag_state
            && (state.source_idx >= item_count || item_count <= 1)
        {
            drag_state = None;
            ui.ctx().data_mut(|d| d.remove::<SortableDragState>(id));
        }
        let was_active_on_entry = drag_state.as_ref().is_some_and(|s| s.active);
        Self {
            id,
            item_count,
            drag_state,
            item_rects: vec![None; item_count],
            pending_handle_start: None,
            keyboard_move: None,
            was_active_on_entry,
        }
    }

    /// Returns `true` if a reorder drag is currently active in this list.
    pub fn is_dragging(&self) -> bool {
        self.drag_state.as_ref().is_some_and(|s| s.active)
    }

    /// Returns `true` if `idx` is the item currently being dragged.
    pub fn is_dragging_item(&self, idx: usize) -> bool {
        self.drag_state
            .as_ref()
            .is_some_and(|s| s.active && s.source_idx == idx)
    }

    /// Returns `true` if this list was actively dragging at the start of the frame.
    /// Useful for suppressing card click actions on the pointer-release frame.
    pub fn was_dragging(&self) -> bool {
        self.was_active_on_entry || self.is_dragging()
    }

    /// Renders a compact 6-dot drag handle for item `idx`.
    ///
    /// When focused via keyboard, `ArrowUp` / `ArrowDown` moves the item one
    /// slot up or down so reordering remains fully keyboard-accessible.
    pub fn drag_handle(
        &mut self,
        ui: &mut Ui,
        tokens: &ThemeTokens,
        idx: usize,
        accessible_label: &str,
    ) -> Response {
        let can_reorder = self.item_count > 1;
        let is_this_dragging = self.is_dragging_item(idx);
        let handle_size = Vec2::new(14.0, 20.0);
        let sense = if can_reorder {
            Sense::click_and_drag()
        } else {
            Sense::hover()
        };
        let (rect, resp) = ui.allocate_exact_size(handle_size, sense);

        let hovered = can_reorder && resp.hovered();
        let focused = can_reorder && resp.has_focus();
        let dot_color = if !can_reorder {
            color_with_alpha(tokens.text_muted, 55)
        } else if is_this_dragging {
            tokens.accent_primary
        } else if hovered || focused {
            blend_color(tokens.text_secondary, tokens.text_primary, 0.5)
        } else {
            color_with_alpha(tokens.text_muted, 150)
        };

        if hovered || is_this_dragging {
            let bg = if is_this_dragging {
                color_with_alpha(tokens.accent_primary, if tokens.is_dark { 38 } else { 24 })
            } else {
                color_with_alpha(tokens.text_muted, if tokens.is_dark { 28 } else { 18 })
            };
            ui.painter()
                .rect_filled(rect.expand2(Vec2::new(1.0, 0.0)), CornerRadius::same(4), bg);
        }

        paint_grip_dots(ui.painter(), rect, dot_color);

        if can_reorder {
            resp.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), accessible_label)
            });
            finalize_interactive_response(ui, &resp, CornerRadius::same(4), tokens, false);

            if is_this_dragging {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            } else if hovered {
                ui.ctx().set_cursor_icon(CursorIcon::Grab);
            }

            if focused && self.keyboard_move.is_none() {
                let (up, down) = ui.ctx().input_mut(|i| {
                    (
                        i.consume_key(Modifiers::NONE, egui::Key::ArrowUp),
                        i.consume_key(Modifiers::NONE, egui::Key::ArrowDown),
                    )
                });
                if up && idx > 0 {
                    self.keyboard_move = Some(ReorderEvent {
                        from: idx,
                        to: idx - 1,
                    });
                } else if down && idx + 1 < self.item_count {
                    self.keyboard_move = Some(ReorderEvent {
                        from: idx,
                        to: idx + 1,
                    });
                }
            }

            if self.drag_state.is_none()
                && (resp.drag_started_by(egui::PointerButton::Primary)
                    || (resp.is_pointer_button_down_on()
                        && ui.ctx().input(|i| i.pointer.primary_pressed())))
                && let Some(pos) = ui.ctx().input(|i| i.pointer.interact_pos())
            {
                self.pending_handle_start = Some((idx, pos));
            }
        }

        if can_reorder && !self.is_dragging() {
            resp.on_hover_text("Drag to reorder")
        } else {
            resp
        }
    }

    /// Registers the outer bounding rect of item `idx` and an optional
    /// additional drag trigger (such as the card's own `Sense::click_and_drag()`
    /// response).
    pub fn register_item(
        &mut self,
        ui: &Ui,
        idx: usize,
        item_rect: Rect,
        extra_drag_trigger: Option<&Response>,
    ) {
        if idx >= self.item_count {
            return;
        }
        self.item_rects[idx] = Some(item_rect);

        if self.item_count <= 1 || self.drag_state.is_some() {
            return;
        }

        let start_pos = if let Some((pending_idx, pos)) = self.pending_handle_start
            && pending_idx == idx
        {
            self.pending_handle_start = None;
            Some(pos)
        } else if let Some(resp) = extra_drag_trigger
            && (resp.drag_started_by(egui::PointerButton::Primary)
                || (resp.is_pointer_button_down_on()
                    && ui.ctx().input(|i| i.pointer.primary_pressed())))
        {
            ui.ctx().input(|i| i.pointer.interact_pos())
        } else {
            None
        };

        if let Some(press_origin) = start_pos {
            let grab_offset_y = (press_origin.y - item_rect.top()).clamp(0.0, item_rect.height());
            self.drag_state = Some(SortableDragState {
                source_idx: idx,
                press_origin,
                active: false,
                item_width: item_rect.width(),
                item_height: item_rect.height(),
                grab_offset_y,
            });
        }
    }

    /// Finishes the list for this frame, paints drag visuals if active, and
    /// returns `Some(ReorderEvent)` when a reorder completes.
    pub fn finish(mut self, ui: &mut Ui, tokens: &ThemeTokens) -> Option<ReorderEvent> {
        if let Some(ev) = self.keyboard_move {
            ui.ctx().data_mut(|d| d.remove::<SortableDragState>(self.id));
            return Some(ev);
        }

        let Some(mut state) = self.drag_state.take() else {
            return None;
        };

        let (primary_down, pointer_pos, esc_pressed) = ui.ctx().input(|i| {
            (
                i.pointer.primary_down(),
                i.pointer.interact_pos().or_else(|| i.pointer.hover_pos()),
                i.key_pressed(egui::Key::Escape),
            )
        });

        if esc_pressed {
            ui.ctx().data_mut(|d| d.remove::<SortableDragState>(self.id));
            return None;
        }

        if !state.active
            && let Some(pos) = pointer_pos
            && pos.distance(state.press_origin) >= DRAG_THRESHOLD_PX
        {
            state.active = true;
        }

        if state.active {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }

        let target_slot = pointer_pos.map(|pos| compute_target_slot(&self.item_rects, pos.y));

        if primary_down {
            if state.active {
                self.paint_drag_overlay(ui, tokens, &state, pointer_pos, target_slot);
                ui.ctx().request_repaint();
            }
            ui.ctx().data_mut(|d| d.insert_temp(self.id, state));
            return None;
        }

        // Pointer released — commit reorder if active and target differs from source.
        ui.ctx().data_mut(|d| d.remove::<SortableDragState>(self.id));
        if !state.active {
            return None;
        }

        let slot = target_slot?;
        let to = slot_to_target_index(state.source_idx, slot, self.item_count)?;
        Some(ReorderEvent {
            from: state.source_idx,
            to,
        })
    }

    fn paint_drag_overlay(
        &self,
        ui: &Ui,
        tokens: &ThemeTokens,
        state: &SortableDragState,
        pointer_pos: Option<Pos2>,
        target_slot: Option<usize>,
    ) {
        let clip_rect = ui.clip_rect();

        // 1. Subtle dim + dashed-feel outline over the source item slot.
        if let Some(Some(source_rect)) = self.item_rects.get(state.source_idx) {
            let dim_fill = color_with_alpha(
                tokens.bg_canvas,
                if tokens.is_dark { 120 } else { 110 },
            );
            ui.painter()
                .rect_filled(*source_rect, CornerRadius::same(8), dim_fill);
            ui.painter().rect_stroke(
                *source_rect,
                CornerRadius::same(8),
                Stroke::new(
                    1.2,
                    color_with_alpha(tokens.accent_primary, if tokens.is_dark { 110 } else { 90 }),
                ),
                StrokeKind::Inside,
            );
        }

        // 2. Crisp insertion indicator bar at the target gap.
        let overlay = ui
            .ctx()
            .layer_painter(LayerId::new(Order::Foreground, self.id.with("overlay")))
            .with_clip_rect(clip_rect.expand(6.0));

        if let Some(slot) = target_slot
            && slot != state.source_idx
            && slot != state.source_idx + 1
            && let Some((y, x_min, x_max)) = compute_indicator_line(&self.item_rects, slot)
        {
            let bar_col = tokens.accent_primary;
            let glow_col = color_with_alpha(bar_col, if tokens.is_dark { 70 } else { 55 });
            overlay.line_segment(
                [Pos2::new(x_min + 3.0, y), Pos2::new(x_max - 3.0, y)],
                Stroke::new(5.0, glow_col),
            );
            overlay.line_segment(
                [Pos2::new(x_min + 3.0, y), Pos2::new(x_max - 3.0, y)],
                Stroke::new(2.2, bar_col),
            );
            overlay.circle_filled(Pos2::new(x_min + 3.0, y), 3.2, bar_col);
            overlay.circle_filled(Pos2::new(x_max - 3.0, y), 3.2, bar_col);
        }

        // 3. Translucent floating ghost preview following the pointer vertically.
        if let Some(pos) = pointer_pos
            && let Some(Some(source_rect)) = self.item_rects.get(state.source_idx)
        {
            let ghost_top = pos.y - state.grab_offset_y;
            let ghost_rect = Rect::from_min_size(
                Pos2::new(source_rect.left(), ghost_top),
                Vec2::new(state.item_width, state.item_height),
            );
            let ghost_fill = color_with_alpha(
                blend_color(
                    tokens.bg_surface_elevated,
                    tokens.accent_primary,
                    if tokens.is_dark { 0.16 } else { 0.10 },
                ),
                if tokens.is_dark { 170 } else { 155 },
            );
            let ghost_stroke = Stroke::new(
                1.4,
                color_with_alpha(tokens.accent_primary, if tokens.is_dark { 210 } else { 185 }),
            );
            overlay.rect_filled(ghost_rect, CornerRadius::same(8), ghost_fill);
            overlay.rect_stroke(
                ghost_rect,
                CornerRadius::same(8),
                ghost_stroke,
                StrokeKind::Inside,
            );
        }
    }
}

/// Draws a 2×3 dot grip icon centered in `rect`.
fn paint_grip_dots(painter: &egui::Painter, rect: Rect, color: Color32) {
    let center = rect.center();
    let dx = 2.4;
    let dy = 3.4;
    let radius = 1.15;
    for row in [-1.0_f32, 0.0, 1.0] {
        for col in [-1.0_f32, 1.0] {
            painter.circle_filled(
                Pos2::new(center.x + col * dx, center.y + row * dy),
                radius,
                color,
            );
        }
    }
}

/// Computes the insertion slot (`0..=item_rects.len()`) for a given pointer Y.
fn compute_target_slot(item_rects: &[Option<Rect>], pointer_y: f32) -> usize {
    let mut slot = 0;
    for rect in item_rects.iter().flatten() {
        if pointer_y > rect.center().y {
            slot += 1;
        }
    }
    slot
}

/// Converts a `(source_idx, target_slot)` pair into the destination index for
/// `Vec::remove(source_idx)` followed by `Vec::insert(to, item)`.
/// Returns `None` when the drop would leave the list unchanged.
fn slot_to_target_index(source_idx: usize, target_slot: usize, item_count: usize) -> Option<usize> {
    if item_count <= 1 || source_idx >= item_count {
        return None;
    }
    let clamped_slot = target_slot.min(item_count);
    if clamped_slot == source_idx || clamped_slot == source_idx + 1 {
        return None;
    }
    let to = if clamped_slot < source_idx {
        clamped_slot
    } else {
        clamped_slot - 1
    };
    (to != source_idx && to < item_count).then_some(to)
}

/// Computes `(y, x_min, x_max)` for the drop indicator line at `slot`.
fn compute_indicator_line(item_rects: &[Option<Rect>], slot: usize) -> Option<(f32, f32, f32)> {
    let present: Vec<Rect> = item_rects.iter().copied().flatten().collect();
    if present.is_empty() {
        return None;
    }
    let x_min = present.iter().map(|r| r.left()).fold(f32::INFINITY, f32::min);
    let x_max = present
        .iter()
        .map(|r| r.right())
        .fold(f32::NEG_INFINITY, f32::max);
    let y = if slot == 0 {
        present[0].top() - 2.0
    } else if slot >= present.len() {
        present[present.len() - 1].bottom() + 2.0
    } else {
        (present[slot - 1].bottom() + present[slot].top()) * 0.5
    };
    Some((y, x_min, x_max))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_reorder_moves_items_both_directions() {
        let mut items = vec!["a", "b", "c", "d"];
        assert!(apply_reorder(&mut items, ReorderEvent { from: 0, to: 2 }));
        assert_eq!(items, vec!["b", "c", "a", "d"]);

        assert!(apply_reorder(&mut items, ReorderEvent { from: 3, to: 1 }));
        assert_eq!(items, vec!["b", "d", "c", "a"]);

        // No-op and out-of-bounds return false
        assert!(!apply_reorder(&mut items, ReorderEvent { from: 1, to: 1 }));
        assert!(!apply_reorder(&mut items, ReorderEvent { from: 0, to: 9 }));
    }

    #[test]
    fn remap_index_tracks_edited_item_across_reorders() {
        // Dragged item itself
        assert_eq!(
            remap_index_after_reorder(1, ReorderEvent { from: 1, to: 3 }),
            3
        );
        // Item shifted up when an earlier item moves past it
        assert_eq!(
            remap_index_after_reorder(2, ReorderEvent { from: 0, to: 3 }),
            1
        );
        // Item shifted down when a later item moves before it
        assert_eq!(
            remap_index_after_reorder(1, ReorderEvent { from: 3, to: 1 }),
            2
        );
        // Unaffected item
        assert_eq!(
            remap_index_after_reorder(0, ReorderEvent { from: 2, to: 3 }),
            0
        );
    }

    #[test]
    fn target_slot_and_index_conversion_match_visual_gaps() {
        let rects = vec![
            Some(Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(100.0, 40.0))),
            Some(Rect::from_min_max(Pos2::new(0.0, 46.0), Pos2::new(100.0, 86.0))),
            Some(Rect::from_min_max(Pos2::new(0.0, 92.0), Pos2::new(100.0, 132.0))),
        ];
        assert_eq!(compute_target_slot(&rects, 10.0), 0);
        assert_eq!(compute_target_slot(&rects, 50.0), 1);
        assert_eq!(compute_target_slot(&rects, 70.0), 2);
        assert_eq!(compute_target_slot(&rects, 120.0), 3);

        // Dragging item 0: slots 0 and 1 are no-ops; slot 2 -> idx 1; slot 3 -> idx 2.
        assert_eq!(slot_to_target_index(0, 0, 3), None);
        assert_eq!(slot_to_target_index(0, 1, 3), None);
        assert_eq!(slot_to_target_index(0, 2, 3), Some(1));
        assert_eq!(slot_to_target_index(0, 3, 3), Some(2));

        // Dragging item 2: slot 0 -> idx 0; slot 1 -> idx 1; slots 2 and 3 are no-ops.
        assert_eq!(slot_to_target_index(2, 0, 3), Some(0));
        assert_eq!(slot_to_target_index(2, 1, 3), Some(1));
        assert_eq!(slot_to_target_index(2, 2, 3), None);
        assert_eq!(slot_to_target_index(2, 3, 3), None);
    }
}
