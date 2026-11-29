use egui::{
    AsIdSalt, Color32, CornerRadius, FontFamily, FontId, Frame, Margin, Pos2, Rect, Response,
    RichText, Sense, Stroke, StrokeKind, Ui, Vec2, Widget,
};

use crate::model::{MissionStatus, StageKind};

use super::theme::{
    ThemeTokens, color_with_alpha, darken_color, lighten_color, semibold_family,
};

const FOCUS_ANCHOR_ID_KEY: &str = "squaddeck_focus_anchor_state";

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
    last_click_pos: Option<Pos2>,
    top_bar_bottom: f32,
    left_rail_right: f32,
}

fn focus_anchor_id() -> egui::Id {
    egui::Id::unique(FOCUS_ANCHOR_ID_KEY)
}

fn effective_top_bar_bottom(state: &FocusAnchorState) -> f32 {
    if state.top_bar_bottom > 0.0 {
        state.top_bar_bottom
    } else {
        48.0
    }
}

fn effective_left_rail_right(state: &FocusAnchorState) -> f32 {
    if state.left_rail_right > 0.0 {
        state.left_rail_right
    } else {
        250.0
    }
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
            state.top_bar_bottom = b;
        }
        if let Some(r) = left_rail_right {
            state.left_rail_right = r;
        }
    });
}

/// Anchors the next Tab press to the top of the main content area (used when switching views
/// from an unmounted button inside the central panel so Tab doesn't reset to the top bar).
pub fn anchor_focus_to_central_panel(ctx: &egui::Context) {
    let id = focus_anchor_id();
    ctx.data_mut(|d| {
        let state = d.get_temp_mut_or_default::<FocusAnchorState>(id);
        if let Some(pos) = state.last_click_pos
            && pos.y > state.top_bar_bottom
            && pos.x > state.left_rail_right
        {
            state.last_click_pos = Some(Pos2::new(
                state.left_rail_right + 1.0,
                state.top_bar_bottom + 1.0,
            ));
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
    let id = focus_anchor_id();
    ui.ctx().data_mut(|d| {
        let state = d.get_temp_mut_or_default::<FocusAnchorState>(id);
        state.curr_order.push((resp.id, resp.rect));
    });
}

fn focus_region_for_point(
    pos: Pos2,
    top_bar_bottom: f32,
    left_rail_right: f32,
) -> WorkspaceRegion {
    if pos.y <= top_bar_bottom {
        WorkspaceRegion::TopBar
    } else if pos.x <= left_rail_right {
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
    if !ui.is_rect_visible(rect) {
        return;
    }
    let ring_col = tokens.focus_ring_color(on_filled_accent);
    let painter = ui.painter();
    // Soft outer halo for contrast against any background
    painter.rect_stroke(
        rect.expand(2.5),
        expand_corner_radius(corner_radius, 3),
        Stroke::new(2.0, color_with_alpha(ring_col, 75)),
        StrokeKind::Outside,
    );
    // Crisp primary focus ring
    painter.rect_stroke(
        rect.expand(1.0),
        expand_corner_radius(corner_radius, 1),
        Stroke::new(2.0, ring_col),
        StrokeKind::Outside,
    );
}

/// Applies shared keyboard & pointer accessibility behaviors to an interactive widget response:
/// - Registers the widget in this frame's visual Tab order
/// - Gives keyboard focus on primary pointer click when `focus_on_click` is true so subsequent
///   Tab / Shift+Tab navigation continues right from the clicked control
/// - Scrolls the widget into view when it newly receives keyboard focus (Tab / Shift+Tab / arrows)
/// - Paints a high-contrast outer focus ring while focused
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
    if resp.gained_focus() {
        resp.scroll_to_me(None);
    }
    if resp.has_focus() {
        paint_focus_ring(ui, resp.rect, corner_radius, tokens, on_filled_accent);
    }
    if resp.enabled() && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    } else if !resp.enabled() && resp.contains_pointer() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::NotAllowed);
    }
}

/// Enhances built-in egui widgets (e.g. `Checkbox`, `ComboBox`, `TextEdit`, `menu_button`)
/// with visual Tab order registration, scroll-into-view on focus, and a matching outer focus ring.
pub fn enhance_standard_focus(
    ui: &Ui,
    resp: &Response,
    corner_radius: u8,
    tokens: &ThemeTokens,
) {
    register_focusable(ui, resp);
    if resp.gained_focus() {
        resp.scroll_to_me(None);
    }
    if resp.has_focus() {
        paint_focus_ring(ui, resp.rect, CornerRadius::same(corner_radius), tokens, false);
    }
}

/// Like [`enhance_standard_focus`], and also focuses the widget on primary mouse click
/// (ideal for checkboxes so Tab continues from the clicked checkbox).
pub fn enhance_checkbox_focus(
    ui: &Ui,
    resp: &Response,
    tokens: &ThemeTokens,
) {
    if resp.enabled() && resp.clicked_by(egui::PointerButton::Primary) {
        resp.request_focus();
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
    accessible_label: Option<String>,
    focus_on_click: bool,
    focusable: bool,
    id_override: Option<egui::Id>,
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
            accessible_label: None,
            focus_on_click: true,
            focusable: true,
            id_override: None,
        }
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
        let galley = ui.painter().layout_job(job);

        let desired_size = Vec2::new(
            (galley.size().x + self.padding.x * 2.0).max(self.min_size.x),
            (galley.size().y + self.padding.y * 2.0).max(self.min_size.y),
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
        resp.widget_info(|| match self.selected {
            Some(sel) => egui::WidgetInfo::selected(egui::Role::Button, enabled, sel, acc_name),
            None => egui::WidgetInfo::labeled(egui::Role::Button, enabled, acc_name),
        });

        let hovered = enabled && resp.hovered();
        let pressed = enabled && resp.is_pointer_button_down_on();
        let on_filled_accent = matches!(self.tone, ButtonTone::Primary | ButtonTone::SolidAccent(_));

        if ui.is_rect_visible(rect) {
            let sel_accent = self.selected_accent.unwrap_or(tokens.accent_primary);
            let (mut fill, mut stroke, mut text_col) = match self.tone {
                ButtonTone::Primary => {
                    let base = tokens.accent_primary;
                    let fill = if pressed {
                        darken_color(base, 0.18)
                    } else if hovered {
                        if tokens.is_dark {
                            tokens.accent_primary_hover
                        } else {
                            darken_color(base, 0.08)
                        }
                    } else {
                        base
                    };
                    let stroke = if pressed {
                        Stroke::new(1.5, lighten_color(base, 0.28))
                    } else if hovered {
                        Stroke::new(1.2, lighten_color(base, 0.22))
                    } else {
                        Stroke::new(1.0, tokens.accent_primary_hover)
                    };
                    (fill, stroke, Color32::WHITE)
                }
                ButtonTone::SolidAccent(accent) => {
                    let fill = if pressed {
                        darken_color(accent, 0.20)
                    } else if hovered {
                        if tokens.is_dark {
                            lighten_color(accent, 0.11)
                        } else {
                            darken_color(accent, 0.09)
                        }
                    } else {
                        accent
                    };
                    let stroke = if pressed {
                        Stroke::new(1.4, lighten_color(accent, 0.25))
                    } else if hovered {
                        Stroke::new(1.2, lighten_color(accent, 0.20))
                    } else {
                        Stroke::new(1.0, darken_color(accent, 0.10))
                    };
                    (fill, stroke, Color32::WHITE)
                }
                ButtonTone::SoftAccent(accent) => {
                    let fill = if pressed {
                        color_with_alpha(accent, if tokens.is_dark { 74 } else { 58 })
                    } else if hovered {
                        color_with_alpha(accent, if tokens.is_dark { 52 } else { 38 })
                    } else if is_selected {
                        color_with_alpha(accent, if tokens.is_dark { 42 } else { 32 })
                    } else {
                        color_with_alpha(accent, if tokens.is_dark { 24 } else { 20 })
                    };
                    let stroke = if pressed {
                        Stroke::new(1.5, accent)
                    } else if hovered {
                        Stroke::new(1.25, accent)
                    } else if is_selected {
                        Stroke::new(1.3, accent)
                    } else {
                        Stroke::new(1.0, color_with_alpha(accent, 110))
                    };
                    let text_col = if hovered || pressed {
                        if tokens.is_dark {
                            lighten_color(accent, 0.15)
                        } else {
                            darken_color(accent, 0.12)
                        }
                    } else {
                        accent
                    };
                    (fill, stroke, text_col)
                }
                ButtonTone::Secondary => {
                    let idle_fill = self.fill_override.unwrap_or(tokens.bg_surface_elevated);
                    let fill = if is_selected {
                        if pressed {
                            color_with_alpha(sel_accent, if tokens.is_dark { 64 } else { 48 })
                        } else if hovered {
                            color_with_alpha(sel_accent, if tokens.is_dark { 50 } else { 36 })
                        } else {
                            color_with_alpha(sel_accent, if tokens.is_dark { 38 } else { 28 })
                        }
                    } else if pressed {
                        tokens.pressed_surface()
                    } else if hovered {
                        tokens.hover_surface()
                    } else {
                        idle_fill
                    };
                    let stroke = if pressed {
                        Stroke::new(1.4, sel_accent)
                    } else if hovered {
                        Stroke::new(1.15, sel_accent)
                    } else if is_selected {
                        Stroke::new(1.25, sel_accent)
                    } else {
                        Stroke::new(1.0, tokens.border_subtle)
                    };
                    let text_col = if is_selected || hovered || pressed {
                        tokens.text_primary
                    } else {
                        tokens.text_secondary
                    };
                    (fill, stroke, text_col)
                }
                ButtonTone::Ghost => {
                    let fill = if pressed {
                        color_with_alpha(sel_accent, if tokens.is_dark { 58 } else { 42 })
                    } else if is_selected {
                        if hovered {
                            color_with_alpha(sel_accent, if tokens.is_dark { 62 } else { 46 })
                        } else {
                            self.fill_override.unwrap_or_else(|| {
                                color_with_alpha(sel_accent, if tokens.is_dark { 46 } else { 34 })
                            })
                        }
                    } else if hovered {
                        if tokens.is_dark {
                            color_with_alpha(tokens.text_primary, 18)
                        } else {
                            color_with_alpha(tokens.text_primary, 14)
                        }
                    } else {
                        Color32::TRANSPARENT
                    };
                    let stroke = if pressed {
                        Stroke::new(1.2, sel_accent)
                    } else if is_selected {
                        Stroke::new(1.0, color_with_alpha(sel_accent, 150))
                    } else if hovered {
                        Stroke::new(1.0, color_with_alpha(tokens.border_subtle, 220))
                    } else {
                        Stroke::NONE
                    };
                    let text_col = if is_selected || hovered || pressed {
                        tokens.text_primary
                    } else {
                        tokens.text_secondary
                    };
                    (fill, stroke, text_col)
                }
            };

            if let Some(override_col) = self.text_color_override {
                text_col = if hovered || pressed {
                    if tokens.is_dark && override_col != Color32::WHITE {
                        lighten_color(override_col, 0.14)
                    } else {
                        override_col
                    }
                } else {
                    override_col
                };
            }

            if !enabled {
                fill = fill.gamma_multiply(0.45);
                stroke.color = stroke.color.gamma_multiply(0.45);
                text_col = text_col.gamma_multiply(0.48);
            }

            let radius = CornerRadius::same(self.corner_radius);
            let paint_rect = if pressed { rect.shrink(0.5) } else { rect };
            let painter = ui.painter();
            if fill != Color32::TRANSPARENT {
                painter.rect_filled(paint_rect, radius, fill);
            }
            if stroke != Stroke::NONE {
                painter.rect_stroke(paint_rect, radius, stroke, StrokeKind::Inside);
            }

            let press_y = if pressed { 1.0 } else { 0.0 };
            let text_pos = Pos2::new(
                rect.center().x - galley.size().x * 0.5,
                rect.center().y - galley.size().y * 0.5 + press_y,
            );
            painter.galley(text_pos, galley, text_col);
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

    let idle_fill = style.idle_fill.unwrap_or(tokens.bg_surface_elevated);
    let idle_border = style.idle_border.unwrap_or(tokens.border_subtle);

    let fill = if pressed {
        color_with_alpha(style.accent, if tokens.is_dark { 54 } else { 42 })
    } else if is_selected {
        color_with_alpha(
            style.accent,
            if hovered {
                if tokens.is_dark { 44 } else { 34 }
            } else if tokens.is_dark {
                32
            } else {
                24
            },
        )
    } else if hovered {
        tokens.hover_surface()
    } else {
        idle_fill
    };

    let stroke = if pressed {
        Stroke::new(style.selected_stroke_width.max(1.5), style.accent)
    } else if is_selected {
        Stroke::new(style.selected_stroke_width, style.accent)
    } else if hovered {
        Stroke::new(1.2, style.accent)
    } else {
        Stroke::new(1.0, idle_border)
    };

    prepared.frame.fill = fill;
    prepared.frame.stroke = stroke;
    prepared.paint(ui);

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

    let fill = if muted {
        if hovered {
            tokens.hover_surface()
        } else {
            color_with_alpha(tokens.bg_surface, 150)
        }
    } else if pressed {
        color_with_alpha(accent, 52)
    } else if selected {
        color_with_alpha(accent, if hovered { 44 } else { 34 })
    } else if hovered {
        tokens.hover_surface()
    } else {
        tokens.bg_surface_elevated
    };
    let border = if selected || pressed {
        Stroke::new(1.5, accent)
    } else if hovered {
        Stroke::new(1.2, accent)
    } else if muted {
        Stroke::new(1.0, tokens.border_subtle)
    } else {
        Stroke::new(1.0, color_with_alpha(accent, 75))
    };
    let strip_color = if muted { tokens.text_muted } else { accent };

    prepared.frame.fill = fill;
    prepared.frame.stroke = border;
    prepared.paint(ui);

    let rect = resp.rect;
    let strip_rect = Rect::from_min_max(
        Pos2::new(rect.left() + 1.0, rect.top() + 4.0),
        Pos2::new(rect.left() + 4.5, rect.bottom() - 4.0),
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
    let dot_space = if active { 13.0 } else { 0.0 };
    let desired_size = Vec2::new(
        pad.x * 2.0 + dot_space + galley.size().x,
        (pad.y * 2.0 + galley.size().y).max(24.0),
    );

    let (rect, resp) = ui.allocate_exact_size(desired_size, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, active, label));

    let radius = CornerRadius::same(16);
    if ui.is_rect_visible(rect) {
        let hovered = enabled && resp.hovered();
        let pressed = enabled && resp.is_pointer_button_down_on();

        let mut fill = if pressed {
            color_with_alpha(accent, if active { 76 } else { 42 })
        } else if active {
            color_with_alpha(accent, if hovered { 58 } else { 42 })
        } else if hovered {
            color_with_alpha(accent, 22)
        } else {
            tokens.bg_surface_elevated
        };
        let mut stroke = if pressed {
            Stroke::new(1.5, accent)
        } else if active {
            Stroke::new(1.25, accent)
        } else if hovered {
            Stroke::new(1.1, accent)
        } else {
            Stroke::new(1.0, tokens.border_subtle)
        };
        let mut text_color = if active || hovered || pressed {
            tokens.text_primary
        } else {
            tokens.text_secondary
        };

        if !enabled {
            fill = fill.gamma_multiply(0.45);
            stroke.color = stroke.color.gamma_multiply(0.45);
            text_color = text_color.gamma_multiply(0.48);
        }

        let paint_rect = if pressed { rect.shrink(0.5) } else { rect };
        let press_y = if pressed { 1.0 } else { 0.0 };
        let painter = ui.painter();
        painter.rect_filled(paint_rect, radius, fill);
        painter.rect_stroke(paint_rect, radius, stroke, StrokeKind::Inside);

        if active {
            let dot_center = Pos2::new(rect.left() + pad.x + 3.5, rect.center().y + press_y);
            painter.circle_filled(dot_center, 3.2, accent);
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

pub fn status_pill(ui: &mut Ui, tokens: &ThemeTokens, status: MissionStatus) {
    let color = status_color(tokens, status);
    Frame::new()
        .fill(color_with_alpha(color, 32))
        .stroke(Stroke::new(1.0, color_with_alpha(color, 110)))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let (dot_rect, _) = ui.allocate_exact_size(Vec2::new(7.0, 7.0), Sense::hover());
                ui.painter().circle_filled(dot_rect.center(), 3.2, color);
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
        painter.rect_filled(fill_rect, radius, color);
    }
}
