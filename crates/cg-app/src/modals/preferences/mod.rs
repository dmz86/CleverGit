pub mod ai_pages;
pub mod general_git;
pub mod hosting_accounts;
pub mod hosting_wizard;
pub mod hosting_wizard_oauth;
pub mod integrations_page;
pub mod keybindings_page;

use crate::app::CleverGitApp;
use crate::icons::{paint_chevron, paint_utility_icon, UtilityIconKind};
use crate::state::caches::{PrefTreeCategoryEntry, PrefTreeRow};
use crate::state::PreferencePage;
use crate::theme::palette::{
    hover_row_bg, on_accent, panel_border_color, pref_category_color, selection_row_bg,
    to_color32,
};
use egui::{
    self, Align, Align2, Color32, CornerRadius, FontFamily, FontId, Layout, Pos2, Rect, RichText,
    Sense, Stroke, StrokeKind, Vec2,
};

const ALL_PAGES: [PreferencePage; 14] = [
    PreferencePage::AppearanceLanguage,
    PreferencePage::WindowLayout,
    PreferencePage::Keybindings,
    PreferencePage::BranchingAndStash,
    PreferencePage::CommitGraphAndRefs,
    PreferencePage::GitFlowWorkflow,
    PreferencePage::DiffViewer,
    PreferencePage::ConflictSolver,
    PreferencePage::AiProviderConnection,
    PreferencePage::AiCommitPrompt,
    PreferencePage::AiConflictPrompt,
    PreferencePage::HostingProviders,
    PreferencePage::ToolsAndIntegrations,
    PreferencePage::DiagnosticsMaintenance,
];

impl CleverGitApp {
    pub(crate) fn render_preferences_window(&mut self, ctx: &egui::Context) {
        if !self.modals.show_settings_modal {
            return;
        }
        let open_seq_id = egui::Id::new(("cg_vp_open_seq", "cg_preferences_os_window"));
        let frame_seq = ctx
            .data(|d| d.get_temp::<u64>(egui::Id::new("cg_modals_frame_seq")))
            .unwrap_or(0);
        let tr = self.config.i18n();
        let title = format!("{} - CleverGit", tr.prefs_title);
        let viewport_id = egui::ViewportId::from_hash_of("clevergit_preferences_os_window");
        let builder = egui::ViewportBuilder::default()
            .with_title(title)
            .with_app_id("clevergit")
            .with_icon(crate::icons::shared_app_icon())
            .with_inner_size([900.0, 580.0])
            .with_min_inner_size([720.0, 460.0]);

        ctx.show_viewport_immediate(viewport_id, builder, |ctx, _class| {
            let close_req = ctx.input(|i| i.viewport().close_requested());
            let esc_close = self.modals.kb_capturing_action.is_none()
                && !ctx.memory(|m| m.any_popup_open())
                && ctx.input(|i| i.key_pressed(egui::Key::Escape));
            if close_req || esc_close {
                self.save_config_async();
                self.modals.show_settings_modal = false;
                self.modals.kb_capturing_action = None;
                ctx.data_mut(|d| d.remove::<u64>(open_seq_id));
                return;
            }
            let prev_seq = ctx.data(|d| d.get_temp::<u64>(open_seq_id));
            let was_open = if frame_seq > 0 {
                prev_seq == Some(frame_seq.wrapping_sub(1))
            } else {
                prev_seq.is_some()
            };
            ctx.data_mut(|d| d.insert_temp(open_seq_id, frame_seq));
            if !was_open {
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            let tr = self.config.i18n();
            let tree_bg = to_color32(self.palette.bg_secondary);
            let detail_bg = to_color32(self.palette.bg_primary);
            let bottom_bg = to_color32(self.palette.bg_secondary);
            let border_col = panel_border_color(&self.palette);
            let text_col = to_color32(self.palette.text_primary);
            let muted_col = to_color32(self.palette.text_muted);

            let mut save_and_close = false;
            let mut just_close = false;
            let mut apply_now = false;

            egui::TopBottomPanel::bottom("prefs_os_viewport_bottom_bar")
                .exact_height(42.0)
                .frame(
                    egui::Frame::NONE
                        .fill(bottom_bg)
                        .stroke(Stroke::new(1.0, border_col))
                        .inner_margin(egui::Margin::symmetric(14, 8)),
                )
                .show(ctx, |ui| {
                    self.render_prefs_bottom_bar(
                        ui,
                        &mut apply_now,
                        &mut save_and_close,
                        &mut just_close,
                    );
                });

            egui::SidePanel::left("prefs_os_viewport_left_tree")
                .resizable(true)
                .default_width(255.0)
                .width_range(210.0..=350.0)
                .frame(
                    egui::Frame::NONE
                        .fill(tree_bg)
                        .stroke(Stroke::new(1.0, border_col))
                        .inner_margin(egui::Margin::symmetric(10, 10)),
                )
                .show(ctx, |ui| {
                    self.render_prefs_sidebar_tree(ui);
                });

            egui::CentralPanel::default()
                .frame(
                    egui::Frame::NONE
                        .fill(detail_bg)
                        .inner_margin(egui::Margin::symmetric(18, 14)),
                )
                .show(ctx, |ui| {
                    ui.vertical(|ui| {
                        let cur_page = self.modals.selected_pref_page;
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(cur_page.category_label(tr))
                                    .size(13.0)
                                    .color(muted_col),
                            );
                            ui.label(RichText::new(">").size(13.0).color(muted_col));
                            ui.label(
                                RichText::new(cur_page.title(tr))
                                    .strong()
                                    .size(16.0)
                                    .color(text_col),
                            );
                        });
                        ui.add_space(6.0);
                        ui.separator();
                        ui.add_space(8.0);
                        egui::ScrollArea::vertical()
                            .id_salt(("prefs_os_right_detail_scroll", cur_page))
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.vertical(|ui| {
                                    self.render_preference_page_contents(ui, ctx, cur_page);
                                });
                            });
                    });
                });

            self.apply_prefs_footer_actions(apply_now, save_and_close, just_close);
        });
    }

    fn apply_prefs_footer_actions(
        &mut self,
        apply_now: bool,
        save_and_close: bool,
        just_close: bool,
    ) {
        let tr = self.config.i18n();
        if apply_now {
            self.save_config_async();
            self.modals.status_toast = format!(
                "{}: {} ({})",
                tr.btn_apply,
                tr.prefs_title,
                self.config.language.resolve().code()
            );
        }
        if save_and_close {
            self.save_config_async();
            self.modals.show_settings_modal = false;
            self.modals.kb_capturing_action = None;
            self.modals.status_toast = format!(
                "{} - {} ({})",
                tr.prefs_save_and_close,
                self.config.ai.provider.label(),
                self.config.ai.model
            );
        }
        if just_close {
            self.save_config_async();
            self.modals.show_settings_modal = false;
            self.modals.kb_capturing_action = None;
        }
    }

    fn render_prefs_bottom_bar(
        &mut self,
        ui: &mut egui::Ui,
        apply_now: &mut bool,
        save_and_close: &mut bool,
        just_close: &mut bool,
    ) {
        let tr = self.config.i18n();
        let muted_col = to_color32(self.palette.text_muted);
        let ai_col = pref_category_color(&self.palette, "ai");

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!(
                    "{}  •  {} [{}]",
                    self.config.language.resolve().native_name(),
                    self.config.ai.provider.label(),
                    self.config.ai.model
                ))
                .size(12.0)
                .color(muted_col),
            );
            if self.modals.selected_pref_page != PreferencePage::AiProviderConnection
                && ui
                    .button(RichText::new(tr.prefs_cat_ai).strong().color(ai_col))
                    .clicked()
            {
                self.modals.selected_pref_page = PreferencePage::AiProviderConnection;
                self.modals.kb_capturing_action = None;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button(tr.btn_close).clicked() {
                    *just_close = true;
                }
                if ui
                    .button(RichText::new(tr.prefs_save_and_close).strong())
                    .clicked()
                {
                    *save_and_close = true;
                }
                if ui.button(tr.btn_apply).clicked() {
                    *apply_now = true;
                }
            });
        });
    }

    fn render_prefs_sidebar_tree(&mut self, ui: &mut egui::Ui) {
        let tr = self.config.i18n();
        let border_col = panel_border_color(&self.palette);
        let text_col = to_color32(self.palette.text_primary);
        let muted_col = to_color32(self.palette.text_muted);
        let accent_col = to_color32(self.palette.accent);
        let on_sel = on_accent(&self.palette);
        let hover_bg = hover_row_bg(&self.palette);
        let sel_bg = selection_row_bg(&self.palette);

        let bg_col = to_color32(self.palette.bg_secondary);
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                let (sr, _) = ui.allocate_exact_size(Vec2::new(14.0, 14.0), Sense::hover());
                paint_utility_icon(
                    ui.painter(),
                    sr.center(),
                    14.0,
                    UtilityIconKind::Search,
                    muted_col,
                    bg_col,
                );
                let avail_w = (ui.available_width() - 28.0).max(100.0);
                ui.add_enabled(
                    self.modals.kb_capturing_action.is_none(),
                    egui::TextEdit::singleline(&mut self.modals.pref_search_query)
                        .hint_text(tr.prefs_search_hint)
                        .desired_width(avail_w),
                );
                if !self.modals.pref_search_query.is_empty() && ui.small_button("x").clicked() {
                    self.modals.pref_search_query.clear();
                }
            });
            ui.add_space(6.0);
            ui.separator();
            ui.add_space(6.0);

            let query_empty = self.modals.pref_search_query.trim().is_empty();
            let mut page_idx_cursor = 0usize;
            let hierarchy: Vec<PrefTreeCategoryEntry> = PreferencePage::tree_hierarchy()
                .iter()
                .map(|&(cat_id, pages)| {
                    let cat_label = pages[0].category_label(tr);
                    let entries = pages
                        .iter()
                        .map(|p| {
                            let idx = ALL_PAGES
                                .iter()
                                .position(|x| x == p)
                                .unwrap_or(page_idx_cursor);
                            page_idx_cursor += 1;
                            (idx, p.title(tr), p.search_keywords())
                        })
                        .collect();
                    (cat_id, cat_label, entries)
                })
                .collect();

            self.caches.pref_tree_rows.ensure_updated(
                &self.modals.pref_search_query,
                &self.modals.expanded_pref_categories,
                self.config.language.resolve().code(),
                &hierarchy,
            );

            let mut toggle_cat: Option<&'static str> = None;
            let mut select_page: Option<PreferencePage> = None;
            let row_count = self.caches.pref_tree_rows.rows.len();

            egui::ScrollArea::vertical()
                .id_salt("prefs_os_left_tree_scroll")
                .auto_shrink([false, false])
                .show_rows(ui, 26.0, row_count, |ui, row_range| {
                    let rows = &self.caches.pref_tree_rows.rows;
                    let selected_page = self.modals.selected_pref_page;
                    for r_i in row_range {
                        let row_w = ui.available_width().max(180.0);
                        match &rows[r_i] {
                            PrefTreeRow::CategoryHeader {
                                cat_id,
                                label,
                                is_expanded,
                            } => {
                                if paint_pref_tree_category_row(
                                    ui,
                                    &self.palette,
                                    row_w,
                                    cat_id,
                                    label,
                                    *is_expanded,
                                    hover_bg,
                                    muted_col,
                                    text_col,
                                ) && query_empty
                                {
                                    toggle_cat = Some(*cat_id);
                                }
                            }
                            PrefTreeRow::PageLeaf { page_index, title } => {
                                let page = ALL_PAGES[*page_index];
                                if paint_pref_tree_leaf_row(
                                    ui,
                                    row_w,
                                    title,
                                    selected_page == page,
                                    self.config.dark_mode,
                                    sel_bg,
                                    hover_bg,
                                    accent_col,
                                    border_col,
                                    on_sel,
                                    text_col,
                                ) {
                                    select_page = Some(page);
                                }
                            }
                        }
                    }
                });

            if let Some(cat_id) = toggle_cat {
                if self.modals.expanded_pref_categories.contains(cat_id) {
                    self.modals.expanded_pref_categories.remove(cat_id);
                } else {
                    self.modals.expanded_pref_categories.insert(cat_id.to_string());
                }
            }
            if let Some(page) = select_page {
                if page != PreferencePage::Keybindings {
                    self.modals.kb_capturing_action = None;
                }
                self.modals.selected_pref_page = page;
            }
        });
    }

    pub(crate) fn render_preference_page_contents(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        page: PreferencePage,
    ) {
        match page {
            PreferencePage::AppearanceLanguage => self.render_pref_appearance_language(ui, ctx),
            PreferencePage::WindowLayout => self.render_pref_window_layout(ui, ctx),
            PreferencePage::Keybindings => self.render_pref_keybindings_and_zoom(ui, ctx),
            PreferencePage::BranchingAndStash => self.render_pref_branching_stash(ui, ctx),
            PreferencePage::CommitGraphAndRefs => self.render_pref_commit_graph(ui),
            PreferencePage::GitFlowWorkflow => self.render_pref_git_flow(ui, ctx),
            PreferencePage::DiffViewer => self.render_pref_diff_viewer(ui, ctx),
            PreferencePage::ConflictSolver => self.render_pref_conflict_solver(ui, ctx),
            PreferencePage::AiProviderConnection => self.render_pref_ai_provider_connection(ui, ctx),
            PreferencePage::AiCommitPrompt => self.render_pref_ai_commit_prompt(ui, ctx),
            PreferencePage::AiConflictPrompt => self.render_pref_ai_conflict_prompt(ui, ctx),
            PreferencePage::HostingProviders => self.render_pref_hosting_providers(ui, ctx),
            PreferencePage::ToolsAndIntegrations => self.render_pref_tools_and_integrations(ui, ctx),
            PreferencePage::DiagnosticsMaintenance => self.render_pref_diagnostics_maintenance(ui, ctx),
        }
    }
}

fn paint_pref_category_icon(painter: &egui::Painter, ic: Pos2, cat_id: &str, col: Color32) {
    match cat_id {
        "general" => {
            painter.circle_stroke(ic, 5.0, Stroke::new(1.5, col));
            painter.circle_filled(ic, 2.0, col);
        }
        "git" => {
            painter.line_segment(
                [Pos2::new(ic.x - 3.0, ic.y - 5.0), Pos2::new(ic.x - 3.0, ic.y + 5.0)],
                Stroke::new(1.6, col),
            );
            painter.line_segment(
                [Pos2::new(ic.x - 3.0, ic.y + 1.0), Pos2::new(ic.x + 3.5, ic.y - 3.5)],
                Stroke::new(1.5, col),
            );
            painter.circle_filled(Pos2::new(ic.x - 3.0, ic.y - 5.0), 2.0, col);
            painter.circle_filled(Pos2::new(ic.x + 3.5, ic.y - 3.5), 2.0, col);
        }
        "diff" => {
            painter.rect_stroke(
                Rect::from_center_size(Pos2::new(ic.x - 3.0, ic.y), Vec2::new(5.0, 9.0)),
                CornerRadius::same(1),
                Stroke::new(1.3, col),
                StrokeKind::Inside,
            );
            painter.rect_stroke(
                Rect::from_center_size(Pos2::new(ic.x + 3.0, ic.y), Vec2::new(5.0, 9.0)),
                CornerRadius::same(1),
                Stroke::new(1.3, col),
                StrokeKind::Inside,
            );
        }
        "ai" => {
            painter.circle_stroke(ic, 5.0, Stroke::new(1.5, col));
            painter.line_segment(
                [Pos2::new(ic.x - 3.0, ic.y), Pos2::new(ic.x + 3.0, ic.y)],
                Stroke::new(1.4, col),
            );
            painter.line_segment(
                [Pos2::new(ic.x, ic.y - 3.0), Pos2::new(ic.x, ic.y + 3.0)],
                Stroke::new(1.4, col),
            );
        }
        _ => {
            painter.circle_stroke(Pos2::new(ic.x - 2.5, ic.y), 3.5, Stroke::new(1.4, col));
            painter.circle_stroke(Pos2::new(ic.x + 2.5, ic.y), 3.5, Stroke::new(1.4, col));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_pref_tree_category_row(
    ui: &mut egui::Ui,
    palette: &cg_core::ThemePalette,
    row_w: f32,
    cat_id: &str,
    label: &str,
    is_expanded: bool,
    hover_bg: Color32,
    muted_col: Color32,
    text_col: Color32,
) -> bool {
    let (cat_rect, cat_resp) = ui.allocate_exact_size(Vec2::new(row_w, 26.0), Sense::click());
    if cat_resp.hovered() {
        ui.painter()
            .rect_filled(cat_rect, CornerRadius::same(4), hover_bg);
    }
    paint_chevron(
        ui.painter(),
        Pos2::new(cat_rect.left() + 10.0, cat_rect.center().y),
        is_expanded,
        muted_col,
    );
    let cat_col = pref_category_color(palette, cat_id);
    paint_pref_category_icon(
        ui.painter(),
        Pos2::new(cat_rect.left() + 23.0, cat_rect.center().y),
        cat_id,
        cat_col,
    );
    ui.painter().text(
        Pos2::new(cat_rect.left() + 34.0, cat_rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::new(12.5, FontFamily::Proportional),
        text_col,
    );
    cat_resp.clicked()
}

#[allow(clippy::too_many_arguments)]
fn paint_pref_tree_leaf_row(
    ui: &mut egui::Ui,
    row_w: f32,
    title: &str,
    is_sel: bool,
    dark_mode: bool,
    sel_bg: Color32,
    hover_bg: Color32,
    accent_col: Color32,
    border_col: Color32,
    on_sel: Color32,
    text_col: Color32,
) -> bool {
    let (leaf_rect, leaf_resp) = ui.allocate_exact_size(Vec2::new(row_w, 26.0), Sense::click());
    if is_sel {
        ui.painter()
            .rect_filled(leaf_rect, CornerRadius::same(4), sel_bg);
        ui.painter().line_segment(
            [
                Pos2::new(leaf_rect.left() + 2.0, leaf_rect.top() + 4.0),
                Pos2::new(leaf_rect.left() + 2.0, leaf_rect.bottom() - 4.0),
            ],
            Stroke::new(3.0, accent_col),
        );
    } else if leaf_resp.hovered() {
        ui.painter()
            .rect_filled(leaf_rect, CornerRadius::same(4), hover_bg);
    }
    ui.painter().line_segment(
        [
            Pos2::new(leaf_rect.left() + 13.0, leaf_rect.top()),
            Pos2::new(leaf_rect.left() + 13.0, leaf_rect.bottom()),
        ],
        Stroke::new(1.0, border_col.gamma_multiply(0.75)),
    );
    ui.painter().text(
        Pos2::new(leaf_rect.left() + 24.0, leaf_rect.center().y),
        Align2::LEFT_CENTER,
        title,
        FontId::new(12.0, FontFamily::Proportional),
        if is_sel && dark_mode {
            on_sel
        } else if is_sel {
            accent_col
        } else {
            text_col
        },
    );
    leaf_resp.clicked()
}
