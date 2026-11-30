use std::sync::mpsc;

use cg_core::I18n;
use cg_git::{CommitNode, GitEngine};
use eframe::egui::{self, RichText};

use crate::app::CleverGitApp;

pub(crate) const CONVENTIONAL_COMMIT_PREFIXES: [&str; 6] = [
    "feat:",
    "fix:",
    "refactor:",
    "chore:",
    "docs:",
    "test:",
];

pub(crate) fn format_full_commit_message(c: &CommitNode) -> String {
    if c.body.trim().is_empty() {
        c.subject.clone()
    } else {
        format!("{}\n\n{}", c.subject, c.body.trim_end())
    }
}

pub(crate) fn apply_conventional_prefix(message: &str, prefix: &str) -> String {
    if message.trim().is_empty() {
        return format!("{prefix} ");
    }
    let trimmed_lead = message.trim_start_matches([' ', '\t']);
    for existing in CONVENTIONAL_COMMIT_PREFIXES {
        if let Some(after) = trimmed_lead.strip_prefix(existing) {
            let rest = after.trim_start_matches([' ', '\t']);
            if rest.is_empty() {
                return format!("{prefix} ");
            }
            return format!("{prefix} {rest}");
        }
    }
    format!("{prefix} {trimmed_lead}")
}

pub(crate) fn is_message_empty_or_untouched_template(
    ctx: &egui::Context,
    message: &str,
    template_opt: Option<&str>,
) -> bool {
    if message.trim().is_empty() {
        return true;
    }
    if let Some(tpl) = template_opt
        && !tpl.trim().is_empty()
        && message.trim() == tpl.trim()
    {
        return true;
    }
    let stored_tpl: Option<String> =
        ctx.data(|d| d.get_temp(egui::Id::new("cg_untouched_commit_tpl")));
    stored_tpl.is_some_and(|tpl| !tpl.trim().is_empty() && message.trim() == tpl.trim())
}

pub(crate) fn is_trailer_line(line: &str) -> bool {
    let lower = line.trim().to_ascii_lowercase();
    [
        "co-authored-by:",
        "signed-off-by:",
        "reviewed-by:",
        "acked-by:",
        "tested-by:",
        "reported-by:",
    ]
    .iter()
    .any(|prefix| lower.starts_with(prefix))
}

pub(crate) fn format_co_author_trailer(name: &str, email: &str) -> Option<String> {
    let clean_name = name.trim();
    let clean_email = email.trim();
    if clean_name.is_empty() || clean_email.is_empty() {
        return None;
    }
    Some(format!("Co-authored-by: {clean_name} <{clean_email}>"))
}

pub(crate) fn message_has_co_author(message: &str, name: &str, email: &str) -> bool {
    let Some(trailer) = format_co_author_trailer(name, email) else {
        return false;
    };
    let trailer_lower = trailer.to_ascii_lowercase();
    let email_needle = format!("<{}>", email.trim().to_ascii_lowercase());
    message.lines().any(|line| {
        let l = line.trim().to_ascii_lowercase();
        l == trailer_lower || (l.starts_with("co-authored-by:") && l.contains(&email_needle))
    })
}

pub(crate) fn append_co_author_trailer(message: &mut String, name: &str, email: &str) -> bool {
    let Some(trailer) = format_co_author_trailer(name, email) else {
        return false;
    };
    if message_has_co_author(message, name, email) {
        return false;
    }
    let trimmed = message.trim_end();
    if trimmed.is_empty() {
        *message = format!("\n\n{trailer}");
    } else if trimmed.lines().last().is_some_and(is_trailer_line) {
        *message = format!("{trimmed}\n{trailer}");
    } else {
        *message = format!("{trimmed}\n\n{trailer}");
    }
    true
}

pub(crate) fn apply_commit_template_if_empty(
    message: &mut String,
    amend: bool,
    template: &str,
) -> bool {
    if amend || !message.trim().is_empty() || template.trim().is_empty() {
        return false;
    }
    *message = template.to_string();
    true
}

pub(crate) fn load_commit_template_into_message(message: &mut String, template: &str) -> bool {
    if template.trim().is_empty() {
        return false;
    }
    if message.trim().is_empty() {
        *message = template.to_string();
        return true;
    }
    if message.contains(template.trim()) {
        return false;
    }
    *message = format!("{}\n\n{}", message.trim_end(), template.trim_start());
    true
}

impl CleverGitApp {
    pub(crate) fn maybe_request_commit_ergonomics(&mut self, ctx: &egui::Context) {
        let Some(repo) = self.config.active_repo_path.clone() else {
            return;
        };
        if !repo.is_dir()
            || self.selection.commit_ergonomics_loading
            || self.selection.commit_ergonomics_loaded_repo.as_ref() == Some(&repo)
        {
            return;
        }
        self.selection.commit_ergonomics_loading = true;
        let (tx, rx) = mpsc::channel();
        self.selection.commit_ergonomics_rx = Some(rx);
        let ctx_clone = ctx.clone();
        std::thread::spawn(move || {
            let mut engine = GitEngine::new();
            let tpl = engine.read_commit_template(&repo).ok().flatten();
            let contributors = engine.list_repo_contributors(&repo, 50).unwrap_or_default();
            let _ = tx.send((repo, tpl, contributors));
            ctx_clone.request_repaint();
        });
    }

    pub(crate) fn poll_commit_ergonomics(&mut self) {
        let Some(ref rx) = self.selection.commit_ergonomics_rx else {
            return;
        };
        let Ok((repo, tpl, contributors)) = rx.try_recv() else {
            return;
        };
        self.selection.commit_ergonomics_loading = false;
        self.selection.commit_ergonomics_rx = None;
        if self.config.active_repo_path.as_ref() != Some(&repo) {
            return;
        }
        self.selection.commit_template_repo = Some(repo.clone());
        self.selection.commit_template_text = tpl.clone();
        self.selection.repo_contributors = contributors;
        self.selection.commit_ergonomics_loaded_repo = Some(repo);
        if let Some(ref template) = tpl {
            apply_commit_template_if_empty(
                &mut self.selection.commit_message,
                self.selection.commit_amend,
                template,
            );
        }
    }

    pub(crate) fn render_commit_no_verify_and_template(
        &mut self,
        ui: &mut egui::Ui,
        tr: &'static I18n,
    ) {
        ui.checkbox(&mut self.selection.commit_no_verify, tr.commit_no_verify)
            .on_hover_text(tr.commit_no_verify_tip);

        if let Some(tpl) = self.selection.commit_template_text.clone()
            && ui
                .small_button(tr.commit_load_template)
                .on_hover_text(tr.commit_load_template_tip)
                .clicked()
        {
            load_commit_template_into_message(&mut self.selection.commit_message, &tpl);
        }
    }

    pub(crate) fn render_commit_ergonomics_controls(
        &mut self,
        ui: &mut egui::Ui,
        tr: &'static I18n,
    ) {
        self.render_commit_no_verify_and_template(ui, tr);
        self.render_co_authors_menu(ui, tr);
    }

    pub(crate) fn render_co_authors_menu(&mut self, ui: &mut egui::Ui, tr: &'static I18n) {
        ui.menu_button(tr.commit_co_authors, |ui| {
            ui.set_min_width(270.0);
            if self.selection.commit_ergonomics_loading {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(tr.commit_co_authors);
                });
            } else if self.selection.repo_contributors.is_empty() {
                ui.label(RichText::new(tr.commit_co_authors_none).small());
            } else {
                let contributors = self.selection.repo_contributors.clone();
                egui::ScrollArea::vertical()
                    .id_salt("commit_co_authors_scroll")
                    .max_height(180.0)
                    .show(ui, |ui| {
                        for (name, email) in &contributors {
                            let added =
                                message_has_co_author(&self.selection.commit_message, name, email);
                            let label = format!("{name} <{email}>");
                            if ui.selectable_label(added, label).clicked() {
                                append_co_author_trailer(
                                    &mut self.selection.commit_message,
                                    name,
                                    email,
                                );
                                ui.close_menu();
                            }
                        }
                    });
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.selection.co_author_custom_name)
                        .hint_text(tr.commit_co_authors_name_hint)
                        .desired_width(110.0),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut self.selection.co_author_custom_email)
                        .hint_text(tr.commit_co_authors_email_hint)
                        .desired_width(140.0),
                );
            });
            let can_add = !self.selection.co_author_custom_name.trim().is_empty()
                && self.selection.co_author_custom_email.contains('@');
            if ui
                .add_enabled(can_add, egui::Button::new(tr.commit_co_authors_add_custom))
                .clicked()
            {
                let name = self.selection.co_author_custom_name.trim().to_string();
                let email = self.selection.co_author_custom_email.trim().to_string();
                if append_co_author_trailer(&mut self.selection.commit_message, &name, &email) {
                    self.selection.co_author_custom_name.clear();
                    self.selection.co_author_custom_email.clear();
                    ui.close_menu();
                }
            }
        })
        .response
        .on_hover_text(tr.commit_co_authors_tip);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn append_co_author_trailer_separates_body_and_groups_trailers_and_dedups() {
        let mut msg = String::from("feat: wire ergonomics");
        assert!(append_co_author_trailer(
            &mut msg,
            "Alice Dev",
            "alice@example.org"
        ));
        assert_eq!(
            msg,
            "feat: wire ergonomics\n\nCo-authored-by: Alice Dev <alice@example.org>"
        );

        assert!(!append_co_author_trailer(
            &mut msg,
            "Alice",
            "ALICE@EXAMPLE.ORG"
        ));

        assert!(append_co_author_trailer(
            &mut msg,
            "Bob Reviewer",
            "bob@example.org"
        ));
        assert_eq!(
            msg,
            "feat: wire ergonomics\n\nCo-authored-by: Alice Dev <alice@example.org>\nCo-authored-by: Bob Reviewer <bob@example.org>"
        );
    }

    #[test]
    fn apply_commit_template_if_empty_never_clobbers_draft_or_amend() {
        let mut draft = String::from("WIP message");
        assert!(!apply_commit_template_if_empty(&mut draft, false, "feat: tpl"));
        assert_eq!(draft, "WIP message");

        let mut empty = String::new();
        assert!(!apply_commit_template_if_empty(&mut empty, true, "feat: tpl"));
        assert!(empty.is_empty());

        assert!(apply_commit_template_if_empty(&mut empty, false, "feat: tpl"));
        assert_eq!(empty, "feat: tpl");
    }

    #[test]
    fn load_commit_template_into_message_appends_without_duplicating() {
        let mut msg = String::new();
        assert!(load_commit_template_into_message(&mut msg, "feat: tpl\n"));
        assert_eq!(msg, "feat: tpl\n");
        assert!(!load_commit_template_into_message(&mut msg, "feat: tpl\n"));

        let mut body = String::from("fix: bug");
        assert!(load_commit_template_into_message(&mut body, "Refs: #123"));
        assert_eq!(body, "fix: bug\n\nRefs: #123");
    }

    #[test]
    fn conventional_prefix_replaces_existing_and_preserves_multiline_body() {
        assert_eq!(apply_conventional_prefix("", "feat:"), "feat: ");
        assert_eq!(
            apply_conventional_prefix("feat: initial work\n\nBody line", "fix:"),
            "fix: initial work\n\nBody line"
        );
        assert_eq!(
            apply_conventional_prefix("chore: bump deps", "refactor:"),
            "refactor: bump deps"
        );
        assert_eq!(
            apply_conventional_prefix("plain subject", "feat:"),
            "feat: plain subject"
        );
    }
}
