//! Session-only split geometry. Editors are keyed by task, never by tree position.
use super::theme::ThemeTokens;
use egui::{Align2, CursorIcon, FontId, Rect, Sense, Ui, Vec2, pos2, vec2};
use uuid::Uuid;

const GAP: f32 = 8.0;
const MIN: Vec2 = vec2(420.0, 240.0);

#[derive(Clone, Copy)]
enum Axis {
    Across,
    Down,
    Auto,
}

impl Axis {
    fn index(self, narrow: bool) -> usize {
        usize::from(matches!(self, Self::Down) || (matches!(self, Self::Auto) && narrow))
    }
}

pub(crate) struct Layout(Node);

enum Node {
    Task(Uuid),
    Split {
        axis: Axis,
        fraction: f32,
        children: Box<[Node; 2]>,
    },
}

impl Node {
    fn edit(&mut self, f: &mut impl FnMut(&mut Uuid)) {
        match self {
            Self::Task(id) => f(id),
            Self::Split { children, .. } => {
                for child in children.iter_mut() {
                    child.edit(f);
                }
            }
        }
    }

    fn split(&mut self, target: Uuid, id: Uuid, axis: Axis, before: bool) {
        match self {
            Self::Task(t) if *t == target => {
                let mut children = [Self::Task(target), Self::Task(id)];
                if before {
                    children.swap(0, 1);
                }
                *self = Self::Split {
                    axis,
                    fraction: 0.5,
                    children: Box::new(children),
                };
            }
            Self::Task(_) => {}
            Self::Split { children, .. } => {
                for child in children.iter_mut() {
                    child.split(target, id, axis, before);
                }
            }
        }
    }

    // Return true when this entire subtree is empty.
    fn remove(&mut self, id: Uuid) -> bool {
        match self {
            Self::Task(t) => return *t == id,
            Self::Split { children, .. } => {
                for i in 0..2 {
                    if children[i].remove(id) {
                        *self = std::mem::replace(&mut children[1 - i], Self::Task(id));
                        break;
                    }
                }
            }
        }
        false
    }

    fn minimum(&self, narrow: bool) -> Vec2 {
        let Self::Split { axis, children, .. } = self else {
            return MIN;
        };
        let i = axis.index(narrow);
        let a = children[0].minimum(narrow);
        let b = children[1].minimum(narrow);
        let mut size = a.max(b);
        size[i] = a[i] + GAP + b[i];
        size
    }

    fn arrange(
        &mut self,
        ui: &mut Ui,
        tokens: &ThemeTokens,
        narrow: bool,
        rect: Rect,
        panes: &mut Vec<(Uuid, Rect)>,
    ) {
        match self {
            Self::Task(id) => panes.push((*id, rect)),
            Self::Split {
                axis,
                fraction,
                children,
            } => {
                let i = axis.index(narrow);
                let length = rect.size()[i] - GAP;
                let min = children[0].minimum(narrow)[i];
                let max = (length - children[1].minimum(narrow)[i]).max(min);
                let mut bar = rect;
                bar.min[i] += (*fraction * length).clamp(min, max);
                bar.max[i] = bar.min[i] + GAP;
                let response = ui
                    .allocate_rect(bar, Sense::drag())
                    .on_hover_and_drag_cursor(if i == 0 {
                        CursorIcon::ResizeHorizontal
                    } else {
                        CursorIcon::ResizeVertical
                    });
                if response.dragged()
                    && let Some(p) = response.interact_pointer_pos()
                {
                    let offset = (p[i] - rect.min[i] - GAP / 2.0).clamp(min, max);
                    *fraction = offset / length;
                    bar.min[i] = rect.min[i] + offset;
                    bar.max[i] = bar.min[i] + GAP;
                }
                let hot = response.hovered() || response.dragged();
                let mut line = bar;
                line.min[i] += 3.;
                line.max[i] -= 3.;
                ui.painter().rect_filled(
                    line,
                    1.,
                    if hot {
                        tokens.accent_primary
                    } else {
                        tokens.border_subtle
                    },
                );
                let mut a = rect;
                let mut b = rect;
                a.max[i] = bar.min[i];
                b.min[i] = bar.max[i];
                children[0].arrange(ui, tokens, narrow, a, panes);
                children[1].arrange(ui, tokens, narrow, b, panes);
            }
        }
    }
}

struct Moving(Uuid);

impl Layout {
    pub fn neighbor(&self, id: Uuid) -> Option<Uuid> {
        fn sibling(node: &Node, id: Uuid) -> Option<Uuid> {
            let Node::Split { children, .. } = node else {
                return None;
            };
            for (i, child) in children.iter().enumerate() {
                if matches!(child, Node::Task(t) if *t == id) {
                    let mut adjacent = &children[1 - i];
                    loop {
                        match adjacent {
                            Node::Task(t) => return Some(*t),
                            Node::Split { children, .. } => adjacent = &children[i],
                        }
                    }
                }
                if let Some(found) = sibling(child, id) {
                    return Some(found);
                }
            }
            None
        }
        sibling(&self.0, id)
    }

    pub fn new(first: Uuid) -> Self {
        Self(Node::Task(first))
    }

    pub fn add(&mut self, target: Uuid, id: Uuid) {
        let axis = if matches!(self.0, Node::Task(_)) {
            Axis::Auto
        } else {
            Axis::Down
        };
        self.0.split(target, id, axis, false);
    }

    pub fn remove(&mut self, id: Uuid) {
        self.0.remove(id);
    }

    pub fn replace(&mut self, from: Uuid, to: Uuid) {
        self.0.edit(&mut |id| {
            if *id == from {
                *id = to
            }
        });
    }

    pub fn arrange(
        &mut self,
        ui: &mut Ui,
        tokens: &ThemeTokens,
        available: Vec2,
    ) -> Vec<(Uuid, Rect)> {
        let narrow = available.x < 960.;
        let size = available.max(self.0.minimum(narrow));
        let rect = Rect::from_min_size(ui.cursor().min, size);
        ui.set_min_size(size);
        let mut panes = Vec::new();
        self.0.arrange(ui, tokens, narrow, rect, &mut panes);
        panes
    }

    pub fn dock(&mut self, ui: &Ui, tokens: &ThemeTokens, panes: &[(Uuid, Rect)]) {
        let Some(moving) = egui::DragAndDrop::payload::<Moving>(ui.ctx()) else {
            return;
        };
        let Some(pos) = ui.input(|i| i.pointer.interact_pos()) else {
            return;
        };
        if !panes.iter().any(|(id, _)| *id == moving.0) {
            return;
        }
        for &(id, r) in panes {
            if id == moving.0 {
                continue;
            }
            let painter = ui.painter();
            let delta = (pos - r.center()) / r.size();
            let axis = usize::from(delta.y.abs() > delta.x.abs());
            let swap = delta.abs().max_elem() < 0.25;
            let before = delta[axis] < 0.;
            let hover = r.contains(pos) && ui.clip_rect().contains(pos);
            let mut preview = r;
            if !swap {
                if before {
                    preview.max[axis] = r.center()[axis]
                } else {
                    preview.min[axis] = r.center()[axis]
                }
            }
            painter.rect_filled(r, 5., tokens.bg_canvas.gamma_multiply(0.72));
            if hover {
                painter.rect_filled(preview, 5., tokens.accent_primary.gamma_multiply(0.35));
            }
            for (label, x, y) in [
                ("Swap", 0.5, 0.5),
                ("Left", 0.13, 0.5),
                ("Right", 0.87, 0.5),
                ("Above", 0.5, 0.13),
                ("Below", 0.5, 0.87),
            ] {
                let p = r.min + r.size() * vec2(x, y);
                painter.rect_filled(
                    Rect::from_center_size(p, vec2(62., 24.)),
                    5.,
                    tokens.bg_surface,
                );
                painter.text(
                    p,
                    Align2::CENTER_CENTER,
                    label,
                    FontId::proportional(12.),
                    tokens.text_primary,
                );
            }
            if hover && ui.input(|i| i.pointer.primary_released()) {
                if swap {
                    self.0.edit(&mut |t| {
                        if *t == moving.0 {
                            *t = id
                        } else if *t == id {
                            *t = moving.0
                        }
                    });
                } else {
                    self.remove(moving.0);
                    self.0.split(
                        id,
                        moving.0,
                        if axis == 0 { Axis::Across } else { Axis::Down },
                        before,
                    );
                }
                ui.ctx().request_repaint();
                break;
            }
        }
    }
}

pub fn header(ui: &mut Ui, tokens: &ThemeTokens, id: Uuid, title: &str, active: bool) -> bool {
    let color = if active {
        tokens.accent_primary
    } else {
        tokens.text_secondary
    };
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.), Sense::hover());
    let handle = Rect::from_min_max(row.min, pos2(row.right() - 24., row.bottom()));
    let drag = ui
        .interact(handle, ui.scope_id().with("move"), Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::Grab)
        .on_hover_text(format!("{title}\nDrag to move or swap panes"));
    drag.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Move pane: {title}"))
    });
    drag.dnd_set_drag_payload(Moving(id));
    for x in [5., 9.] {
        for y in [6., 10., 14.] {
            ui.painter().circle_filled(row.min + vec2(x, y), 1., color);
        }
    }
    ui.put(
        handle.shrink2(vec2(16., 0.)),
        egui::Label::new(
            egui::RichText::new(title.replace(['\n', '\r'], " "))
                .size(11.)
                .color(color),
        )
        .truncate()
        .selectable(false)
        .sense(Sense::hover()),
    );
    let close = ui
        .interact(
            Rect::from_min_max(handle.right_top(), row.max),
            ui.scope_id().with("close"),
            Sense::click(),
        )
        .on_hover_text("Close pane");
    close.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Close pane: {title}"))
    });
    ui.painter().text(
        close.rect.center(),
        Align2::CENTER_CENTER,
        "×",
        FontId::proportional(16.),
        if close.hovered() {
            tokens.accent_coral
        } else {
            tokens.text_secondary
        },
    );
    close.clicked()
}
