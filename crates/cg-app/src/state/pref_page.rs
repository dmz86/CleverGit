use cg_core::I18n;

/// Extensible pages for the left-tree + right-panel Preferences window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PreferencePage {
    AppearanceLanguage,
    WindowLayout,
    Keybindings,
    BranchingAndStash,
    CommitGraphAndRefs,
    GitFlowWorkflow,
    DiffViewer,
    ConflictSolver,
    AiProviderConnection,
    AiCommitPrompt,
    AiConflictPrompt,
    HostingProviders,
    ToolsAndIntegrations,
    DiagnosticsMaintenance,
}

impl PreferencePage {
    pub fn category_id(&self) -> &'static str {
        match self {
            Self::AppearanceLanguage | Self::WindowLayout | Self::Keybindings => "general",
            Self::BranchingAndStash | Self::CommitGraphAndRefs | Self::GitFlowWorkflow => "git",
            Self::DiffViewer | Self::ConflictSolver => "diff",
            Self::AiProviderConnection | Self::AiCommitPrompt | Self::AiConflictPrompt => "ai",
            Self::HostingProviders
            | Self::ToolsAndIntegrations
            | Self::DiagnosticsMaintenance => "integrations",
        }
    }

    pub fn category_label(&self, tr: &'static I18n) -> &'static str {
        match self.category_id() {
            "general" => tr.prefs_cat_general,
            "git" => tr.prefs_cat_git,
            "diff" => tr.prefs_cat_diff_conflict,
            "ai" => tr.prefs_cat_ai,
            _ => tr.prefs_cat_integrations,
        }
    }

    pub fn title(&self, tr: &'static I18n) -> &'static str {
        match self {
            Self::AppearanceLanguage => tr.prefs_page_appearance_lang,
            Self::WindowLayout => tr.prefs_page_window_layout,
            Self::Keybindings => tr.prefs_page_keybindings,
            Self::BranchingAndStash => tr.prefs_page_branching_stash,
            Self::CommitGraphAndRefs => tr.prefs_page_commit_graph,
            Self::GitFlowWorkflow => tr.prefs_page_git_flow,
            Self::DiffViewer => tr.prefs_page_diff_viewer,
            Self::ConflictSolver => tr.prefs_page_conflict_solver,
            Self::AiProviderConnection => tr.prefs_page_ai_provider,
            Self::AiCommitPrompt => tr.prefs_page_ai_commit_prompt,
            Self::AiConflictPrompt => tr.prefs_page_ai_conflict_prompt,
            Self::HostingProviders => tr.prefs_page_hosting,
            Self::ToolsAndIntegrations => tr.pref_tab_integrations,
            Self::DiagnosticsMaintenance => tr.prefs_page_diagnostics,
        }
    }

    pub fn search_keywords(&self) -> &'static str {
        match self {
            Self::AppearanceLanguage => {
                "language lingua idioma langue sprache 日本語 theme dark light appearance"
            }
            Self::WindowLayout => {
                "layout tiles sidebar split working tree standard perspective reset"
            }
            Self::Keybindings => {
                "keybindings shortcuts zoom font scale hotkeys reset conflict"
            }
            Self::BranchingAndStash => {
                "branch checkout stash autostash pull rebase merge auto-fetch fetch polling interval"
            }
            Self::CommitGraphAndRefs => "commit graph log ref group regex signoff amend",
            Self::GitFlowWorkflow => "gitflow git-flow feature release hotfix main develop",
            Self::DiffViewer => "diff side by side unified compact whitespace word wrap",
            Self::ConflictSolver => "conflict solver 3-way merge ours theirs base",
            Self::AiProviderConnection => {
                "ai gemini agy claude openai ollama model api key connection"
            }
            Self::AiCommitPrompt => "ai commit prompt template conventional reword",
            Self::AiConflictPrompt => "ai conflict resolution prompt 3-way merge",
            Self::HostingProviders => "hosting github gitlab bitbucket azure pull request pr ci",
            Self::ToolsAndIntegrations => {
                "external diff merge tool bugtraq jira jenkins teamcity spell check hunspell prompt template coding agent"
            }
            Self::DiagnosticsMaintenance => "diagnostics console log git gc maintenance config",
        }
    }

    pub fn tree_hierarchy() -> &'static [(&'static str, &'static [PreferencePage])] {
        &[
            (
                "general",
                &[
                    Self::AppearanceLanguage,
                    Self::WindowLayout,
                    Self::Keybindings,
                ],
            ),
            (
                "git",
                &[
                    Self::BranchingAndStash,
                    Self::CommitGraphAndRefs,
                    Self::GitFlowWorkflow,
                ],
            ),
            ("diff", &[Self::DiffViewer, Self::ConflictSolver]),
            (
                "ai",
                &[
                    Self::AiProviderConnection,
                    Self::AiCommitPrompt,
                    Self::AiConflictPrompt,
                ],
            ),
            (
                "integrations",
                &[
                    Self::HostingProviders,
                    Self::ToolsAndIntegrations,
                    Self::DiagnosticsMaintenance,
                ],
            ),
        ]
    }
}
