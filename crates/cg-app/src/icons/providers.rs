use cg_core::{HostingProviderKind, ThemePalette};
use eframe::egui::{CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2};

use crate::theme::palette::provider_color;

/// Paint a crisp custom vector icon for each `HostingProviderKind` (never renders missing-glyph tofu squares).
pub(crate) fn paint_hosting_provider_icon(
    p: &Painter,
    center: Pos2,
    kind: HostingProviderKind,
    palette: &ThemePalette,
) {
    let c = provider_color(palette, kind);
    match kind {
        HostingProviderKind::GitHub => {
            p.circle_stroke(center, 6.2, Stroke::new(1.6, c));
            p.circle_filled(Pos2::new(center.x - 2.0, center.y - 0.5), 1.1, c);
            p.circle_filled(Pos2::new(center.x + 2.0, center.y - 0.5), 1.1, c);
            p.line_segment(
                [
                    Pos2::new(center.x - 3.2, center.y - 4.8),
                    Pos2::new(center.x - 1.5, center.y - 2.8),
                ],
                Stroke::new(1.4, c),
            );
            p.line_segment(
                [
                    Pos2::new(center.x + 3.2, center.y - 4.8),
                    Pos2::new(center.x + 1.5, center.y - 2.8),
                ],
                Stroke::new(1.4, c),
            );
        }
        HostingProviderKind::GitLab => {
            p.add(Shape::convex_polygon(
                vec![
                    Pos2::new(center.x - 5.5, center.y - 1.5),
                    Pos2::new(center.x - 3.5, center.y - 6.0),
                    Pos2::new(center.x, center.y - 1.5),
                    Pos2::new(center.x + 3.5, center.y - 6.0),
                    Pos2::new(center.x + 5.5, center.y - 1.5),
                    Pos2::new(center.x, center.y + 5.5),
                ],
                c.gamma_multiply(0.25),
                Stroke::new(1.5, c),
            ));
        }
        HostingProviderKind::Bitbucket => {
            p.add(Shape::convex_polygon(
                vec![
                    Pos2::new(center.x - 5.5, center.y - 5.0),
                    Pos2::new(center.x + 5.5, center.y - 5.0),
                    Pos2::new(center.x + 4.0, center.y + 5.0),
                    Pos2::new(center.x - 4.0, center.y + 5.0),
                ],
                c.gamma_multiply(0.20),
                Stroke::new(1.5, c),
            ));
            p.circle_filled(center, 1.8, c);
        }
        HostingProviderKind::GiteaForgejo => {
            let r = Rect::from_center_size(center, Vec2::new(9.5, 8.5));
            p.rect_stroke(r, CornerRadius::same(2), Stroke::new(1.5, c), StrokeKind::Inside);
            p.circle_stroke(
                Pos2::new(center.x + 5.2, center.y),
                2.2,
                Stroke::new(1.3, c),
            );
        }
        HostingProviderKind::Codeberg => {
            p.add(Shape::convex_polygon(
                vec![
                    Pos2::new(center.x, center.y - 5.8),
                    Pos2::new(center.x + 5.8, center.y + 4.8),
                    Pos2::new(center.x - 5.8, center.y + 4.8),
                ],
                c.gamma_multiply(0.22),
                Stroke::new(1.5, c),
            ));
        }
        HostingProviderKind::AzureDevOps => {
            p.add(Shape::convex_polygon(
                vec![
                    Pos2::new(center.x - 5.2, center.y + 3.2),
                    Pos2::new(center.x - 1.0, center.y - 5.5),
                    Pos2::new(center.x + 5.2, center.y - 2.0),
                    Pos2::new(center.x + 3.2, center.y + 4.8),
                ],
                c.gamma_multiply(0.24),
                Stroke::new(1.5, c),
            ));
        }
        HostingProviderKind::SelfHostedGit => {
            p.circle_stroke(
                Pos2::new(center.x - 2.5, center.y),
                3.6,
                Stroke::new(1.5, c),
            );
            p.circle_stroke(
                Pos2::new(center.x + 2.5, center.y),
                3.6,
                Stroke::new(1.5, c),
            );
        }
    }
}
