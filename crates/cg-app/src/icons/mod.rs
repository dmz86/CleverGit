pub(crate) mod providers;

use cg_core::ThemePalette;
use eframe::egui::{
    Align2, Color32, CornerRadius, FontFamily, FontId, Painter, Pos2, Rect, Shape, Stroke,
    StrokeKind, Vec2,
};

use crate::theme::to_color32;

pub(crate) use providers::paint_hosting_provider_icon;

pub(crate) fn shared_app_icon() -> std::sync::Arc<eframe::egui::IconData> {
    static APP_ICON: std::sync::OnceLock<std::sync::Arc<eframe::egui::IconData>> =
        std::sync::OnceLock::new();
    APP_ICON
        .get_or_init(|| {
            let png_bytes = include_bytes!("../../../../assets/clevergit-logo-180.png");
            if let Ok(img) = image::load_from_memory(png_bytes) {
                let rgba = img.into_rgba8();
                let (width, height) = rgba.dimensions();
                return std::sync::Arc::new(eframe::egui::IconData {
                    rgba: rgba.into_raw(),
                    width,
                    height,
                });
            }
            std::sync::Arc::new(eframe::egui::IconData {
                rgba: include_bytes!("../../../../assets/clevergit-icon-64.rgba").to_vec(),
                width: 64,
                height: 64,
            })
        })
        .clone()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum RailIconKind {
    Workspace,
    CommitGraph,
    DeepGit,
    ConflictSolver,
    HostingPrs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum ConflictIconKind {
    TakeLeftRight,
    TakeLeft,
    TakeRight,
    TakeRightLeft,
    AiResolve,
    AiResolveAll,
    Save,
    Reload,
    PrevChange,
    NextChange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum UtilityIconKind {
    Globe,
    Sun,
    Moon,
    Gear,
    Terminal,
    Menu,
    MoreDots,
    Search,
    Sparkles,
    Refresh,
    Check,
    Cross,
    Warning,
    Lock,
    Key,
    Link,
    Cloud,
    Eye,
    EyeOff,
    Plug,
    Hourglass,
    Bulb,
    Rocket,
    Clipboard,
    Download,
    Branch,
    Tag,
    Stash,
    Undo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum StatusBadgeKind {
    Modified,
    Added,
    Untracked,
    Deleted,
    Conflicted,
    Staged,
    Unchanged,
}

/// Vector chevron triangle (`is_open = true` points down, `is_open = false` points right).
pub(crate) fn paint_chevron(painter: &Painter, center: Pos2, is_open: bool, color: Color32) {
    let pts = if is_open {
        vec![
            Pos2::new(center.x - 4.0, center.y - 2.0),
            Pos2::new(center.x + 4.0, center.y - 2.0),
            Pos2::new(center.x, center.y + 3.0),
        ]
    } else {
        vec![
            Pos2::new(center.x - 2.5, center.y - 4.0),
            Pos2::new(center.x + 3.0, center.y),
            Pos2::new(center.x - 2.5, center.y + 4.0),
        ]
    };
    painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
}

/// Vector folder icon with optional dirty status dot.
pub(crate) fn paint_folder_icon(
    painter: &Painter,
    center: Pos2,
    is_open: bool,
    is_dirty: bool,
    color: Color32,
    dot_color: Color32,
) {
    let tab = Rect::from_min_size(Pos2::new(center.x - 6.0, center.y - 5.0), Vec2::new(5.5, 2.5));
    let body = Rect::from_min_size(Pos2::new(center.x - 6.0, center.y - 3.0), Vec2::new(12.0, 8.0));
    painter.rect_filled(tab, CornerRadius::same(1), color);
    if is_open {
        painter.rect_filled(body, CornerRadius::same(1), color.gamma_multiply(0.85));
    } else {
        painter.rect_stroke(
            body,
            CornerRadius::same(1),
            Stroke::new(1.2, color),
            StrokeKind::Inside,
        );
    }
    if is_dirty {
        painter.circle_filled(Pos2::new(center.x + 5.0, center.y + 3.5), 2.6, dot_color);
    }
}

/// Vector repository database/stack icon.
pub(crate) fn paint_repo_icon(painter: &Painter, center: Pos2, color: Color32) {
    let r1 = Rect::from_min_size(Pos2::new(center.x - 5.5, center.y - 5.0), Vec2::new(11.0, 3.0));
    let r2 = Rect::from_min_size(Pos2::new(center.x - 5.5, center.y - 1.0), Vec2::new(11.0, 3.0));
    let r3 = Rect::from_min_size(Pos2::new(center.x - 5.5, center.y + 3.0), Vec2::new(11.0, 3.0));
    painter.rect_filled(r1, CornerRadius::same(1), color);
    painter.rect_filled(r2, CornerRadius::same(1), color);
    painter.rect_filled(r3, CornerRadius::same(1), color);
}

#[allow(dead_code)]
pub(crate) fn paint_arrow_up(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let s = size * 0.45;
    painter.line_segment(
        [Pos2::new(center.x, center.y + s), Pos2::new(center.x, center.y - s * 0.5)],
        Stroke::new(1.6, color),
    );
    painter.add(Shape::convex_polygon(
        vec![
            Pos2::new(center.x - s * 0.75, center.y - s * 0.1),
            Pos2::new(center.x + s * 0.75, center.y - s * 0.1),
            Pos2::new(center.x, center.y - s),
        ],
        color,
        Stroke::NONE,
    ));
}

#[allow(dead_code)]
pub(crate) fn paint_arrow_down(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let s = size * 0.45;
    painter.line_segment(
        [Pos2::new(center.x, center.y - s), Pos2::new(center.x, center.y + s * 0.5)],
        Stroke::new(1.6, color),
    );
    painter.add(Shape::convex_polygon(
        vec![
            Pos2::new(center.x - s * 0.75, center.y + s * 0.1),
            Pos2::new(center.x + s * 0.75, center.y + s * 0.1),
            Pos2::new(center.x, center.y + s),
        ],
        color,
        Stroke::NONE,
    ));
}

#[allow(dead_code)]
pub(crate) fn paint_arrow_right(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    let s = size * 0.45;
    painter.line_segment(
        [Pos2::new(center.x - s, center.y), Pos2::new(center.x + s * 0.5, center.y)],
        Stroke::new(1.6, color),
    );
    painter.add(Shape::convex_polygon(
        vec![
            Pos2::new(center.x + s * 0.1, center.y - s * 0.75),
            Pos2::new(center.x + s * 0.1, center.y + s * 0.75),
            Pos2::new(center.x + s, center.y),
        ],
        color,
        Stroke::NONE,
    ));
}

#[allow(dead_code)]
pub(crate) fn paint_rail_icon(
    p: &Painter,
    c: Pos2,
    size: f32,
    kind: RailIconKind,
    color: Color32,
) {
    let r = size * 0.36;
    match kind {
        RailIconKind::Workspace => {
            let gap = 1.6;
            let cell = r - gap * 0.5;
            for (dx, dy) in [(-r, -r), (gap * 0.5, -r), (-r, gap * 0.5), (gap * 0.5, gap * 0.5)] {
                let rect = Rect::from_min_size(Pos2::new(c.x + dx, c.y + dy), Vec2::splat(cell));
                p.rect_stroke(rect, CornerRadius::same(1), Stroke::new(1.4, color), StrokeKind::Inside);
            }
        }
        RailIconKind::CommitGraph => {
            let n1 = Pos2::new(c.x - r * 0.45, c.y - r * 0.7);
            let n2 = Pos2::new(c.x - r * 0.45, c.y + r * 0.7);
            let n3 = Pos2::new(c.x + r * 0.55, c.y - r * 0.1);
            p.line_segment([n1, n2], Stroke::new(1.6, color));
            p.line_segment([n2, n3], Stroke::new(1.5, color));
            for n in [n1, n2, n3] {
                p.circle_filled(n, 2.2, color);
            }
        }
        RailIconKind::DeepGit => {
            let lens = Pos2::new(c.x - r * 0.25, c.y - r * 0.25);
            p.circle_stroke(lens, r * 0.62, Stroke::new(1.6, color));
            p.line_segment(
                [
                    Pos2::new(lens.x + r * 0.42, lens.y + r * 0.42),
                    Pos2::new(c.x + r * 0.85, c.y + r * 0.85),
                ],
                Stroke::new(2.0, color),
            );
            p.circle_filled(lens, 1.3, color);
        }
        RailIconKind::ConflictSolver => {
            let w = r * 0.54;
            let h = r * 1.65;
            for (i, dx) in [-r * 0.92, -w * 0.5, r * 0.38].iter().enumerate() {
                let rect = Rect::from_min_size(Pos2::new(c.x + dx, c.y - h * 0.5), Vec2::new(w, h));
                if i == 1 {
                    p.rect_filled(rect, CornerRadius::same(1), color);
                } else {
                    p.rect_stroke(rect, CornerRadius::same(1), Stroke::new(1.3, color), StrokeKind::Inside);
                }
            }
        }
        RailIconKind::HostingPrs => {
            let l_top = Pos2::new(c.x - r * 0.5, c.y - r * 0.65);
            let l_bot = Pos2::new(c.x - r * 0.5, c.y + r * 0.65);
            let r_top = Pos2::new(c.x + r * 0.5, c.y - r * 0.35);
            let r_bot = Pos2::new(c.x + r * 0.5, c.y + r * 0.65);
            p.line_segment([l_top, l_bot], Stroke::new(1.6, color));
            p.line_segment([r_top, r_bot], Stroke::new(1.6, color));
            p.line_segment([l_top, Pos2::new(c.x + r * 0.15, r_top.y)], Stroke::new(1.4, color));
            for pt in [l_top, l_bot, r_bot] {
                p.circle_filled(pt, 2.0, color);
            }
        }
    }
}

pub(crate) fn paint_toolbar_icon(
    p: &Painter,
    ic: Pos2,
    icon_kind: &str,
    icon_col: Color32,
    bg_col: Color32,
) {
    if paint_remote_wt_toolbar_icon(p, ic, icon_kind, icon_col) {
        return;
    }
    if paint_nav_branch_toolbar_icon(p, ic, icon_kind, icon_col) {
        return;
    }
    paint_utility_toolbar_icon(p, ic, icon_kind, icon_col, bg_col);
}

fn paint_remote_wt_toolbar_icon(p: &Painter, ic: Pos2, icon_kind: &str, icon_col: Color32) -> bool {
    match icon_kind {
        "pull" => {
            p.line_segment([Pos2::new(ic.x - 5.5, ic.y + 2.5), Pos2::new(ic.x - 5.5, ic.y + 5.5)], Stroke::new(1.5, icon_col));
            p.line_segment([Pos2::new(ic.x - 5.5, ic.y + 5.5), Pos2::new(ic.x + 5.5, ic.y + 5.5)], Stroke::new(1.5, icon_col));
            p.line_segment([Pos2::new(ic.x + 5.5, ic.y + 5.5), Pos2::new(ic.x + 5.5, ic.y + 2.5)], Stroke::new(1.5, icon_col));
            p.line_segment([Pos2::new(ic.x, ic.y - 6.0), Pos2::new(ic.x, ic.y + 1.5)], Stroke::new(1.8, icon_col));
            p.add(Shape::convex_polygon(
                vec![Pos2::new(ic.x - 3.6, ic.y - 0.5), Pos2::new(ic.x + 3.6, ic.y - 0.5), Pos2::new(ic.x, ic.y + 4.0)],
                icon_col,
                Stroke::NONE,
            ));
        }
        "push" => {
            p.line_segment([Pos2::new(ic.x - 5.5, ic.y + 2.5), Pos2::new(ic.x - 5.5, ic.y + 5.5)], Stroke::new(1.5, icon_col));
            p.line_segment([Pos2::new(ic.x - 5.5, ic.y + 5.5), Pos2::new(ic.x + 5.5, ic.y + 5.5)], Stroke::new(1.5, icon_col));
            p.line_segment([Pos2::new(ic.x + 5.5, ic.y + 5.5), Pos2::new(ic.x + 5.5, ic.y + 2.5)], Stroke::new(1.5, icon_col));
            p.line_segment([Pos2::new(ic.x, ic.y - 2.5), Pos2::new(ic.x, ic.y + 3.5)], Stroke::new(1.8, icon_col));
            p.add(Shape::convex_polygon(
                vec![Pos2::new(ic.x - 3.6, ic.y - 1.5), Pos2::new(ic.x + 3.6, ic.y - 1.5), Pos2::new(ic.x, ic.y - 6.0)],
                icon_col,
                Stroke::NONE,
            ));
        }
        "sync" => {
            p.circle_stroke(ic, 5.0, Stroke::new(1.6, icon_col));
            p.add(Shape::convex_polygon(
                vec![Pos2::new(ic.x + 2.5, ic.y - 5.5), Pos2::new(ic.x + 6.2, ic.y - 2.2), Pos2::new(ic.x + 1.8, ic.y - 1.8)],
                icon_col,
                Stroke::NONE,
            ));
            p.add(Shape::convex_polygon(
                vec![Pos2::new(ic.x - 2.5, ic.y + 5.5), Pos2::new(ic.x - 6.2, ic.y + 2.2), Pos2::new(ic.x - 1.8, ic.y + 1.8)],
                icon_col,
                Stroke::NONE,
            ));
        }
        "stage" => {
            let r = Rect::from_center_size(ic, Vec2::new(11.0, 11.0));
            p.rect_stroke(r, CornerRadius::same(2), Stroke::new(1.4, icon_col), StrokeKind::Inside);
            p.line_segment([Pos2::new(ic.x - 3.2, ic.y), Pos2::new(ic.x + 3.2, ic.y)], Stroke::new(1.8, icon_col));
            p.line_segment([Pos2::new(ic.x, ic.y - 3.2), Pos2::new(ic.x, ic.y + 3.2)], Stroke::new(1.8, icon_col));
        }
        "edit" => {
            let doc = Rect::from_min_size(Pos2::new(ic.x - 5.5, ic.y - 5.5), Vec2::new(8.5, 11.0));
            p.rect_stroke(doc, CornerRadius::same(1), Stroke::new(1.3, icon_col), StrokeKind::Inside);
            p.line_segment([Pos2::new(ic.x - 3.5, ic.y - 2.5), Pos2::new(ic.x + 0.5, ic.y - 2.5)], Stroke::new(1.2, icon_col));
            p.line_segment([Pos2::new(ic.x - 3.5, ic.y + 0.5), Pos2::new(ic.x - 0.5, ic.y + 0.5)], Stroke::new(1.2, icon_col));
            p.line_segment([Pos2::new(ic.x + 5.5, ic.y - 4.0), Pos2::new(ic.x + 0.5, ic.y + 3.0)], Stroke::new(2.0, icon_col));
            p.circle_filled(Pos2::new(ic.x + 0.2, ic.y + 3.4), 1.0, icon_col);
        }
        "unstage" => {
            let r = Rect::from_center_size(ic, Vec2::new(11.0, 11.0));
            p.rect_stroke(r, CornerRadius::same(2), Stroke::new(1.4, icon_col), StrokeKind::Inside);
            p.line_segment([Pos2::new(ic.x - 3.2, ic.y), Pos2::new(ic.x + 3.2, ic.y)], Stroke::new(1.8, icon_col));
        }
        "discard" => {
            p.line_segment([Pos2::new(ic.x - 2.0, ic.y - 2.5), Pos2::new(ic.x + 3.0, ic.y - 2.5)], Stroke::new(1.6, icon_col));
            p.line_segment([Pos2::new(ic.x + 3.0, ic.y - 2.5), Pos2::new(ic.x + 5.0, ic.y + 0.5)], Stroke::new(1.6, icon_col));
            p.line_segment([Pos2::new(ic.x + 5.0, ic.y + 0.5), Pos2::new(ic.x + 3.0, ic.y + 4.0)], Stroke::new(1.6, icon_col));
            p.line_segment([Pos2::new(ic.x + 3.0, ic.y + 4.0), Pos2::new(ic.x - 3.0, ic.y + 4.0)], Stroke::new(1.6, icon_col));
            p.add(Shape::convex_polygon(
                vec![Pos2::new(ic.x - 5.5, ic.y - 2.5), Pos2::new(ic.x - 1.2, ic.y - 5.5), Pos2::new(ic.x - 1.2, ic.y + 0.5)],
                icon_col,
                Stroke::NONE,
            ));
        }
        "stash_save" | "stash" => {
            let box_r = Rect::from_min_size(Pos2::new(ic.x - 5.5, ic.y + 0.5), Vec2::new(11.0, 5.5));
            p.rect_stroke(box_r, CornerRadius::same(1), Stroke::new(1.4, icon_col), StrokeKind::Inside);
            p.line_segment([Pos2::new(ic.x, ic.y - 6.0), Pos2::new(ic.x, ic.y + 0.5)], Stroke::new(1.7, icon_col));
            p.add(Shape::convex_polygon(
                vec![Pos2::new(ic.x - 3.2, ic.y - 1.5), Pos2::new(ic.x + 3.2, ic.y - 1.5), Pos2::new(ic.x, ic.y + 2.2)],
                icon_col,
                Stroke::NONE,
            ));
        }
        "stash_apply" => {
            let box_r = Rect::from_min_size(Pos2::new(ic.x - 5.5, ic.y + 0.5), Vec2::new(11.0, 5.5));
            p.rect_stroke(box_r, CornerRadius::same(1), Stroke::new(1.4, icon_col), StrokeKind::Inside);
            p.line_segment([Pos2::new(ic.x, ic.y - 2.5), Pos2::new(ic.x, ic.y + 3.5)], Stroke::new(1.7, icon_col));
            p.add(Shape::convex_polygon(
                vec![Pos2::new(ic.x - 3.2, ic.y - 2.0), Pos2::new(ic.x + 3.2, ic.y - 2.0), Pos2::new(ic.x, ic.y - 6.0)],
                icon_col,
                Stroke::NONE,
            ));
        }
        _ => return false,
    }
    true
}

fn paint_nav_branch_toolbar_icon(p: &Painter, ic: Pos2, icon_kind: &str, icon_col: Color32) -> bool {
    match icon_kind {
        "log" => paint_rail_icon(p, ic, 14.0, RailIconKind::CommitGraph, icon_col),
        "blame" => {
            p.circle_filled(Pos2::new(ic.x - 3.2, ic.y - 2.5), 2.2, icon_col);
            p.add(Shape::convex_polygon(
                vec![
                    Pos2::new(ic.x - 6.2, ic.y + 4.5),
                    Pos2::new(ic.x - 4.8, ic.y + 1.0),
                    Pos2::new(ic.x - 1.6, ic.y + 1.0),
                    Pos2::new(ic.x - 0.2, ic.y + 4.5),
                ],
                icon_col,
                Stroke::NONE,
            ));
            p.line_segment([Pos2::new(ic.x + 1.5, ic.y - 3.0), Pos2::new(ic.x + 6.0, ic.y - 3.0)], Stroke::new(1.5, icon_col));
            p.line_segment([Pos2::new(ic.x + 1.5, ic.y + 0.5), Pos2::new(ic.x + 6.0, ic.y + 0.5)], Stroke::new(1.5, icon_col));
            p.line_segment([Pos2::new(ic.x + 1.5, ic.y + 4.0), Pos2::new(ic.x + 5.0, ic.y + 4.0)], Stroke::new(1.5, icon_col));
        }
        "investigate" => paint_rail_icon(p, ic, 14.0, RailIconKind::DeepGit, icon_col),
        "conflict" => paint_rail_icon(p, ic, 14.0, RailIconKind::ConflictSolver, icon_col),
        "gitflow" => {
            let top = Pos2::new(ic.x - 3.2, ic.y - 5.0);
            let bot = Pos2::new(ic.x - 3.2, ic.y + 5.0);
            let feat = Pos2::new(ic.x + 3.5, ic.y);
            p.line_segment([top, bot], Stroke::new(1.6, icon_col));
            p.line_segment([bot, feat], Stroke::new(1.4, icon_col));
            p.line_segment([feat, top], Stroke::new(1.4, icon_col));
            p.circle_filled(top, 2.0, icon_col);
            p.circle_filled(bot, 2.0, icon_col);
            p.circle_filled(feat, 2.0, icon_col);
        }
        "merge" => {
            let top = Pos2::new(ic.x, ic.y - 4.5);
            let b_left = Pos2::new(ic.x - 4.2, ic.y + 4.2);
            let b_right = Pos2::new(ic.x + 4.2, ic.y + 4.2);
            p.line_segment([b_left, top], Stroke::new(1.6, icon_col));
            p.line_segment([b_right, top], Stroke::new(1.6, icon_col));
            p.circle_filled(top, 2.3, icon_col);
            p.circle_filled(b_left, 2.0, icon_col);
            p.circle_filled(b_right, 2.0, icon_col);
        }
        "rebase" => {
            let b_bot = Pos2::new(ic.x - 3.5, ic.y + 4.5);
            let b_top = Pos2::new(ic.x - 3.5, ic.y - 4.0);
            let f_node = Pos2::new(ic.x + 3.8, ic.y + 1.5);
            p.line_segment([b_bot, b_top], Stroke::new(1.6, icon_col));
            p.line_segment([f_node, Pos2::new(ic.x + 3.8, ic.y - 4.0)], Stroke::new(1.5, icon_col));
            p.line_segment([Pos2::new(ic.x + 3.8, ic.y - 4.0), Pos2::new(ic.x - 0.5, ic.y - 4.0)], Stroke::new(1.5, icon_col));
            p.circle_filled(b_bot, 2.0, icon_col);
            p.circle_filled(b_top, 2.0, icon_col);
            p.circle_filled(f_node, 2.0, icon_col);
        }
        _ => return false,
    }
    true
}

fn paint_utility_toolbar_icon(
    p: &Painter,
    ic: Pos2,
    icon_kind: &str,
    icon_col: Color32,
    bg_col: Color32,
) {
    match icon_kind {
        "language" => paint_utility_icon(p, ic, 12.0, UtilityIconKind::Globe, icon_col, bg_col),
        "prefs" => paint_utility_icon(p, ic, 12.0, UtilityIconKind::Gear, icon_col, bg_col),
        "theme_light" => paint_utility_icon(p, ic, 12.0, UtilityIconKind::Sun, icon_col, bg_col),
        "theme_dark" => paint_utility_icon(p, ic, 12.0, UtilityIconKind::Moon, icon_col, bg_col),
        _ => {
            let r = Rect::from_center_size(ic, Vec2::new(9.0, 9.0));
            p.rect_stroke(r, CornerRadius::same(2), Stroke::new(1.4, icon_col), StrokeKind::Inside);
            p.line_segment([Pos2::new(ic.x - 2.5, ic.y), Pos2::new(ic.x + 2.5, ic.y)], Stroke::new(1.3, icon_col));
        }
    }
}

#[allow(dead_code)]
pub(crate) fn paint_conflict_icon(
    p: &Painter,
    c: Pos2,
    size: f32,
    kind: ConflictIconKind,
    color: Color32,
) {
    match kind {
        ConflictIconKind::TakeLeft => paint_arrow_right(p, c, size, color),
        ConflictIconKind::TakeRight => {
            let s = size * 0.45;
            p.line_segment([Pos2::new(c.x + s, c.y), Pos2::new(c.x - s * 0.5, c.y)], Stroke::new(1.6, color));
            p.add(Shape::convex_polygon(
                vec![
                    Pos2::new(c.x - s * 0.1, c.y - s * 0.75),
                    Pos2::new(c.x - s * 0.1, c.y + s * 0.75),
                    Pos2::new(c.x - s, c.y),
                ],
                color,
                Stroke::NONE,
            ));
        }
        ConflictIconKind::TakeLeftRight | ConflictIconKind::TakeRightLeft => {
            let s = size * 0.4;
            p.line_segment([Pos2::new(c.x - s, c.y - 2.0), Pos2::new(c.x + s, c.y - 2.0)], Stroke::new(1.4, color));
            p.line_segment([Pos2::new(c.x - s, c.y + 2.0), Pos2::new(c.x + s, c.y + 2.0)], Stroke::new(1.4, color));
        }
        ConflictIconKind::AiResolve | ConflictIconKind::AiResolveAll => {
            paint_utility_icon(p, c, size, UtilityIconKind::Sparkles, color, color);
        }
        ConflictIconKind::Save => {
            let r = Rect::from_center_size(c, Vec2::splat(size * 0.75));
            p.rect_stroke(r, CornerRadius::same(2), Stroke::new(1.4, color), StrokeKind::Inside);
            p.rect_filled(Rect::from_min_size(Pos2::new(r.left() + 2.0, r.top() + 1.0), Vec2::new(r.width() - 4.0, 3.0)), CornerRadius::ZERO, color);
        }
        ConflictIconKind::Reload => paint_utility_icon(p, c, size, UtilityIconKind::Refresh, color, color),
        ConflictIconKind::PrevChange => paint_arrow_up(p, c, size, color),
        ConflictIconKind::NextChange => paint_arrow_down(p, c, size, color),
    }
}

#[allow(dead_code)]
pub(crate) fn paint_utility_icon(
    p: &Painter,
    ic: Pos2,
    size: f32,
    kind: UtilityIconKind,
    color: Color32,
    bg_col: Color32,
) {
    let r = (size * 0.45).max(4.0);
    match kind {
        UtilityIconKind::Globe => {
            p.circle_stroke(ic, r, Stroke::new(1.4, color));
            p.line_segment([Pos2::new(ic.x - r, ic.y), Pos2::new(ic.x + r, ic.y)], Stroke::new(1.1, color));
            p.line_segment([Pos2::new(ic.x, ic.y - r), Pos2::new(ic.x, ic.y + r)], Stroke::new(1.1, color));
            let inner = Rect::from_center_size(ic, Vec2::new(r, r * 1.9));
            p.rect_stroke(inner, CornerRadius::same(3), Stroke::new(1.1, color), StrokeKind::Inside);
        }
        UtilityIconKind::Gear => {
            for i in 0..8 {
                let a = (i as f32) * std::f32::consts::FRAC_PI_4;
                p.line_segment(
                    [Pos2::new(ic.x + a.cos() * (r * 0.6), ic.y + a.sin() * (r * 0.6)),
                     Pos2::new(ic.x + a.cos() * r, ic.y + a.sin() * r)],
                    Stroke::new(1.8, color),
                );
            }
            p.circle_stroke(ic, r * 0.66, Stroke::new(1.8, color));
            p.circle_filled(ic, 1.4, bg_col);
        }
        UtilityIconKind::Sun => {
            p.circle_filled(ic, r * 0.5, color);
            for i in 0..8 {
                let a = (i as f32) * std::f32::consts::FRAC_PI_4;
                p.line_segment(
                    [Pos2::new(ic.x + a.cos() * (r * 0.72), ic.y + a.sin() * (r * 0.72)),
                     Pos2::new(ic.x + a.cos() * (r * 1.05), ic.y + a.sin() * (r * 1.05))],
                    Stroke::new(1.4, color),
                );
            }
        }
        UtilityIconKind::Moon => {
            p.circle_filled(ic, r * 0.9, color);
            p.circle_filled(Pos2::new(ic.x + r * 0.4, ic.y - r * 0.3), r * 0.76, bg_col);
            p.circle_filled(Pos2::new(ic.x + r * 0.75, ic.y - r * 0.6), 1.1, color);
        }
        UtilityIconKind::Menu => {
            for dy in [-r * 0.6, 0.0, r * 0.6] {
                p.line_segment([Pos2::new(ic.x - r, ic.y + dy), Pos2::new(ic.x + r, ic.y + dy)], Stroke::new(1.5, color));
            }
        }
        UtilityIconKind::MoreDots => {
            for dx in [-r * 0.7, 0.0, r * 0.7] {
                p.circle_filled(Pos2::new(ic.x + dx, ic.y), 1.4, color);
            }
        }
        UtilityIconKind::Search => paint_rail_icon(p, ic, size, RailIconKind::DeepGit, color),
        UtilityIconKind::Sparkles => {
            p.line_segment([Pos2::new(ic.x, ic.y - r), Pos2::new(ic.x, ic.y + r)], Stroke::new(1.5, color));
            p.line_segment([Pos2::new(ic.x - r, ic.y), Pos2::new(ic.x + r, ic.y)], Stroke::new(1.5, color));
            p.circle_filled(Pos2::new(ic.x + r * 0.6, ic.y - r * 0.6), 1.3, color);
        }
        UtilityIconKind::Refresh => {
            p.circle_stroke(ic, r * 0.85, Stroke::new(1.5, color));
            p.add(Shape::convex_polygon(
                vec![Pos2::new(ic.x + r * 0.4, ic.y - r), Pos2::new(ic.x + r, ic.y - r * 0.3), Pos2::new(ic.x + r * 0.2, ic.y - r * 0.2)],
                color,
                Stroke::NONE,
            ));
        }
        UtilityIconKind::Check => {
            p.line_segment([Pos2::new(ic.x - r * 0.8, ic.y), Pos2::new(ic.x - r * 0.2, ic.y + r * 0.65)], Stroke::new(1.8, color));
            p.line_segment([Pos2::new(ic.x - r * 0.2, ic.y + r * 0.65), Pos2::new(ic.x + r * 0.85, ic.y - r * 0.65)], Stroke::new(1.8, color));
        }
        UtilityIconKind::Cross => {
            p.line_segment([Pos2::new(ic.x - r * 0.7, ic.y - r * 0.7), Pos2::new(ic.x + r * 0.7, ic.y + r * 0.7)], Stroke::new(1.7, color));
            p.line_segment([Pos2::new(ic.x + r * 0.7, ic.y - r * 0.7), Pos2::new(ic.x - r * 0.7, ic.y + r * 0.7)], Stroke::new(1.7, color));
        }
        UtilityIconKind::Warning => {
            p.add(Shape::convex_polygon(
                vec![Pos2::new(ic.x, ic.y - r), Pos2::new(ic.x + r, ic.y + r * 0.8), Pos2::new(ic.x - r, ic.y + r * 0.8)],
                color.gamma_multiply(0.20),
                Stroke::new(1.4, color),
            ));
            p.line_segment([Pos2::new(ic.x, ic.y - r * 0.35), Pos2::new(ic.x, ic.y + r * 0.25)], Stroke::new(1.5, color));
            p.circle_filled(Pos2::new(ic.x, ic.y + r * 0.52), 1.0, color);
        }
        UtilityIconKind::Branch => {
            p.line_segment([Pos2::new(ic.x - r * 0.45, ic.y - r * 0.8), Pos2::new(ic.x - r * 0.45, ic.y + r * 0.8)], Stroke::new(1.5, color));
            p.line_segment([Pos2::new(ic.x - r * 0.45, ic.y + r * 0.2), Pos2::new(ic.x + r * 0.5, ic.y - r * 0.4)], Stroke::new(1.4, color));
            p.circle_filled(Pos2::new(ic.x - r * 0.45, ic.y - r * 0.8), 1.8, color);
            p.circle_filled(Pos2::new(ic.x + r * 0.5, ic.y - r * 0.4), 1.8, color);
        }
        UtilityIconKind::Terminal => {
            let box_r = Rect::from_center_size(ic, Vec2::splat(r * 1.8));
            p.rect_stroke(box_r, CornerRadius::same(2), Stroke::new(1.3, color), StrokeKind::Inside);
            p.line_segment([Pos2::new(ic.x - r * 0.45, ic.y - r * 0.25), Pos2::new(ic.x - r * 0.1, ic.y)], Stroke::new(1.3, color));
            p.line_segment([Pos2::new(ic.x - r * 0.45, ic.y + r * 0.25), Pos2::new(ic.x - r * 0.1, ic.y)], Stroke::new(1.3, color));
            p.line_segment([Pos2::new(ic.x + r * 0.05, ic.y + r * 0.3), Pos2::new(ic.x + r * 0.5, ic.y + r * 0.3)], Stroke::new(1.3, color));
        }
        UtilityIconKind::Download => paint_arrow_down(p, ic, size, color),
        _ => paint_extended_utility_icon(p, ic, r, kind, color),
    }
}

fn paint_extended_utility_icon(
    p: &Painter,
    ic: Pos2,
    r: f32,
    kind: UtilityIconKind,
    color: Color32,
) {
    match kind {
        UtilityIconKind::Lock => {
            let shackle = Rect::from_center_size(Pos2::new(ic.x, ic.y - r * 0.35), Vec2::new(r * 0.9, r * 0.8));
            p.rect_stroke(shackle, CornerRadius::same(3), Stroke::new(1.3, color), StrokeKind::Inside);
            let body = Rect::from_center_size(Pos2::new(ic.x, ic.y + r * 0.3), Vec2::new(r * 1.4, r));
            p.rect_filled(body, CornerRadius::same(2), color);
        }
        UtilityIconKind::Key => {
            p.circle_stroke(Pos2::new(ic.x - r * 0.45, ic.y), r * 0.42, Stroke::new(1.4, color));
            p.line_segment([Pos2::new(ic.x - r * 0.05, ic.y), Pos2::new(ic.x + r * 0.9, ic.y)], Stroke::new(1.5, color));
            p.line_segment([Pos2::new(ic.x + r * 0.6, ic.y), Pos2::new(ic.x + r * 0.6, ic.y + r * 0.35)], Stroke::new(1.4, color));
            p.line_segment([Pos2::new(ic.x + r * 0.9, ic.y), Pos2::new(ic.x + r * 0.9, ic.y + r * 0.35)], Stroke::new(1.4, color));
        }
        UtilityIconKind::Link => {
            p.circle_stroke(Pos2::new(ic.x - r * 0.35, ic.y), r * 0.45, Stroke::new(1.4, color));
            p.circle_stroke(Pos2::new(ic.x + r * 0.35, ic.y), r * 0.45, Stroke::new(1.4, color));
        }
        UtilityIconKind::Cloud => {
            p.circle_filled(Pos2::new(ic.x - r * 0.35, ic.y + r * 0.15), r * 0.45, color);
            p.circle_filled(Pos2::new(ic.x + r * 0.1, ic.y - r * 0.15), r * 0.55, color);
            p.circle_filled(Pos2::new(ic.x + r * 0.45, ic.y + r * 0.2), r * 0.4, color);
        }
        UtilityIconKind::Eye | UtilityIconKind::EyeOff => {
            p.circle_stroke(ic, r * 0.5, Stroke::new(1.3, color));
            p.circle_filled(ic, r * 0.2, color);
            if kind == UtilityIconKind::EyeOff {
                p.line_segment([Pos2::new(ic.x - r * 0.8, ic.y + r * 0.7), Pos2::new(ic.x + r * 0.8, ic.y - r * 0.7)], Stroke::new(1.5, color));
            }
        }
        UtilityIconKind::Plug => {
            p.line_segment([Pos2::new(ic.x - r * 0.3, ic.y - r * 0.8), Pos2::new(ic.x - r * 0.3, ic.y - r * 0.3)], Stroke::new(1.4, color));
            p.line_segment([Pos2::new(ic.x + r * 0.3, ic.y - r * 0.8), Pos2::new(ic.x + r * 0.3, ic.y - r * 0.3)], Stroke::new(1.4, color));
            let body = Rect::from_center_size(Pos2::new(ic.x, ic.y + r * 0.15), Vec2::new(r * 1.1, r * 0.85));
            p.rect_stroke(body, CornerRadius::same(2), Stroke::new(1.4, color), StrokeKind::Inside);
        }
        UtilityIconKind::Hourglass => {
            p.add(Shape::convex_polygon(
                vec![Pos2::new(ic.x - r * 0.65, ic.y - r * 0.8), Pos2::new(ic.x + r * 0.65, ic.y - r * 0.8), ic],
                color.gamma_multiply(0.3),
                Stroke::new(1.3, color),
            ));
            p.add(Shape::convex_polygon(
                vec![ic, Pos2::new(ic.x + r * 0.65, ic.y + r * 0.8), Pos2::new(ic.x - r * 0.65, ic.y + r * 0.8)],
                color.gamma_multiply(0.3),
                Stroke::new(1.3, color),
            ));
        }
        UtilityIconKind::Bulb => {
            p.circle_stroke(Pos2::new(ic.x, ic.y - r * 0.2), r * 0.55, Stroke::new(1.4, color));
            p.line_segment([Pos2::new(ic.x - r * 0.28, ic.y + r * 0.65), Pos2::new(ic.x + r * 0.28, ic.y + r * 0.65)], Stroke::new(1.6, color));
        }
        UtilityIconKind::Rocket => {
            p.add(Shape::convex_polygon(
                vec![Pos2::new(ic.x, ic.y - r * 0.9), Pos2::new(ic.x + r * 0.45, ic.y + r * 0.4), Pos2::new(ic.x - r * 0.45, ic.y + r * 0.4)],
                color.gamma_multiply(0.3),
                Stroke::new(1.4, color),
            ));
            p.circle_filled(Pos2::new(ic.x, ic.y - r * 0.1), r * 0.18, color);
        }
        UtilityIconKind::Clipboard => {
            let doc = Rect::from_center_size(Pos2::new(ic.x, ic.y + r * 0.1), Vec2::new(r * 1.2, r * 1.5));
            p.rect_stroke(doc, CornerRadius::same(1), Stroke::new(1.3, color), StrokeKind::Inside);
            let clip = Rect::from_center_size(Pos2::new(ic.x, ic.y - r * 0.7), Vec2::new(r * 0.65, r * 0.32));
            p.rect_filled(clip, CornerRadius::same(1), color);
        }
        UtilityIconKind::Undo => {
            p.line_segment([Pos2::new(ic.x - r * 0.65, ic.y - r * 0.15), Pos2::new(ic.x + r * 0.45, ic.y - r * 0.15)], Stroke::new(1.5, color));
            p.line_segment([Pos2::new(ic.x + r * 0.45, ic.y - r * 0.15), Pos2::new(ic.x + r * 0.65, ic.y + r * 0.2)], Stroke::new(1.5, color));
            p.line_segment([Pos2::new(ic.x + r * 0.65, ic.y + r * 0.2), Pos2::new(ic.x + r * 0.3, ic.y + r * 0.55)], Stroke::new(1.5, color));
            p.line_segment([Pos2::new(ic.x + r * 0.3, ic.y + r * 0.55), Pos2::new(ic.x - r * 0.35, ic.y + r * 0.55)], Stroke::new(1.5, color));
            p.add(Shape::convex_polygon(
                vec![
                    Pos2::new(ic.x - r * 0.9, ic.y - r * 0.15),
                    Pos2::new(ic.x - r * 0.35, ic.y - r * 0.65),
                    Pos2::new(ic.x - r * 0.35, ic.y + r * 0.35),
                ],
                color,
                Stroke::NONE,
            ));
        }
        _ => {
            let box_r = Rect::from_center_size(ic, Vec2::splat(r * 1.5));
            p.rect_stroke(box_r, CornerRadius::same(2), Stroke::new(1.3, color), StrokeKind::Inside);
        }
    }
}

#[allow(dead_code)]
pub(crate) fn paint_status_badge_icon(
    p: &Painter,
    rect: Rect,
    kind: StatusBadgeKind,
    color: Color32,
) {
    let doc_rect = Rect::from_min_size(
        Pos2::new(rect.left(), rect.center().y - 6.0),
        Vec2::new(9.0, 12.0),
    );
    p.rect_stroke(doc_rect, CornerRadius::same(1), Stroke::new(1.1, color), StrokeKind::Inside);
    let ch = match kind {
        StatusBadgeKind::Modified => "M",
        StatusBadgeKind::Added | StatusBadgeKind::Staged => "+",
        StatusBadgeKind::Untracked => "?",
        StatusBadgeKind::Deleted => "-",
        StatusBadgeKind::Conflicted => "!",
        StatusBadgeKind::Unchanged => return,
    };
    p.text(
        doc_rect.center(),
        Align2::CENTER_CENTER,
        ch,
        FontId::new(8.0, FontFamily::Monospace),
        color,
    );
}

#[allow(dead_code)]
pub(crate) fn paint_brand_monogram(
    p: &Painter,
    center: Pos2,
    size: f32,
    palette: &ThemePalette,
) {
    let r = size * 0.44;
    let cyan = to_color32(palette.accent);
    let mint = to_color32(palette.accent_mint);
    let indigo = to_color32(palette.accent_indigo);
    let bg = to_color32(palette.bg_elevated);
    let diamond = vec![
        Pos2::new(center.x, center.y - r),
        Pos2::new(center.x + r, center.y),
        Pos2::new(center.x, center.y + r),
        Pos2::new(center.x - r, center.y),
    ];
    p.add(Shape::convex_polygon(diamond, bg, Stroke::new(1.5, cyan)));
    p.line_segment(
        [Pos2::new(center.x - r * 0.45, center.y), Pos2::new(center.x, center.y - r * 0.45)],
        Stroke::new(2.0, mint),
    );
    p.line_segment(
        [Pos2::new(center.x, center.y + r * 0.45), Pos2::new(center.x + r * 0.45, center.y)],
        Stroke::new(2.0, indigo),
    );
    p.circle_filled(center, 2.0, cyan);
}
