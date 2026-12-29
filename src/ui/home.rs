use egui::{CornerRadius, Margin, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui};

use crate::app::ActiveApp;

use super::find_in_page::{FindAxis, searchable_scroll_area};
use super::theme::{ThemeTokens, color_with_alpha, semibold_family};
use super::widgets::{
    InteractiveCardStyle, claim_form_entry_focus, handle_horizontal_group_arrows, interactive_card,
};

// Keep the launcher, app switcher and command palette in the same reading order.
pub(super) const APP_LINKS: [(ActiveApp, &str, &str); 5] = [
    (ActiveApp::Home, "Apps", "Home"),
    (
        ActiveApp::Missions,
        "Tasks",
        "Task briefs, playbooks and passes",
    ),
    (
        ActiveApp::Reports,
        "Reports",
        "Review agent findings by pass",
    ),
    (
        ActiveApp::Worktrees,
        "Worktrees",
        "Check branches and local changes",
    ),
    (
        ActiveApp::PortsConfig,
        "PortsConfig",
        "Find and stop TCP listeners",
    ),
];

pub(super) fn app_accent(app: ActiveApp, tokens: &ThemeTokens) -> egui::Color32 {
    match app {
        ActiveApp::Home | ActiveApp::Missions => tokens.accent_primary,
        ActiveApp::Reports => tokens.accent_mint,
        ActiveApp::Worktrees => tokens.accent_amber,
        ActiveApp::PortsConfig => tokens.accent_sky,
    }
}

pub fn render_home(ui: &mut Ui, tokens: &ThemeTokens) -> Option<ActiveApp> {
    let mut target = None;

    searchable_scroll_area(
        ScrollArea::vertical()
            .id_salt("home_apps_scroll")
            .auto_shrink([false, false]),
        ui,
        "home_apps_scroll",
        FindAxis::Vertical,
        |ui| {
            ui.add_space(10.0);

            // Header
            ui.label(
                RichText::new("Apps")
                    .size(20.0)
                    .family(semibold_family())
                    .color(tokens.text_primary),
            );

            ui.add_space(14.0);

            let mut tile_items = Vec::with_capacity(APP_LINKS.len() - 1);
            for row in APP_LINKS[1..].chunks(2) {
                ui.columns(2, |cols| {
                    for (ui, &(app, title, description)) in cols.iter_mut().zip(row) {
                        let resp = interactive_card(
                            ui,
                            tokens,
                            InteractiveCardStyle::new(app_accent(app, tokens))
                                .corner_radius(12)
                                .inner_margin(Margin::same(16))
                                .idle_fill(tokens.bg_surface),
                            &format!("Open {title}"),
                            |ui| {
                                let (icon_rect, _) =
                                    ui.allocate_exact_size(egui::vec2(38.0, 38.0), Sense::hover());
                                paint_tile_icon(ui, icon_rect, tokens, app);
                                ui.add_space(12.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(title)
                                            .size(16.0)
                                            .family(semibold_family())
                                            .color(tokens.text_primary),
                                    )
                                    .selectable(false),
                                );
                                ui.add_space(3.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(description)
                                            .size(12.5)
                                            .color(tokens.text_secondary),
                                    )
                                    .truncate()
                                    .selectable(false),
                                );
                            },
                        );
                        if tile_items.is_empty() {
                            claim_form_entry_focus(ui, &resp);
                        }
                        tile_items.push((resp.id, resp.enabled()));
                        if resp.clicked() {
                            target = Some(app);
                        }
                    }
                });
            }
            handle_horizontal_group_arrows(ui, &tile_items);
        },
    );

    target
}

fn paint_tile_icon(ui: &Ui, rect: Rect, tokens: &ThemeTokens, app: ActiveApp) {
    let painter = ui.painter();
    let radius = CornerRadius::same(10);
    let accent = app_accent(app, tokens);
    let fill = color_with_alpha(accent, if tokens.is_dark { 36 } else { 24 });
    let stroke = Stroke::new(1.0, color_with_alpha(accent, 110));
    painter.rect_filled(rect, radius, fill);
    painter.rect_stroke(rect, radius, stroke, StrokeKind::Inside);

    let c = rect.center();
    let stroke = Stroke::new(1.8, accent);
    match app {
        ActiveApp::Missions => paint_missions_tile_icon(ui, rect, tokens),
        ActiveApp::PortsConfig => paint_ports_tile_icon(ui, rect, tokens),
        ActiveApp::Reports => {
            let page = Rect::from_center_size(c, egui::vec2(16.0, 20.0));
            painter.rect_stroke(page, 2, stroke, StrokeKind::Inside);
            for y in [-4.0, 0.0, 4.0] {
                painter.line_segment([c + egui::vec2(-4.0, y), c + egui::vec2(4.0, y)], stroke);
            }
        }
        ActiveApp::Worktrees => {
            let top = c + egui::vec2(-6.0, -8.0);
            let bottom = c + egui::vec2(-6.0, 8.0);
            let branch = c + egui::vec2(7.0, -6.0);
            painter.line_segment([top, bottom], stroke);
            painter.line_segment([bottom, branch], stroke);
            for point in [top, bottom, branch] {
                painter.circle_filled(point, 3.2, accent);
            }
        }
        ActiveApp::Home => {}
    }
}

fn paint_missions_tile_icon(ui: &Ui, rect: Rect, tokens: &ThemeTokens) {
    let painter = ui.painter();
    let inner = rect.shrink(9.0);
    let bar = Rect::from_min_max(inner.min, Pos2::new(inner.right(), inner.top() + 3.5));
    painter.rect_filled(bar, CornerRadius::same(2), tokens.accent_sky);

    let cx = rect.center().x;
    let cy = rect.center().y + 2.5;
    let upper_tri = vec![
        Pos2::new(cx + 3.6, inner.top() + 5.5),
        Pos2::new(cx - 5.2, cy + 0.8),
        Pos2::new(cx + 1.5, cy + 0.8),
    ];
    let lower_tri = vec![
        Pos2::new(cx - 1.5, cy - 1.0),
        Pos2::new(cx + 5.2, cy - 1.0),
        Pos2::new(cx - 3.6, inner.bottom()),
    ];
    painter.add(egui::Shape::convex_polygon(
        upper_tri,
        tokens.accent_primary,
        Stroke::NONE,
    ));
    painter.add(egui::Shape::convex_polygon(
        lower_tri,
        tokens.accent_primary,
        Stroke::NONE,
    ));
}

fn paint_ports_tile_icon(ui: &Ui, rect: Rect, tokens: &ThemeTokens) {
    let painter = ui.painter();
    let accent = tokens.accent_sky;

    // Clean geometric socket / port plug mark
    let c = rect.center();
    let ring_r = 9.0;
    painter.circle_stroke(c, ring_r, Stroke::new(2.0, accent));
    // Two prongs / terminals inside the port socket
    let pin_stroke = Stroke::new(2.0, accent);
    painter.line_segment(
        [
            Pos2::new(c.x - 3.2, c.y - 3.2),
            Pos2::new(c.x - 3.2, c.y + 1.2),
        ],
        pin_stroke,
    );
    painter.line_segment(
        [
            Pos2::new(c.x + 3.2, c.y - 3.2),
            Pos2::new(c.x + 3.2, c.y + 1.2),
        ],
        pin_stroke,
    );
    painter.circle_filled(Pos2::new(c.x, c.y + 4.4), 1.6, tokens.accent_coral);
}
