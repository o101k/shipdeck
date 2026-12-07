use egui::{
    AsIdSalt, Color32, CornerRadius, FontFamily, FontId, Frame, Margin, Pos2, Rect, Response,
    RichText, Sense, Stroke, StrokeKind, Ui, Vec2, Widget,
};

use crate::model::{MissionStatus, StageKind};

use super::icon::UiIcon;
use super::motion::{
    DURATION_FAST, DURATION_MICRO, DURATION_MEDIUM, DURATION_SLOW, anim_bool, anim_bool_eased,
    click_pulse, ease_out_back_subtle, motion_enabled, paint_click_ring, paint_elevated_glow,
    paint_pulsing_status_dot, paint_sheen_sweep, paint_top_specular_edge, pulse_wave,
};
use super::theme::{
    ThemeTokens, blend_color, color_with_alpha, darken_color, lighten_color, semibold_family,
};

const FOCUS_ANCHOR_ID_KEY: &str = "shipdeck_focus_anchor_state";

/// Logical top-level application workspaces for `F6` / `Shift+F6` pane cycling
/// and region-aware focus restoration (WAI-ARIA Landmark / Desktop Pane pattern).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WorkspaceRegion {
    TopBar = 0,
    Sidebar = 1,
    MainForm = 2,
}

impl WorkspaceRegion {
    fn index(self) -> usize {
        self as usize
    }

    fn from_index(idx: usize) -> Self {
        match idx % 3 {
            0 => Self::TopBar,
            1 => Self::Sidebar,
            _ => Self::MainForm,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PendingFocus {
    FormEntry,
    Slot(&'static str),
    Id(egui::Id),
}

#[derive(Clone, Default)]
struct FocusAnchorState {
    prev_order: Vec<(egui::Id, Rect)>,
    curr_order: Vec<(egui::Id, Rect)>,
    prev_form_entry_id: Option<egui::Id>,
    curr_form_entry_id: Option<egui::Id>,
    last_focused_in_region: [Option<egui::Id>; 3],
    pending_focus: Option<PendingFocus>,
    pending_focus_ttl: u8,
    modal_open: bool,
    keyboard_focus_visible: bool,
    last_click_pos: Option<Pos2>,
    top_bar_bottom: Option<f32>,
    left_rail_right: Option<f32>,
}

/// Returns `true` when visual keyboard focus indicators (focus rings) should be painted.
///
/// Follows `:focus-visible` semantics:
/// - Cleared (`false`) on pointer/mouse button interactions so mouse clicks do not leave
///   persistent focus rings behind, while logical focus still supports subsequent Tab/arrow
///   navigation and text editing.
/// - Enabled (`true`) on keyboard navigation (`Tab`, `Shift+Tab`, `F6`, `Escape`, composite
///   group arrow keys, global navigation shortcuts, keyboard button activation, or AccessKit
///   focus requests).
pub fn is_keyboard_focus_visible(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<FocusAnchorState>(focus_anchor_id()))
        .is_some_and(|s| s.keyboard_focus_visible)
}

/// Explicitly sets whether visual keyboard focus rings are currently shown.
pub fn set_keyboard_focus_visible(ctx: &egui::Context, visible: bool) {
    let id = focus_anchor_id();
    ctx.data_mut(|d| {
        let state = d.get_temp_mut_or_default::<FocusAnchorState>(id);
        state.keyboard_focus_visible = visible;
    });
}

fn focus_anchor_id() -> egui::Id {
    egui::Id::unique(FOCUS_ANCHOR_ID_KEY)
}

fn effective_top_bar_bottom(state: &FocusAnchorState) -> f32 {
    state.top_bar_bottom.unwrap_or(48.0)
}

fn effective_left_rail_right(state: &FocusAnchorState) -> f32 {
    state.left_rail_right.unwrap_or(0.0)
}

/// Runs once at the beginning of each UI frame (before panels and widgets render):
/// - Rotates the recorded focusable widget order & active form entry control from the previous frame
/// - Remembers the last focused control in each workspace (`TopBar`, `Sidebar`, `MainForm`)
/// - Handles `F6` / `Shift+F6` workspace pane cycling
/// - Records pointer click coordinates as a sequential focus anchor
/// - When nothing is focused and the user presses Tab / Shift+Tab after clicking somewhere,
///   starts keyboard focus from the nearest widget in reading order instead of jumping to the start.
pub fn begin_focus_frame(ctx: &egui::Context, command_palette_open: bool) {
    let id = focus_anchor_id();
    let mut state = ctx
        .data(|d| d.get_temp::<FocusAnchorState>(id))
        .unwrap_or_default();

    state.modal_open = command_palette_open;

    if ctx.current_pass_index() == 0 {
        if !state.curr_order.is_empty() {
            state.prev_order = std::mem::take(&mut state.curr_order);
        }
        state.prev_form_entry_id = state.curr_form_entry_id.take();

        if state.pending_focus_ttl > 0 {
            state.pending_focus_ttl -= 1;
            if state.pending_focus_ttl == 0 {
                state.pending_focus = None;
            } else if matches!(state.pending_focus, Some(PendingFocus::Id(_))) {
                ctx.request_repaint();
            }
        }
    } else {
        state.curr_order.clear();
        state.curr_form_entry_id = None;
    }

    let top_b = effective_top_bar_bottom(&state);
    let left_r = effective_left_rail_right(&state);

    if let Some(focused_id) = ctx.memory(|m| m.focused())
        && let Some((_, rect)) = state.prev_order.iter().find(|(wid, _)| *wid == focused_id)
    {
        let region = focus_region_for_point(rect.center(), top_b, left_r);
        state.last_focused_in_region[region.index()] = Some(focused_id);
    }

    if ctx.current_pass_index() == 0 {
        let (pointer_interacted, keyboard_focus_triggered) = ctx.input(|i| {
            let ptr = i.pointer.any_pressed()
                || i.pointer.any_released()
                || i.pointer.any_click()
                || i.events
                    .iter()
                    .any(|e| matches!(e, egui::Event::PointerButton { .. }));
            let kb = i.events.iter().any(|e| match e {
                egui::Event::Key {
                    pressed: true,
                    key,
                    modifiers,
                    ..
                } => {
                    matches!(key, egui::Key::Tab | egui::Key::F6 | egui::Key::Escape)
                        || (modifiers.command
                            && matches!(
                                key,
                                egui::Key::Num1
                                    | egui::Key::Num2
                                    | egui::Key::Num3
                                    | egui::Key::N
                                    | egui::Key::K
                            ))
                }
                egui::Event::AccessKitActionRequest(req) => {
                    req.action == egui::accesskit::Action::Focus
                }
                _ => false,
            });
            (ptr, kb)
        });
        if pointer_interacted {
            state.keyboard_focus_visible = false;
        } else if keyboard_focus_triggered {
            state.keyboard_focus_visible = true;
        }
    }

    if !command_palette_open && ctx.current_pass_index() == 0 {
        let f6_dir = ctx.input_mut(|i| {
            if i.consume_key(egui::Modifiers::SHIFT, egui::Key::F6) {
                Some(false)
            } else if i.consume_key(egui::Modifiers::NONE, egui::Key::F6) {
                Some(true)
            } else {
                None
            }
        });
        if let Some(forward) = f6_dir {
            cycle_workspace_focus_inner(&mut state, ctx, forward);
        }

        let (clicked_pos, escape_pressed, tab_dir) = ctx.input(|i| {
            let click_pos = if i.pointer.primary_clicked() {
                i.pointer.interact_pos()
            } else {
                None
            };
            let esc = i.key_pressed(egui::Key::Escape);
            let tab = if i.key_pressed(egui::Key::Tab) {
                if i.modifiers.shift_only() {
                    Some(egui::FocusDirection::Previous)
                } else if !i.modifiers.any() {
                    Some(egui::FocusDirection::Next)
                } else {
                    None
                }
            } else {
                None
            };
            (click_pos, esc, tab)
        });

        if let Some(pos) = clicked_pos {
            state.last_click_pos = Some(pos);
        }
        if escape_pressed {
            state.last_click_pos = None;
        }

        if let Some(dir) = tab_dir
            && ctx.memory(|m| m.focused()).is_none()
            && let Some(click_pos) = state.last_click_pos
            && let Some(target_id) = pick_focus_target_from_click(&state, click_pos, dir)
        {
            ctx.memory_mut(|m| {
                m.request_focus(target_id);
                m.move_focus(egui::FocusDirection::None);
            });
            state.last_click_pos = None;
        }
    }

    ctx.data_mut(|d| d.insert_temp(id, state));
}

/// Cycles keyboard focus between primary application workspaces (`TopBar`, `Sidebar`, `MainForm`),
/// restoring the remembered widget per workspace or landing on its entry control.
pub fn cycle_workspace_focus(ctx: &egui::Context, forward: bool) {
    let id = focus_anchor_id();
    let mut state = ctx
        .data(|d| d.get_temp::<FocusAnchorState>(id))
        .unwrap_or_default();
    cycle_workspace_focus_inner(&mut state, ctx, forward);
    ctx.data_mut(|d| d.insert_temp(id, state));
}

fn cycle_workspace_focus_inner(
    state: &mut FocusAnchorState,
    ctx: &egui::Context,
    forward: bool,
) {
    if state.prev_order.is_empty() {
        return;
    }
    let top_b = effective_top_bar_bottom(state);
    let left_r = effective_left_rail_right(state);

    let current_region = ctx
        .memory(|m| m.focused())
        .and_then(|focused_id| {
            state
                .prev_order
                .iter()
                .find(|(id, _)| *id == focused_id)
                .map(|(_, rect)| focus_region_for_point(rect.center(), top_b, left_r))
        })
        .or_else(|| {
            state
                .last_click_pos
                .map(|p| focus_region_for_point(p, top_b, left_r))
        });

    let candidate_order: [WorkspaceRegion; 3] = match (current_region, forward) {
        (None, true) => [
            WorkspaceRegion::MainForm,
            WorkspaceRegion::Sidebar,
            WorkspaceRegion::TopBar,
        ],
        (None, false) => [
            WorkspaceRegion::Sidebar,
            WorkspaceRegion::TopBar,
            WorkspaceRegion::MainForm,
        ],
        (Some(cur), true) => [
            WorkspaceRegion::from_index(cur.index() + 1),
            WorkspaceRegion::from_index(cur.index() + 2),
            cur,
        ],
        (Some(cur), false) => [
            WorkspaceRegion::from_index(cur.index() + 2),
            WorkspaceRegion::from_index(cur.index() + 1),
            cur,
        ],
    };

    for target_region in candidate_order {
        if let Some(target_id) = pick_focus_target_in_region(state, target_region, top_b, left_r) {
            state.last_click_pos = None;
            state.keyboard_focus_visible = true;
            state.last_focused_in_region[target_region.index()] = Some(target_id);
            ctx.memory_mut(|m| {
                m.request_focus(target_id);
                m.move_focus(egui::FocusDirection::None);
            });
            ctx.request_repaint();
            return;
        }
    }
}

fn pick_focus_target_in_region(
    state: &FocusAnchorState,
    region: WorkspaceRegion,
    top_b: f32,
    left_r: f32,
) -> Option<egui::Id> {
    if let Some(remembered) = state.last_focused_in_region[region.index()]
        && state.prev_order.iter().any(|(id, rect)| {
            *id == remembered && focus_region_for_point(rect.center(), top_b, left_r) == region
        })
    {
        return Some(remembered);
    }
    if region == WorkspaceRegion::MainForm
        && let Some(entry_id) = state.prev_form_entry_id
        && state.prev_order.iter().any(|(id, _)| *id == entry_id)
    {
        return Some(entry_id);
    }
    state
        .prev_order
        .iter()
        .find(|(_, rect)| focus_region_for_point(rect.center(), top_b, left_r) == region)
        .map(|(id, _)| *id)
}

/// Requests programmatic keyboard focus on the first interactive control of the newly active
/// form/step workspace (WAI-ARIA multi-step wizard & SPA route transition best practice).
pub fn request_form_entry_focus(ctx: &egui::Context) {
    let id = focus_anchor_id();
    ctx.data_mut(|d| {
        let state = d.get_temp_mut_or_default::<FocusAnchorState>(id);
        state.pending_focus = Some(PendingFocus::FormEntry);
        state.pending_focus_ttl = 2;
        state.last_focused_in_region[WorkspaceRegion::MainForm.index()] = None;
        state.last_click_pos = None;
    });
    ctx.request_repaint();
}

/// Requests programmatic keyboard focus on a named focus slot (used for inline disclosures,
/// confirmation safe defaults, validation error focus, and focus restoration on cancel).
pub fn request_focus_slot(ctx: &egui::Context, slot: &'static str) {
    let id = focus_anchor_id();
    ctx.data_mut(|d| {
        let state = d.get_temp_mut_or_default::<FocusAnchorState>(id);
        state.pending_focus = Some(PendingFocus::Slot(slot));
        state.pending_focus_ttl = 2;
        state.last_click_pos = None;
    });
    ctx.request_repaint();
}

/// Restores keyboard focus directly to a previously saved widget ID (e.g., when closing a modal
/// or collapsing an inline editor).
pub fn restore_focus_id(ctx: &egui::Context, target_id: egui::Id) {
    let id = focus_anchor_id();
    ctx.data_mut(|d| {
        let state = d.get_temp_mut_or_default::<FocusAnchorState>(id);
        state.pending_focus = Some(PendingFocus::Id(target_id));
        state.pending_focus_ttl = 4;
        state.last_click_pos = None;
    });
    ctx.memory_mut(|m| {
        m.request_focus(target_id);
        m.move_focus(egui::FocusDirection::None);
    });
    ctx.request_repaint();
}

/// Marks `resp` as the primary entry control of the active `MainForm` workspace and claims
/// focus immediately whenever [`request_form_entry_focus`] is pending.
pub fn claim_form_entry_focus(ui: &Ui, resp: &Response) {
    if !resp.enabled() {
        return;
    }
    let id = focus_anchor_id();
    let mut claimed = false;
    ui.ctx().data_mut(|d| {
        let state = d.get_temp_mut_or_default::<FocusAnchorState>(id);
        if state.curr_form_entry_id.is_none() {
            state.curr_form_entry_id = Some(resp.id);
        }
        if state.pending_focus == Some(PendingFocus::FormEntry) {
            state.pending_focus = None;
            state.pending_focus_ttl = 0;
            state.last_focused_in_region[WorkspaceRegion::MainForm.index()] = Some(resp.id);
            claimed = true;
        }
    });
    if claimed {
        resp.request_focus();
        resp.scroll_to_me(None);
        ui.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
        ui.ctx().request_repaint();
    }
}

/// Claims keyboard focus for `resp` if [`request_focus_slot`] matches `slot`.
pub fn claim_focus_slot(ui: &Ui, resp: &Response, slot: &'static str) {
    if !resp.enabled() {
        return;
    }
    let id = focus_anchor_id();
    let mut claimed = false;
    ui.ctx().data_mut(|d| {
        let state = d.get_temp_mut_or_default::<FocusAnchorState>(id);
        if state.pending_focus == Some(PendingFocus::Slot(slot)) {
            state.pending_focus = None;
            state.pending_focus_ttl = 0;
            claimed = true;
        }
    });
    if claimed {
        resp.request_focus();
        resp.scroll_to_me(None);
        ui.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
        ui.ctx().request_repaint();
    }
}

/// Consumes plain `Escape` for an inline disclosure or confirmation only when no foreground modal
/// (such as the Command Palette) is active, so background workspaces never steal `Escape` from modals.
pub fn consume_escape_in_workspace(ui: &Ui) -> bool {
    let modal_open = ui
        .ctx()
        .data(|d| d.get_temp::<FocusAnchorState>(focus_anchor_id()))
        .is_some_and(|s| s.modal_open);
    if modal_open || !ui.ctx().memory(|m| m.is_above_modal_layer(ui.layer_id())) {
        return false;
    }
    ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
}

/// Adds WAI-ARIA APG `ArrowLeft` / `ArrowRight` / `Home` / `End` keyboard navigation across a
/// horizontal group of focusable controls (e.g., stepper pills, segmented tabs, option cards,
/// filter chips, or color swatches), wrapping cleanly across enabled items.
pub fn handle_horizontal_group_arrows(ui: &Ui, items: &[(egui::Id, bool)]) {
    let modal_open = ui
        .ctx()
        .data(|d| d.get_temp::<FocusAnchorState>(focus_anchor_id()))
        .is_some_and(|s| s.modal_open);
    if modal_open || !ui.ctx().memory(|m| m.is_above_modal_layer(ui.layer_id())) {
        return;
    }
    let Some(cur_idx) = items
        .iter()
        .position(|&(id, enabled)| enabled && ui.ctx().memory(|m| m.has_focus(id)))
    else {
        return;
    };

    let len = items.len();
    if len <= 1 {
        return;
    }

    let target_idx = ui.input_mut(|i| {
        if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight) {
            (1..=len)
                .map(|off| (cur_idx + off) % len)
                .find(|&idx| items[idx].1)
        } else if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft) {
            (1..=len)
                .map(|off| (cur_idx + len - off) % len)
                .find(|&idx| items[idx].1)
        } else if i.consume_key(egui::Modifiers::NONE, egui::Key::Home) {
            items.iter().position(|&(_, enabled)| enabled)
        } else if i.consume_key(egui::Modifiers::NONE, egui::Key::End) {
            items.iter().rposition(|&(_, enabled)| enabled)
        } else {
            None
        }
    });

    if let Some(next_idx) = target_idx
        && next_idx != cur_idx
    {
        let next_id = items[next_idx].0;
        set_keyboard_focus_visible(ui.ctx(), true);
        ui.memory_mut(|m| {
            m.request_focus(next_id);
            m.move_focus(egui::FocusDirection::None);
        });
        ui.ctx().request_repaint();
    }
}

/// Records the panel boundaries used for region-aware Tab anchoring and workspace cycling.
pub fn set_focus_region_bounds(
    ctx: &egui::Context,
    top_bar_bottom: Option<f32>,
    left_rail_right: Option<f32>,
) {
    let id = focus_anchor_id();
    ctx.data_mut(|d| {
        let state = d.get_temp_mut_or_default::<FocusAnchorState>(id);
        if let Some(b) = top_bar_bottom {
            state.top_bar_bottom = Some(b);
        }
        if let Some(r) = left_rail_right {
            state.left_rail_right = Some(r);
        }
    });
}

/// Anchors the next Tab press to the top of the main content area (used when switching views
/// from an unmounted button inside the central panel so Tab doesn't reset to the top bar).
pub fn anchor_focus_to_central_panel(ctx: &egui::Context) {
    let id = focus_anchor_id();
    ctx.data_mut(|d| {
        let state = d.get_temp_mut_or_default::<FocusAnchorState>(id);
        let top_b = effective_top_bar_bottom(state);
        let left_r = effective_left_rail_right(state);
        if let Some(pos) = state.last_click_pos
            && pos.y > top_b
            && pos.x > left_r
        {
            state.last_click_pos = Some(Pos2::new(left_r + 1.0, top_b + 1.0));
        }
    });
}

/// Records an enabled focusable widget in this frame's visual Tab order.
pub fn register_focusable(ui: &Ui, resp: &Response) {
    if !resp.enabled()
        || resp.rect.any_nan()
        || resp.rect.width() <= 0.0
        || resp.rect.height() <= 0.0
    {
        return;
    }
    let above_modal = ui.ctx().memory(|m| m.is_above_modal_layer(ui.layer_id()));
    let id = focus_anchor_id();
    let mut claimed = false;
    ui.ctx().data_mut(|d| {
        let state = d.get_temp_mut_or_default::<FocusAnchorState>(id);
        state.curr_order.push((resp.id, resp.rect));
        if above_modal && state.pending_focus == Some(PendingFocus::Id(resp.id)) {
            state.pending_focus = None;
            state.pending_focus_ttl = 0;
            claimed = true;
        }
    });
    if claimed && !resp.has_focus() {
        resp.request_focus();
        ui.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
        ui.ctx().request_repaint();
    }
}

fn focus_region_for_point(
    pos: Pos2,
    top_bar_bottom: f32,
    left_rail_right: f32,
) -> WorkspaceRegion {
    if pos.y <= top_bar_bottom {
        WorkspaceRegion::TopBar
    } else if left_rail_right > 0.0 && pos.x <= left_rail_right {
        WorkspaceRegion::Sidebar
    } else {
        WorkspaceRegion::MainForm
    }
}

fn pick_focus_target_from_click(
    state: &FocusAnchorState,
    click_pos: Pos2,
    dir: egui::FocusDirection,
) -> Option<egui::Id> {
    if state.prev_order.is_empty() {
        return None;
    }
    let top_b = effective_top_bar_bottom(state);
    let left_r = effective_left_rail_right(state);
    let click_region = focus_region_for_point(click_pos, top_b, left_r);

    match dir {
        egui::FocusDirection::Next => {
            if let Some((id, _)) = state.prev_order.iter().find(|(_, rect)| {
                focus_region_for_point(rect.center(), top_b, left_r) == click_region
                    && rect.bottom() >= click_pos.y
                    && (rect.top() > click_pos.y || rect.right() >= click_pos.x)
            }) {
                return Some(*id);
            }
            for step in 1..=2 {
                let next_region = WorkspaceRegion::from_index(click_region.index() + step);
                if let Some((id, _)) = state.prev_order.iter().find(|(_, rect)| {
                    focus_region_for_point(rect.center(), top_b, left_r) == next_region
                }) {
                    return Some(*id);
                }
            }
            state.prev_order.first().map(|(id, _)| *id)
        }
        egui::FocusDirection::Previous => {
            if let Some((id, _)) = state.prev_order.iter().rev().find(|(_, rect)| {
                focus_region_for_point(rect.center(), top_b, left_r) == click_region
                    && rect.top() <= click_pos.y
                    && (rect.bottom() < click_pos.y || rect.left() <= click_pos.x)
            }) {
                return Some(*id);
            }
            for step in 1..=2 {
                let prev_region = WorkspaceRegion::from_index(click_region.index() + 3 - step);
                if let Some((id, _)) = state.prev_order.iter().rev().find(|(_, rect)| {
                    focus_region_for_point(rect.center(), top_b, left_r) == prev_region
                }) {
                    return Some(*id);
                }
            }
            state.prev_order.last().map(|(id, _)| *id)
        }
        _ => None,
    }
}

/// Right-aligns a horizontal group of widgets while creating them in natural **left-to-right**
/// visual order so keyboard Tab traversal matches reading order instead of going backwards.
pub fn right_aligned_horizontal<R>(
    ui: &mut Ui,
    id_salt: impl AsIdSalt,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    let id = ui.make_persistent_id(id_salt);
    let last_w = ui.ctx().data(|d| d.get_temp::<f32>(id));
    let avail = ui.available_size_before_wrap().x;
    if let Some(w) = last_w {
        let pad = (avail - w - 1.0).max(0.0);
        if pad > 0.0 {
            ui.add_space(pad);
        }
    }
    let resp = ui.horizontal(add_contents);
    let measured_w = resp.response.rect.width();
    if last_w.is_none_or(|prev| (prev - measured_w).abs() > 1.0) {
        ui.ctx().data_mut(|d| d.insert_temp(id, measured_w));
        ui.ctx().request_discard("right_aligned_horizontal_measure");
    }
    resp.inner
}

fn expand_corner_radius(r: CornerRadius, delta: u8) -> CornerRadius {
    CornerRadius {
        nw: r.nw.saturating_add(delta),
        ne: r.ne.saturating_add(delta),
        sw: r.sw.saturating_add(delta),
        se: r.se.saturating_add(delta),
    }
}

/// Paints a crisp, accessible keyboard focus ring around `rect` without causing any layout shift.
pub fn paint_focus_ring(
    ui: &Ui,
    rect: Rect,
    corner_radius: CornerRadius,
    tokens: &ThemeTokens,
    on_filled_accent: bool,
) {
    paint_focus_ring_animated(ui, rect, corner_radius, tokens, on_filled_accent, 1.0);
}

/// Paints a smoothly animated keyboard focus ring (`focus_t` in `0.0..=1.0`) that settles inward
/// onto `rect` as focus arrives and fades cleanly as focus leaves.
pub fn paint_focus_ring_animated(
    ui: &Ui,
    rect: Rect,
    corner_radius: CornerRadius,
    tokens: &ThemeTokens,
    on_filled_accent: bool,
    focus_t: f32,
) {
    let t = focus_t.clamp(0.0, 1.0);
    if t <= 0.01 || !ui.is_rect_visible(rect) {
        return;
    }
    let ring_col = tokens.focus_ring_color(on_filled_accent);
    let settle_extra = (1.0 - t) * 2.5;
    let halo_alpha = (75.0 * t).round() as u8;
    let main_alpha = (255.0 * t).round() as u8;
    let painter = ui.painter();
    // Soft outer halo for contrast against any background
    painter.rect_stroke(
        rect.expand(2.5 + settle_extra),
        expand_corner_radius(corner_radius, 3),
        Stroke::new(2.0, color_with_alpha(ring_col, halo_alpha)),
        StrokeKind::Outside,
    );
    // Crisp primary focus ring
    painter.rect_stroke(
        rect.expand(1.0 + settle_extra * 0.65),
        expand_corner_radius(corner_radius, 1),
        Stroke::new(2.0, color_with_alpha(ring_col, main_alpha)),
        StrokeKind::Outside,
    );
}

/// Applies shared keyboard & pointer accessibility behaviors to an interactive widget response:
/// - Registers the widget in this frame's visual Tab order
/// - Gives keyboard focus on primary pointer click when `focus_on_click` is true so subsequent
///   Tab / Shift+Tab navigation continues right from the clicked control
/// - Scrolls the widget into view when it newly receives keyboard focus (Tab / Shift+Tab / arrows)
/// - Paints a high-contrast animated outer focus ring while focused
/// - Sets pointing-hand cursor on hover when enabled, or not-allowed cursor when disabled
pub fn finalize_interactive_response(
    ui: &Ui,
    resp: &Response,
    corner_radius: CornerRadius,
    tokens: &ThemeTokens,
    on_filled_accent: bool,
) {
    finalize_interactive_response_with_options(
        ui,
        resp,
        corner_radius,
        tokens,
        on_filled_accent,
        true,
    );
}

pub fn finalize_interactive_response_with_options(
    ui: &Ui,
    resp: &Response,
    corner_radius: CornerRadius,
    tokens: &ThemeTokens,
    on_filled_accent: bool,
    focus_on_click: bool,
) {
    let is_focusable = resp.sense.is_focusable();
    if is_focusable {
        register_focusable(ui, resp);
    }
    if focus_on_click
        && is_focusable
        && resp.enabled()
        && resp.clicked_by(egui::PointerButton::Primary)
    {
        resp.request_focus();
    }
    let activated_by_keyboard = resp.has_focus()
        && resp.clicked()
        && ui.input(|i| {
            !i.pointer.any_pressed()
                && !i.pointer.any_released()
                && !i.events
                    .iter()
                    .any(|e| matches!(e, egui::Event::PointerButton { .. }))
                && (i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Space))
        });
    if activated_by_keyboard {
        set_keyboard_focus_visible(ui.ctx(), true);
    }
    let focus_visible = is_keyboard_focus_visible(ui.ctx());
    if resp.gained_focus() && focus_visible {
        resp.scroll_to_me(None);
    }
    let focus_t = anim_bool(
        ui.ctx(),
        resp.id.with("focus_ring"),
        resp.has_focus() && focus_visible,
        DURATION_MICRO,
    );
    if focus_t > 0.01 {
        paint_focus_ring_animated(ui, resp.rect, corner_radius, tokens, on_filled_accent, focus_t);
    }
    if resp.enabled() && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    } else if !resp.enabled() && resp.contains_pointer() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::NotAllowed);
    }
}

/// Enhances built-in egui widgets (e.g. `Checkbox`, `ComboBox`, `TextEdit`, `menu_button`)
/// with visual Tab order registration, scroll-into-view on keyboard focus, and a matching
/// animated outer focus ring when navigating via keyboard.
pub fn enhance_standard_focus(
    ui: &Ui,
    resp: &Response,
    corner_radius: u8,
    tokens: &ThemeTokens,
) {
    register_focusable(ui, resp);
    let focus_visible = is_keyboard_focus_visible(ui.ctx());
    if resp.gained_focus() && focus_visible {
        resp.scroll_to_me(None);
    }
    let focus_t = anim_bool(
        ui.ctx(),
        resp.id.with("std_focus_ring"),
        resp.has_focus() && focus_visible,
        DURATION_MICRO,
    );
    if focus_t > 0.01 {
        paint_focus_ring_animated(
            ui,
            resp.rect,
            CornerRadius::same(corner_radius),
            tokens,
            false,
            focus_t,
        );
    }
}

/// Like [`enhance_standard_focus`], while keeping egui's built-in `Checkbox` from staying stuck
/// in active-focus styling after a mouse click (`last_click_pos` keeps `Tab` anchored here).
pub fn enhance_checkbox_focus(
    ui: &Ui,
    resp: &Response,
    tokens: &ThemeTokens,
) {
    let pointer_clicked = resp.enabled()
        && resp.clicked_by(egui::PointerButton::Primary)
        && ui.input(|i| {
            i.pointer.primary_clicked()
                || i.pointer.any_released()
                || i.events
                    .iter()
                    .any(|e| matches!(e, egui::Event::PointerButton { .. }))
        });
    if pointer_clicked {
        if resp.has_focus() {
            resp.surrender_focus();
        } else if let Some(prev) = ui.memory(|m| m.focused()) {
            ui.memory_mut(|m| m.surrender_focus(prev));
        }
    }
    enhance_standard_focus(ui, resp, 4, tokens);
}

/// Visual tone for [`StyledButton`], with full idle, hover, pressed/click, focus, and disabled states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonTone {
    /// Solid primary Electric Violet CTA with white text.
    Primary,
    /// Solid filled accent CTA (e.g. Mint Save/Start, Coral Confirm Delete) with white text.
    SolidAccent(Color32),
    /// Tinted accent button with accent border and accent/primary text.
    SoftAccent(Color32),
    /// Surface button (elevated surface + subtle border).
    Secondary,
    /// Transparent until hovered, pressed, or selected.
    Ghost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ButtonFontStyle {
    Regular,
    SemiBold,
    Monospace,
    Italic,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum ButtonIconSpec {
    Static(UiIcon),
    DisclosureChevron(bool),
}

fn resolve_button_icon(
    ctx: &egui::Context,
    btn_id: egui::Id,
    salt: &str,
    spec: ButtonIconSpec,
) -> UiIcon {
    match spec {
        ButtonIconSpec::Static(icon) => icon,
        ButtonIconSpec::DisclosureChevron(open) => {
            UiIcon::chevron_animated(anim_bool(ctx, btn_id.with(salt), open, DURATION_FAST))
        }
    }
}

/// Accessible button widget with consistent hover, pressed/click, keyboard focus ring,
/// toggle semantics (`selected`), and disabled feedback across Light and Dark themes.
#[must_use = "Add StyledButton with `ui.add(...)` or `ui.add_enabled(...)`"]
pub struct StyledButton<'a> {
    tokens: &'a ThemeTokens,
    label: String,
    tone: ButtonTone,
    font_size: f32,
    font_style: ButtonFontStyle,
    text_color_override: Option<Color32>,
    fill_override: Option<Color32>,
    corner_radius: u8,
    min_size: Vec2,
    padding: Vec2,
    selected: Option<bool>,
    selected_accent: Option<Color32>,
    managed_selected_bg: bool,
    accessible_label: Option<String>,
    focus_on_click: bool,
    focusable: bool,
    id_override: Option<egui::Id>,
    leading_icon: Option<ButtonIconSpec>,
    trailing_icon: Option<ButtonIconSpec>,
    icon_size: Option<f32>,
    icon_gap: f32,
}

impl<'a> StyledButton<'a> {
    pub fn new(tokens: &'a ThemeTokens, label: impl Into<String>, tone: ButtonTone) -> Self {
        Self {
            tokens,
            label: label.into(),
            tone,
            font_size: 12.0,
            font_style: ButtonFontStyle::Regular,
            text_color_override: None,
            fill_override: None,
            corner_radius: 8,
            min_size: Vec2::ZERO,
            padding: Vec2::new(10.0, 5.5),
            selected: None,
            selected_accent: None,
            managed_selected_bg: false,
            accessible_label: None,
            focus_on_click: true,
            focusable: true,
            id_override: None,
            leading_icon: None,
            trailing_icon: None,
            icon_size: None,
            icon_gap: 5.0,
        }
    }

    /// Creates an icon-only button; callers must provide `.accessible_label(...)`.
    pub fn icon(tokens: &'a ThemeTokens, icon: UiIcon, tone: ButtonTone) -> Self {
        Self::new(tokens, "", tone).leading_icon(icon)
    }

    pub fn leading_icon(mut self, icon: UiIcon) -> Self {
        self.leading_icon = Some(ButtonIconSpec::Static(icon));
        self
    }

    pub fn trailing_icon(mut self, icon: UiIcon) -> Self {
        self.trailing_icon = Some(ButtonIconSpec::Static(icon));
        self
    }

    /// Appends a trailing disclosure chevron that smoothly rotates `0..180deg` with `open`.
    pub fn disclosure_chevron(mut self, open: bool) -> Self {
        self.trailing_icon = Some(ButtonIconSpec::DisclosureChevron(open));
        self
    }

    pub fn icon_size(mut self, size: f32) -> Self {
        self.icon_size = Some(size);
        self
    }

    pub fn icon_gap(mut self, gap: f32) -> Self {
        self.icon_gap = gap;
        self
    }

    pub fn font_size(mut self, size: f32) -> Self {
        self.font_size = size;
        self
    }

    pub fn strong(mut self) -> Self {
        self.font_style = ButtonFontStyle::SemiBold;
        self
    }

    pub fn monospace(mut self) -> Self {
        self.font_style = ButtonFontStyle::Monospace;
        self
    }

    pub fn italics(mut self) -> Self {
        self.font_style = ButtonFontStyle::Italic;
        self
    }

    pub fn text_color(mut self, color: Color32) -> Self {
        self.text_color_override = Some(color);
        self
    }

    pub fn fill_override(mut self, fill: Color32) -> Self {
        self.fill_override = Some(fill);
        self
    }

    pub fn corner_radius(mut self, radius: u8) -> Self {
        self.corner_radius = radius;
        self
    }

    pub fn min_size(mut self, min_size: Vec2) -> Self {
        self.min_size = min_size;
        self
    }

    pub fn padding(mut self, padding: Vec2) -> Self {
        self.padding = padding;
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = Some(selected);
        self
    }

    pub fn selected_accent(mut self, accent: Color32) -> Self {
        self.selected_accent = Some(accent);
        self
    }

    /// Suppresses the button's static selected fill/border so a parent segmented control
    /// can paint a smooth gliding active pill behind the buttons.
    pub fn managed_selected_bg(mut self, enabled: bool) -> Self {
        self.managed_selected_bg = enabled;
        self
    }

    pub fn accessible_label(mut self, label: impl Into<String>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    pub fn focus_on_click(mut self, enabled: bool) -> Self {
        self.focus_on_click = enabled;
        self
    }

    pub fn focusable(mut self, enabled: bool) -> Self {
        self.focusable = enabled;
        self
    }

    pub fn id(mut self, id: egui::Id) -> Self {
        self.id_override = Some(id);
        self
    }
}

impl Widget for StyledButton<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let tokens = self.tokens;
        let enabled = ui.is_enabled();
        let is_selected = self.selected.unwrap_or(false);

        let has_text = !self.label.is_empty();
        let galley = if has_text {
            let font_id = match self.font_style {
                ButtonFontStyle::Regular => FontId::proportional(self.font_size),
                ButtonFontStyle::SemiBold => FontId::new(self.font_size, semibold_family()),
                ButtonFontStyle::Monospace => FontId::monospace(self.font_size),
                ButtonFontStyle::Italic => FontId::new(self.font_size, FontFamily::Proportional),
            };

            let mut job = egui::text::LayoutJob::default();
            job.append(
                &self.label,
                0.0,
                egui::TextFormat {
                    font_id,
                    color: Color32::PLACEHOLDER,
                    italics: self.font_style == ButtonFontStyle::Italic,
                    ..Default::default()
                },
            );
            Some(ui.painter().layout_job(job))
        } else {
            None
        };

        let icon_px = self
            .icon_size
            .unwrap_or_else(|| (self.font_size * 1.08).clamp(11.0, 16.0).round());
        let text_size = galley.as_ref().map_or(Vec2::ZERO, |g| g.size());
        let has_leading = self.leading_icon.is_some();
        let has_trailing = self.trailing_icon.is_some();

        let mut content_w = text_size.x;
        if has_leading {
            content_w += icon_px;
            if has_text || has_trailing {
                content_w += self.icon_gap;
            }
        }
        if has_trailing {
            content_w += icon_px;
            if has_text {
                content_w += self.icon_gap;
            }
        }
        let content_h = if has_leading || has_trailing {
            text_size.y.max(icon_px)
        } else {
            text_size.y
        };

        let desired_size = Vec2::new(
            (content_w + self.padding.x * 2.0).max(self.min_size.x),
            (content_h + self.padding.y * 2.0).max(self.min_size.y),
        );

        let sense = if self.focusable {
            Sense::click()
        } else {
            Sense::CLICK
        };
        let (rect, resp) = if let Some(custom_id) = self.id_override {
            let (_, rect) = ui.allocate_space(desired_size);
            let resp = ui.interact(rect, custom_id, sense);
            (rect, resp)
        } else {
            ui.allocate_exact_size(desired_size, sense)
        };
        let acc_name = self
            .accessible_label
            .as_deref()
            .unwrap_or(self.label.as_str());
        debug_assert!(
            !acc_name.is_empty(),
            "Icon-only StyledButton must specify .accessible_label(...)"
        );
        resp.widget_info(|| match self.selected {
            Some(sel) => egui::WidgetInfo::selected(egui::Role::Button, enabled, sel, acc_name),
            None => egui::WidgetInfo::labeled(egui::Role::Button, enabled, acc_name),
        });

        let hovered = enabled && resp.hovered();
        let pressed = enabled && resp.is_pointer_button_down_on();
        let on_filled_accent = matches!(self.tone, ButtonTone::Primary | ButtonTone::SolidAccent(_));

        let hover_t = anim_bool(ui.ctx(), resp.id.with("btn_hover"), hovered, DURATION_MICRO);
        let press_t = anim_bool(ui.ctx(), resp.id.with("btn_press"), pressed, 0.075);
        let sel_t = anim_bool(ui.ctx(), resp.id.with("btn_sel"), is_selected, DURATION_FAST);
        let click_t = click_pulse(
            ui.ctx(),
            resp.id.with("btn_click"),
            enabled && resp.clicked(),
            DURATION_SLOW,
        );
        let lead_icon = self
            .leading_icon
            .map(|spec| resolve_button_icon(ui.ctx(), resp.id, "btn_lead_icon", spec));
        let trail_icon = self
            .trailing_icon
            .map(|spec| resolve_button_icon(ui.ctx(), resp.id, "btn_trail_icon", spec));

        let prev_hover_id = resp.id.with("btn_prev_hover");
        let was_hovered = ui
            .ctx()
            .data(|d| d.get_temp::<bool>(prev_hover_id))
            .unwrap_or(false);
        ui.ctx()
            .data_mut(|d| d.insert_temp(prev_hover_id, hovered));
        let hover_entered = hovered && !was_hovered;
        let sheen_t = if matches!(self.tone, ButtonTone::Primary) {
            click_pulse(ui.ctx(), resp.id.with("btn_sheen"), hover_entered, 0.44)
        } else {
            None
        };

        if ui.is_rect_visible(rect) {
            let sel_accent = self.selected_accent.unwrap_or(tokens.accent_primary);
            let (mut fill, mut stroke, mut text_col, glow_accent) = match self.tone {
                ButtonTone::Primary => {
                    let base = tokens.accent_primary;
                    let hover_col = if tokens.is_dark {
                        tokens.accent_primary_hover
                    } else {
                        darken_color(base, 0.08)
                    };
                    let press_col = darken_color(base, 0.18);
                    let fill = blend_color(blend_color(base, hover_col, hover_t), press_col, press_t);

                    let stroke_w = 1.0 + 0.2 * hover_t + 0.3 * press_t;
                    let stroke_col = blend_color(
                        blend_color(tokens.accent_primary_hover, lighten_color(base, 0.22), hover_t),
                        lighten_color(base, 0.28),
                        press_t,
                    );
                    (fill, Stroke::new(stroke_w, stroke_col), Color32::WHITE, Some(base))
                }
                ButtonTone::SolidAccent(accent) => {
                    let hover_col = if tokens.is_dark {
                        lighten_color(accent, 0.11)
                    } else {
                        darken_color(accent, 0.09)
                    };
                    let press_col = darken_color(accent, 0.20);
                    let fill = blend_color(blend_color(accent, hover_col, hover_t), press_col, press_t);

                    let stroke_w = 1.0 + 0.2 * hover_t + 0.2 * press_t;
                    let stroke_col = blend_color(
                        blend_color(darken_color(accent, 0.10), lighten_color(accent, 0.20), hover_t),
                        lighten_color(accent, 0.25),
                        press_t,
                    );
                    (fill, Stroke::new(stroke_w, stroke_col), Color32::WHITE, Some(accent))
                }
                ButtonTone::SoftAccent(accent) => {
                    let idle_a = if tokens.is_dark { 24 } else { 20 };
                    let sel_a = if tokens.is_dark { 42 } else { 32 };
                    let hov_a = if tokens.is_dark { 54 } else { 40 };
                    let prs_a = if tokens.is_dark { 74 } else { 58 };
                    let base_fill = blend_color(
                        color_with_alpha(accent, idle_a),
                        color_with_alpha(accent, sel_a),
                        sel_t,
                    );
                    let fill = blend_color(
                        blend_color(base_fill, color_with_alpha(accent, hov_a), hover_t),
                        color_with_alpha(accent, prs_a),
                        press_t,
                    );
                    let stroke_w = 1.0 + 0.3 * sel_t.max(hover_t) + 0.2 * press_t;
                    let stroke_col = blend_color(
                        color_with_alpha(accent, 110),
                        accent,
                        sel_t.max(hover_t).max(press_t),
                    );
                    let bright = if tokens.is_dark {
                        lighten_color(accent, 0.15)
                    } else {
                        darken_color(accent, 0.12)
                    };
                    let text_col = blend_color(accent, bright, hover_t.max(press_t));
                    (fill, Stroke::new(stroke_w, stroke_col), text_col, Some(accent))
                }
                ButtonTone::Secondary => {
                    let idle_fill = self.fill_override.unwrap_or(tokens.bg_surface_elevated);
                    let sel_idle = blend_color(
                        idle_fill,
                        sel_accent,
                        if tokens.is_dark { 0.22 } else { 0.14 },
                    );
                    let sel_hov = blend_color(
                        idle_fill,
                        sel_accent,
                        if tokens.is_dark { 0.29 } else { 0.20 },
                    );
                    let sel_prs = blend_color(
                        idle_fill,
                        sel_accent,
                        if tokens.is_dark { 0.36 } else { 0.26 },
                    );

                    let unsel_fill = blend_color(
                        blend_color(idle_fill, tokens.hover_surface(), hover_t),
                        tokens.pressed_surface(),
                        press_t,
                    );
                    let sel_fill = blend_color(
                        blend_color(sel_idle, sel_hov, hover_t),
                        sel_prs,
                        press_t,
                    );
                    let fill = blend_color(unsel_fill, sel_fill, sel_t);

                    let active_t = sel_t.max(hover_t).max(press_t);
                    let stroke_w = 1.0 + 0.45 * sel_t.max(press_t) + 0.2 * hover_t * (1.0 - sel_t);
                    let stroke_col = blend_color(tokens.border_subtle, sel_accent, active_t);
                    let text_col = blend_color(tokens.text_secondary, tokens.text_primary, active_t);
                    (fill, Stroke::new(stroke_w, stroke_col), text_col, None)
                }
                ButtonTone::Ghost => {
                    let hover_tint = color_with_alpha(
                        tokens.text_primary,
                        if tokens.is_dark { 18 } else { 14 },
                    );
                    let press_fill =
                        color_with_alpha(sel_accent, if tokens.is_dark { 58 } else { 42 });

                    let (fill, stroke_col) = if self.managed_selected_bg {
                        // Parent draws the gliding active pill; button only adds subtle hover/press tint.
                        let unsel_hover = blend_color(Color32::TRANSPARENT, hover_tint, hover_t * (1.0 - sel_t));
                        let fill = blend_color(unsel_hover, press_fill, press_t);
                        let stroke_col = blend_color(Color32::TRANSPARENT, sel_accent, press_t * 0.7);
                        (fill, stroke_col)
                    } else {
                        let sel_idle = self.fill_override.unwrap_or_else(|| {
                            color_with_alpha(sel_accent, if tokens.is_dark { 46 } else { 34 })
                        });
                        let sel_hov =
                            color_with_alpha(sel_accent, if tokens.is_dark { 62 } else { 46 });

                        let unsel_fill = blend_color(Color32::TRANSPARENT, hover_tint, hover_t);
                        let sel_fill = blend_color(sel_idle, sel_hov, hover_t);
                        let fill = blend_color(
                            blend_color(unsel_fill, sel_fill, sel_t),
                            press_fill,
                            press_t,
                        );

                        let stroke_col = blend_color(
                            blend_color(
                                Color32::TRANSPARENT,
                                color_with_alpha(tokens.border_subtle, 220),
                                hover_t,
                            ),
                            color_with_alpha(sel_accent, 150),
                            sel_t,
                        );
                        let stroke_col = blend_color(stroke_col, sel_accent, press_t);
                        (fill, stroke_col)
                    };
                    let stroke_w = if stroke_col.a() == 0 {
                        0.0
                    } else {
                        1.0 + 0.2 * press_t
                    };
                    let active_t = sel_t.max(hover_t).max(press_t);
                    let text_col = blend_color(tokens.text_secondary, tokens.text_primary, active_t);
                    (
                        fill,
                        if stroke_w > 0.0 {
                            Stroke::new(stroke_w, stroke_col)
                        } else {
                            Stroke::NONE
                        },
                        text_col,
                        None,
                    )
                }
            };

            if let Some(override_col) = self.text_color_override {
                let target_col = if tokens.is_dark && override_col != Color32::WHITE {
                    lighten_color(override_col, 0.14)
                } else {
                    override_col
                };
                text_col = blend_color(override_col, target_col, hover_t.max(press_t));
            }

            if !enabled {
                fill = fill.gamma_multiply(0.45);
                stroke.color = stroke.color.gamma_multiply(0.45);
                text_col = text_col.gamma_multiply(0.48);
            }

            let radius = CornerRadius::same(self.corner_radius);
            let shrink = press_t * 0.65;
            let paint_rect = if shrink > 0.01 {
                rect.shrink(shrink)
            } else {
                rect
            };
            let painter = ui.painter();

            // Soft elevation glow behind primary/solid accent CTAs on hover
            if enabled
                && let Some(glow_col) = glow_accent
            {
                let glow_strength = if on_filled_accent {
                    (0.22 + 0.78 * hover_t) * (1.0 - press_t * 0.6)
                } else {
                    hover_t * 0.45 * (1.0 - press_t * 0.5)
                };
                paint_elevated_glow(
                    painter,
                    paint_rect,
                    radius,
                    glow_col,
                    glow_strength,
                    tokens.is_dark,
                );
            }

            if fill != Color32::TRANSPARENT {
                painter.rect_filled(paint_rect, radius, fill);
            }

            // Crisp top specular highlight on filled accent buttons
            if enabled && on_filled_accent {
                let top_alpha = ((48.0 + 28.0 * hover_t) * (1.0 - press_t * 0.7)).round() as u8;
                paint_top_specular_edge(painter, paint_rect, radius, top_alpha);
            }

            // One-shot glass sheen sweep on Primary CTA hover-enter
            if let Some(sheen_p) = sheen_t {
                paint_sheen_sweep(painter, paint_rect, radius, sheen_p, tokens.is_dark);
            }

            if stroke != Stroke::NONE {
                painter.rect_stroke(paint_rect, radius, stroke, StrokeKind::Inside);
            }

            // Subtle tactile click confirmation ring
            if let Some(pulse_p) = click_t {
                let ring_col = match self.tone {
                    ButtonTone::Primary => tokens.accent_primary,
                    ButtonTone::SolidAccent(c) | ButtonTone::SoftAccent(c) => c,
                    ButtonTone::Secondary | ButtonTone::Ghost => sel_accent,
                };
                paint_click_ring(painter, paint_rect, radius, ring_col, pulse_p);
            }

            let ppp = ui.pixels_per_point();
            let mut cursor_x = rect.center().x - content_w * 0.5;
            let center_y = rect.center().y + press_t * 1.1;

            if let Some(icon) = lead_icon {
                let raw_min = Pos2::new(cursor_x, center_y - icon_px * 0.5);
                let snapped_min = Pos2::new(
                    (raw_min.x * ppp).round() / ppp,
                    (raw_min.y * ppp).round() / ppp,
                );
                let icon_rect = Rect::from_min_size(snapped_min, Vec2::splat(icon_px));
                icon.paint_at(ui, icon_rect, text_col);
                cursor_x += icon_px;
                if galley.is_some() || trail_icon.is_some() {
                    cursor_x += self.icon_gap;
                }
            }

            if let Some(galley) = galley {
                let text_w = galley.size().x;
                let text_pos = Pos2::new(cursor_x, center_y - galley.size().y * 0.5);
                painter.galley(text_pos, galley, text_col);
                cursor_x += text_w;
                if trail_icon.is_some() {
                    cursor_x += self.icon_gap;
                }
            }

            if let Some(icon) = trail_icon {
                let raw_min = Pos2::new(cursor_x, center_y - icon_px * 0.5);
                let snapped_min = Pos2::new(
                    (raw_min.x * ppp).round() / ppp,
                    (raw_min.y * ppp).round() / ppp,
                );
                let icon_rect = Rect::from_min_size(snapped_min, Vec2::splat(icon_px));
                icon.paint_at(ui, icon_rect, text_col);
            }
        }

        finalize_interactive_response_with_options(
            ui,
            &resp,
            CornerRadius::same(self.corner_radius),
            tokens,
            on_filled_accent,
            self.focus_on_click,
        );

        resp
    }
}

/// Visual configuration for [`interactive_card`].
#[derive(Debug, Clone, Copy)]
pub struct InteractiveCardStyle {
    pub accent: Color32,
    pub selected: Option<bool>,
    pub corner_radius: u8,
    pub inner_margin: Margin,
    pub fill_width: bool,
    pub idle_fill: Option<Color32>,
    pub idle_border: Option<Color32>,
    pub selected_stroke_width: f32,
}

impl InteractiveCardStyle {
    pub fn new(accent: Color32) -> Self {
        Self {
            accent,
            selected: None,
            corner_radius: 10,
            inner_margin: Margin::same(12),
            fill_width: true,
            idle_fill: None,
            idle_border: None,
            selected_stroke_width: 1.5,
        }
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = Some(selected);
        self
    }

    pub fn corner_radius(mut self, radius: u8) -> Self {
        self.corner_radius = radius;
        self
    }

    pub fn inner_margin(mut self, margin: Margin) -> Self {
        self.inner_margin = margin;
        self
    }

    pub fn fill_width(mut self, fill_width: bool) -> Self {
        self.fill_width = fill_width;
        self
    }

    pub fn idle_fill(mut self, fill: Color32) -> Self {
        self.idle_fill = Some(fill);
        self
    }

    pub fn idle_border(mut self, border: Color32) -> Self {
        self.idle_border = Some(border);
        self
    }

    pub fn selected_stroke_width(mut self, width: f32) -> Self {
        self.selected_stroke_width = width;
        self
    }
}

/// Renders an interactive clickable/focusable card with zero-lag hover, pressed/click,
/// keyboard focus ring, Enter/Space activation, and proper AccessKit metadata.
pub fn interactive_card(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    style: InteractiveCardStyle,
    accessible_label: &str,
    add_contents: impl FnOnce(&mut Ui),
) -> Response {
    interactive_card_with_label_id(ui, tokens, style, Some(accessible_label), |ui| {
        add_contents(ui);
        None
    })
}

/// Like [`interactive_card`], but the content closure returns the [`egui::Id`] of an inner
/// `Label` that names the card via `labelled_by` (avoiding duplicate AccessKit labels).
pub fn interactive_card_labelled_by(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    style: InteractiveCardStyle,
    add_contents: impl FnOnce(&mut Ui) -> egui::Id,
) -> Response {
    interactive_card_with_label_id(ui, tokens, style, None, |ui| Some(add_contents(ui)))
}

fn interactive_card_with_label_id(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    style: InteractiveCardStyle,
    accessible_label: Option<&str>,
    add_contents: impl FnOnce(&mut Ui) -> Option<egui::Id>,
) -> Response {
    let is_selected = style.selected.unwrap_or(false);
    let radius = CornerRadius::same(style.corner_radius);
    let base_stroke_w = if is_selected {
        style.selected_stroke_width
    } else {
        1.0
    };

    let mut prepared = Frame::new()
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::new(base_stroke_w, Color32::TRANSPARENT))
        .corner_radius(radius)
        .inner_margin(style.inner_margin)
        .begin(ui);

    if style.fill_width {
        prepared
            .content_ui
            .set_min_width(prepared.content_ui.available_width());
    }
    let label_id = add_contents(&mut prepared.content_ui);

    // Allocate directly with Sense::click() in one call (avoiding Frame::allocate_space's
    // Sense::hover(), which would call ignore_focus and clear keyboard focus each frame).
    let outer_rect = prepared.frame.outer_rect(prepared.content_ui.min_rect());
    let resp = ui.allocate_rect(outer_rect, Sense::click());
    let enabled = ui.is_enabled();
    let hovered = enabled && resp.hovered();
    let pressed = enabled && resp.is_pointer_button_down_on();
    let hover_t = anim_bool(ui.ctx(), resp.id.with("card_hover"), hovered, DURATION_MICRO);
    let press_t = anim_bool(ui.ctx(), resp.id.with("card_press"), pressed, 0.075);
    let sel_t = anim_bool(ui.ctx(), resp.id.with("card_sel"), is_selected, DURATION_FAST);
    let click_t = click_pulse(
        ui.ctx(),
        resp.id.with("card_click"),
        enabled && resp.clicked(),
        DURATION_SLOW,
    );

    let idle_fill = style.idle_fill.unwrap_or(tokens.bg_surface_elevated);
    let idle_border = style.idle_border.unwrap_or(tokens.border_subtle);

    let unsel_fill = blend_color(idle_fill, tokens.hover_surface(), hover_t);
    let sel_base = color_with_alpha(style.accent, if tokens.is_dark { 32 } else { 24 });
    let sel_hov = color_with_alpha(style.accent, if tokens.is_dark { 44 } else { 34 });
    let sel_fill = blend_color(sel_base, sel_hov, hover_t);
    let press_fill = color_with_alpha(style.accent, if tokens.is_dark { 54 } else { 42 });
    let fill = blend_color(blend_color(unsel_fill, sel_fill, sel_t), press_fill, press_t);

    let active_t = sel_t.max(hover_t).max(press_t);
    let stroke_w = 1.0
        + (style.selected_stroke_width - 1.0).max(0.0) * sel_t
        + 0.2 * hover_t * (1.0 - sel_t)
        + 0.25 * press_t;
    let stroke_col = blend_color(idle_border, style.accent, active_t);

    let glow_intensity = (hover_t * 0.55 + sel_t * 0.40).min(0.85) * (1.0 - press_t * 0.5);
    if glow_intensity > 0.02 {
        let shadow_alpha = ((if tokens.is_dark { 42.0 } else { 26.0 }) * glow_intensity).round() as u8;
        prepared.frame.shadow = egui::Shadow {
            offset: [0, 2],
            blur: (8.0 + 6.0 * hover_t).round() as u8,
            spread: 0,
            color: color_with_alpha(style.accent, shadow_alpha),
        };
    }

    prepared.frame.fill = fill;
    prepared.frame.stroke = Stroke::new(stroke_w, stroke_col);
    prepared.paint(ui);

    if let Some(pulse_p) = click_t {
        paint_click_ring(ui.painter(), resp.rect, radius, style.accent, pulse_p);
    }

    let fallback_label = accessible_label.unwrap_or("");
    resp.widget_info(|| match style.selected {
        Some(sel) => egui::WidgetInfo::selected(egui::Role::Button, enabled, sel, fallback_label),
        None => egui::WidgetInfo::labeled(egui::Role::Button, enabled, fallback_label),
    });
    let resp = if let Some(id) = label_id {
        resp.labelled_by(id)
    } else {
        resp
    };

    finalize_interactive_response(ui, &resp, radius, tokens, false);

    resp
}

pub fn section_card<R>(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    Frame::new()
        .fill(tokens.bg_surface)
        .stroke(Stroke::new(1.0, tokens.border_subtle))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add_contents(ui)
        })
        .inner
}

pub fn accent_card<R>(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    accent: Color32,
    muted: bool,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    let fill = if muted {
        color_with_alpha(tokens.bg_surface, 150)
    } else {
        tokens.bg_surface_elevated
    };
    let strip_color = if muted {
        tokens.text_muted
    } else {
        accent
    };

    let resp = Frame::new()
        .fill(fill)
        .stroke(Stroke::new(
            1.0,
            if muted {
                tokens.border_subtle
            } else {
                color_with_alpha(accent, 70)
            },
        ))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin {
            left: 15,
            right: 11,
            top: 9,
            bottom: 9,
        })
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add_contents(ui)
        });

    let rect = resp.response.rect;
    let strip_rect = Rect::from_min_max(
        Pos2::new(rect.left() + 1.0, rect.top() + 4.0),
        Pos2::new(rect.left() + 4.5, rect.bottom() - 4.0),
    );
    ui.painter()
        .rect_filled(strip_rect, CornerRadius::same(2), strip_color);

    resp.inner
}

pub fn selectable_accent_card(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    accent: Color32,
    selected: bool,
    muted: bool,
    add_contents: impl FnOnce(&mut Ui),
) -> Response {
    let radius = CornerRadius::same(9);
    let mut prepared = Frame::new()
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::new(if selected { 1.5 } else { 1.0 }, Color32::TRANSPARENT))
        .corner_radius(radius)
        .inner_margin(Margin {
            left: 15,
            right: 11,
            top: 9,
            bottom: 9,
        })
        .begin(ui);

    prepared
        .content_ui
        .set_min_width(prepared.content_ui.available_width());
    add_contents(&mut prepared.content_ui);

    let outer_rect = prepared.frame.outer_rect(prepared.content_ui.min_rect());
    let resp = ui.allocate_rect(outer_rect, Sense::click());
    let hovered = resp.enabled() && resp.hovered();
    let pressed = resp.enabled() && resp.is_pointer_button_down_on();
    let hover_t = anim_bool(ui.ctx(), resp.id.with("acard_hover"), hovered, DURATION_MICRO);
    let press_t = anim_bool(ui.ctx(), resp.id.with("acard_press"), pressed, 0.075);
    let sel_t = anim_bool(ui.ctx(), resp.id.with("acard_sel"), selected, DURATION_FAST);
    let muted_t = anim_bool(ui.ctx(), resp.id.with("acard_muted"), muted, DURATION_FAST);

    let active_fill = blend_color(
        blend_color(tokens.bg_surface_elevated, tokens.hover_surface(), hover_t),
        blend_color(
            color_with_alpha(accent, 34),
            color_with_alpha(accent, 44),
            hover_t,
        ),
        sel_t,
    );
    let active_fill = blend_color(active_fill, color_with_alpha(accent, 52), press_t);
    let muted_fill = blend_color(
        color_with_alpha(tokens.bg_surface, 150),
        tokens.hover_surface(),
        hover_t,
    );
    let fill = blend_color(active_fill, muted_fill, muted_t);

    let idle_border = blend_color(color_with_alpha(accent, 75), tokens.border_subtle, muted_t);
    let border_col = blend_color(idle_border, accent, sel_t.max(hover_t).max(press_t));
    let border_w = 1.0 + 0.5 * sel_t.max(press_t) + 0.2 * hover_t * (1.0 - sel_t);
    let strip_color = blend_color(accent, tokens.text_muted, muted_t);

    prepared.frame.fill = fill;
    prepared.frame.stroke = Stroke::new(border_w, border_col);
    prepared.paint(ui);

    let rect = resp.rect;
    let strip_w = 3.5 + 0.9 * sel_t.max(hover_t * 0.6);
    let strip_rect = Rect::from_min_max(
        Pos2::new(rect.left() + 1.0, rect.top() + 4.0),
        Pos2::new(rect.left() + 1.0 + strip_w, rect.bottom() - 4.0),
    );
    ui.painter()
        .rect_filled(strip_rect, CornerRadius::same(2), strip_color);

    finalize_interactive_response(ui, &resp, radius, tokens, false);

    resp
}

pub fn shortcut_label(key: &str) -> String {
    #[cfg(target_os = "macos")]
    {
        format!("Cmd+{key}")
    }
    #[cfg(not(target_os = "macos"))]
    {
        format!("Ctrl+{key}")
    }
}

pub fn pill_chip(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    label: &str,
    active: bool,
    accent: Color32,
) -> Response {
    let enabled = ui.is_enabled();
    let chip_anim_id = ui.make_persistent_id(("pill_chip_anim", label));
    let active_t = anim_bool(ui.ctx(), chip_anim_id.with("active"), active, DURATION_FAST);
    let dot_pop = anim_bool_eased(
        ui.ctx(),
        chip_anim_id.with("dot_pop"),
        active,
        DURATION_MEDIUM,
        ease_out_back_subtle,
    );

    let display = if active {
        label.strip_prefix("+ ").unwrap_or(label)
    } else {
        label
    };
    let font_id = FontId::proportional(12.0);
    let galley = ui
        .painter()
        .layout_no_wrap(display.to_string(), font_id, Color32::PLACEHOLDER);

    let pad = Vec2::new(10.0, 5.0);
    let dot_space = 13.0 * active_t;
    let desired_size = Vec2::new(
        pad.x * 2.0 + dot_space + galley.size().x,
        (pad.y * 2.0 + galley.size().y).max(24.0),
    );

    let (rect, resp) = ui.allocate_exact_size(desired_size, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, active, label));

    let radius = CornerRadius::same(16);
    let hovered = enabled && resp.hovered();
    let pressed = enabled && resp.is_pointer_button_down_on();
    let hover_t = anim_bool(ui.ctx(), resp.id.with("chip_hover"), hovered, DURATION_MICRO);
    let press_t = anim_bool(ui.ctx(), resp.id.with("chip_press"), pressed, 0.075);
    let activate_pulse = click_pulse(
        ui.ctx(),
        resp.id.with("chip_activate"),
        enabled && resp.clicked() && !active,
        DURATION_SLOW,
    );

    if ui.is_rect_visible(rect) {
        let unsel_fill = blend_color(
            tokens.bg_surface_elevated,
            color_with_alpha(accent, 22),
            hover_t,
        );
        let sel_fill = blend_color(
            color_with_alpha(accent, 42),
            color_with_alpha(accent, 58),
            hover_t,
        );
        let press_fill = blend_color(
            color_with_alpha(accent, 42),
            color_with_alpha(accent, 76),
            active_t,
        );
        let mut fill = blend_color(blend_color(unsel_fill, sel_fill, active_t), press_fill, press_t);

        let highlight_t = active_t.max(hover_t).max(press_t);
        let stroke_w = 1.0 + 0.25 * active_t + 0.1 * hover_t * (1.0 - active_t) + 0.25 * press_t;
        let mut stroke = Stroke::new(stroke_w, blend_color(tokens.border_subtle, accent, highlight_t));
        let mut text_color = blend_color(tokens.text_secondary, tokens.text_primary, highlight_t);

        if !enabled {
            fill = fill.gamma_multiply(0.45);
            stroke.color = stroke.color.gamma_multiply(0.45);
            text_color = text_color.gamma_multiply(0.48);
        }

        let shrink = press_t * 0.6;
        let paint_rect = if shrink > 0.01 {
            rect.shrink(shrink)
        } else {
            rect
        };
        let press_y = press_t * 1.0;
        let painter = ui.painter();

        if enabled && active_t > 0.05 {
            paint_elevated_glow(
                painter,
                paint_rect,
                radius,
                accent,
                active_t * 0.35 * (1.0 - press_t * 0.5),
                tokens.is_dark,
            );
        }

        painter.rect_filled(paint_rect, radius, fill);
        painter.rect_stroke(paint_rect, radius, stroke, StrokeKind::Inside);

        if dot_pop > 0.02 {
            let dot_center = Pos2::new(rect.left() + pad.x + 3.5, rect.center().y + press_y);
            let dot_alpha = (255.0 * active_t.clamp(0.0, 1.0)).round() as u8;
            painter.circle_filled(dot_center, 3.2 * dot_pop.max(0.0), color_with_alpha(accent, dot_alpha));
            if let Some(p) = activate_pulse {
                let ring_alpha = ((1.0 - p) * 180.0).round() as u8;
                painter.circle_stroke(
                    dot_center,
                    3.2 + p * 7.5,
                    Stroke::new(1.3, color_with_alpha(accent, ring_alpha)),
                );
            }
        }

        if let Some(p) = activate_pulse {
            paint_click_ring(painter, paint_rect, radius, accent, p);
        }

        let text_pos = Pos2::new(
            rect.left() + pad.x + dot_space,
            rect.center().y - galley.size().y * 0.5 + press_y,
        );
        painter.galley(text_pos, galley, text_color);
    }

    finalize_interactive_response(ui, &resp, radius, tokens, false);

    resp
}

pub fn status_color(tokens: &ThemeTokens, status: MissionStatus) -> Color32 {
    match status {
        MissionStatus::Queued => tokens.accent_sky,
        MissionStatus::Dispatched => tokens.accent_primary,
        MissionStatus::Reviewing => tokens.accent_amber,
        MissionStatus::Done => tokens.accent_mint,
    }
}

pub fn calm_status_label(status: MissionStatus) -> &'static str {
    match status {
        MissionStatus::Queued => "To Do",
        MissionStatus::Dispatched => "Sent",
        MissionStatus::Reviewing => "Reviewing",
        MissionStatus::Done => "Done",
    }
}

pub fn status_pill(ui: &mut Ui, tokens: &ThemeTokens, status: MissionStatus) {
    let color = status_color(tokens, status);
    let is_live = matches!(status, MissionStatus::Dispatched | MissionStatus::Reviewing);
    Frame::new()
        .fill(color_with_alpha(color, 32))
        .stroke(Stroke::new(1.0, color_with_alpha(color, 110)))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let (dot_rect, _) = ui.allocate_exact_size(Vec2::new(7.0, 7.0), Sense::hover());
                paint_pulsing_status_dot(ui, dot_rect.center(), 3.2, color, is_live);
                ui.label(
                    RichText::new(status.badge_text())
                        .size(10.5)
                        .strong()
                        .color(color),
                );
            });
        });
}

pub fn stage_color(tokens: &ThemeTokens, stage: StageKind) -> Color32 {
    match stage {
        StageKind::Parallel => tokens.accent_sky,
        StageKind::Sequential => tokens.accent_amber,
        StageKind::VerifierLoop => tokens.accent_coral,
    }
}

pub fn stage_pill(ui: &mut Ui, tokens: &ThemeTokens, stage: StageKind) {
    let color = stage_color(tokens, stage);
    badge_pill(ui, stage.short_badge(), color);
}

pub fn badge_pill(ui: &mut Ui, text: &str, color: Color32) {
    Frame::new()
        .fill(color_with_alpha(color, 34))
        .stroke(Stroke::new(1.0, color_with_alpha(color, 120)))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(10.0).strong().color(color));
        });
}

pub fn keycap(ui: &mut Ui, tokens: &ThemeTokens, label: &str) {
    Frame::new()
        .fill(tokens.bg_input)
        .stroke(Stroke::new(1.0, tokens.border_subtle))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(5, 1))
        .show(ui, |ui| {
            ui.label(
                RichText::new(label)
                    .size(10.5)
                    .monospace()
                    .color(tokens.text_secondary),
            );
        });
}

pub fn animated_progress_bar(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    progress: f32,
    color: Color32,
    width: f32,
    height: f32,
) {
    let clamped = progress.clamp(0.0, 1.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let radius = CornerRadius::same((height / 2.0).round() as u8);
    let painter = ui.painter();

    painter.rect_filled(rect, radius, tokens.bg_input);
    painter.rect_stroke(
        rect,
        radius,
        Stroke::new(0.8, tokens.border_subtle),
        StrokeKind::Inside,
    );

    if clamped > 0.01 {
        let fill_w = (rect.width() * clamped).max(height.min(rect.width()));
        let fill_rect = Rect::from_min_size(rect.min, Vec2::new(fill_w, rect.height()));
        if clamped >= 0.995 && motion_enabled(ui.ctx()) {
            paint_elevated_glow(painter, fill_rect, radius, color, 0.55, tokens.is_dark);
        }
        painter.rect_filled(fill_rect, radius, color);

        // Subtle luminous leading tip highlight while progressing, or gentle celebration sheen at 100%
        if clamped < 0.99 {
            let tip_center = Pos2::new(
                (fill_rect.right() - height * 0.45).max(fill_rect.left() + height * 0.4),
                fill_rect.center().y,
            );
            painter.circle_filled(
                tip_center,
                (height * 0.34).max(1.8),
                color_with_alpha(Color32::WHITE, 120),
            );
        } else if motion_enabled(ui.ctx()) {
            let phase = pulse_wave(ui.ctx(), 2.6);
            if phase < 0.45 {
                paint_sheen_sweep(painter, fill_rect, radius, phase / 0.45, tokens.is_dark);
            }
        }
    }
}
