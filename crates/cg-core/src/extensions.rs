use std::collections::HashSet;
use std::path::Path;

use regex::Regex;
use serde::{Deserialize, Serialize};

/// Mode for Git-Flow configuration (Classic AVH multi-release vs Git-Flow Light single-trunk).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum GitFlowMode {
    #[default]
    Classic,
    Light,
}

/// Finishing strategy for SmartGit-inspired Feature Flow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum FeatureFinishMode {
    #[default]
    Merge,
    Rebase,
    Squash,
    SideLoopMerge,
}

impl FeatureFinishMode {
    pub fn all() -> &'static [Self] {
        &[
            Self::Merge,
            Self::Rebase,
            Self::Squash,
            Self::SideLoopMerge,
        ]
    }
}

/// Guided Feature Flow settings (trunks, feature branch prefix, atomic finish strategy).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeatureFlowConfig {
    #[serde(default = "default_feature_trunks")]
    pub trunk_branches: Vec<String>,
    #[serde(default = "default_feature_flow_prefix")]
    pub feature_prefix: String,
    #[serde(default)]
    pub default_finish_mode: FeatureFinishMode,
    #[serde(default = "default_true_ext")]
    pub delete_branch_on_finish: bool,
    #[serde(default)]
    pub push_after_finish: bool,
}

fn default_feature_trunks() -> Vec<String> {
    vec!["main".to_string(), "master".to_string()]
}

fn default_feature_flow_prefix() -> String {
    "feature/".to_string()
}

fn default_true_ext() -> bool {
    true
}

impl Default for FeatureFlowConfig {
    fn default() -> Self {
        Self {
            trunk_branches: default_feature_trunks(),
            feature_prefix: default_feature_flow_prefix(),
            default_finish_mode: FeatureFinishMode::Merge,
            delete_branch_on_finish: true,
            push_after_finish: false,
        }
    }
}

/// Focused sub-views inside the guided Standard Window (`WindowPerspective::Standard`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum StandardSubView {
    #[default]
    LocalFiles,
    MyHistory,
    History,
}

/// Issue-linking rule compatible with SmartGit / SVN `bugtraq:*` conventions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BugtraqRule {
    #[serde(default)]
    pub name: String,
    /// Regex matching issue references; capture group 1 (or group 0 if none) replaces `%BUGID%`.
    #[serde(default)]
    pub pattern: String,
    /// Target URL template containing `%BUGID%`, e.g. `https://jira.example.com/browse/%BUGID%`.
    #[serde(default)]
    pub url_template: String,
    #[serde(default = "default_true_ext")]
    pub enabled: bool,
}

/// A resolved clickable issue link inside a commit message or journal entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueLinkMatch {
    pub display_text: String,
    pub issue_id: String,
    pub url: String,
    pub start: usize,
    pub end: usize,
}

/// Extract non-overlapping Bugtraq issue links from a commit message.
pub fn extract_issue_links(text: &str, rules: &[BugtraqRule]) -> Vec<IssueLinkMatch> {
    let mut matches = Vec::new();
    for rule in rules {
        if !rule.enabled || rule.pattern.trim().is_empty() || rule.url_template.trim().is_empty() {
            continue;
        }
        let Ok(re) = Regex::new(&rule.pattern) else {
            continue;
        };
        for caps in re.captures_iter(text) {
            let Some(full) = caps.get(0) else {
                continue;
            };
            let id_match = caps.get(1).unwrap_or(full);
            let issue_id = id_match.as_str().to_string();
            let url = rule.url_template.replace("%BUGID%", &issue_id);
            let overlaps = matches
                .iter()
                .any(|m: &IssueLinkMatch| full.start() < m.end && full.end() > m.start);
            if !overlaps {
                matches.push(IssueLinkMatch {
                    display_text: full.as_str().to_string(),
                    issue_id,
                    url,
                    start: full.start(),
                    end: full.end(),
                });
            }
        }
    }
    matches.sort_by_key(|m| m.start);
    matches
}

/// Parse `bugtraq.*` key=value lines (e.g. from `git config --get-regexp '^bugtraq\.'`) into rules.
pub fn parse_bugtraq_git_config(lines: &str) -> Vec<BugtraqRule> {
    let mut url: Option<String> = None;
    let mut logregex: Option<String> = None;
    for raw in lines.lines() {
        let line = raw.trim();
        if let Some((k, v)) = line.split_once(char::is_whitespace) {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            if key == "bugtraq.url" && !val.is_empty() {
                url = Some(val);
            } else if key == "bugtraq.logregex" && !val.is_empty() {
                logregex = Some(val);
            }
        }
    }
    match (url, logregex) {
        (Some(url_template), Some(pattern)) => vec![BugtraqRule {
            name: "Git bugtraq".to_string(),
            pattern,
            url_template,
            enabled: true,
        }],
        _ => Vec::new(),
    }
}

/// External diff or 3-way merge tool command configuration.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ExternalToolCommand {
    #[serde(default)]
    pub program: String,
    /// Arguments template supporting `${LOCAL}`, `${REMOTE}`, `${BASE}`, `${MERGED}`, `${FILE}`.
    #[serde(default)]
    pub args_template: String,
}

impl ExternalToolCommand {
    pub fn is_configured(&self) -> bool {
        !self.program.trim().is_empty()
    }
}

/// Context scope where a user-configured external custom tool appears.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ExternalToolScope {
    #[default]
    Commit,
    Branch,
    File,
    Repository,
}

impl ExternalToolScope {
    pub fn all() -> &'static [Self] {
        &[Self::Commit, Self::Branch, Self::File, Self::Repository]
    }
}

/// User-defined External Tool invoked from Commit/Branch/File context menus with variable substitution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalCustomTool {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub scope: ExternalToolScope,
    #[serde(default)]
    pub program: String,
    /// Supports `${SHA}`, `${SHORT_SHA}`, `${BRANCH}`, `${FILE}`, `${REPO}`, `${SUBJECT}`.
    #[serde(default)]
    pub args_template: String,
    #[serde(default)]
    pub confirm_before_run: bool,
}

/// Atlassian Jira integration configuration for issue selection and push resolution.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JiraConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub email_or_username: String,
    #[serde(default, skip_serializing)]
    pub api_token: String,
    #[serde(default)]
    pub project_key: String,
    #[serde(default = "default_jira_resolve_transition")]
    pub resolve_transition_name: String,
}

fn default_jira_resolve_transition() -> String {
    "Done".to_string()
}

impl Default for JiraConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            base_url: String::new(),
            email_or_username: String::new(),
            api_token: String::new(),
            project_key: String::new(),
            resolve_transition_name: default_jira_resolve_transition(),
        }
    }
}

impl std::fmt::Debug for JiraConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JiraConfig")
            .field("enabled", &self.enabled)
            .field("base_url", &self.base_url)
            .field("email_or_username", &self.email_or_username)
            .field(
                "api_token",
                if self.api_token.is_empty() {
                    &""
                } else {
                    &"[REDACTED]"
                },
            )
            .field("project_key", &self.project_key)
            .field("resolve_transition_name", &self.resolve_transition_name)
            .finish()
    }
}

impl JiraConfig {
    pub fn is_configured(&self) -> bool {
        self.enabled && !self.base_url.trim().is_empty() && !self.api_token.trim().is_empty()
    }
}

/// Standalone CI/CD server type (Jenkins or TeamCity).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CiConnectorKind {
    #[default]
    Jenkins,
    TeamCity,
}

impl CiConnectorKind {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Jenkins => "Jenkins",
            Self::TeamCity => "TeamCity",
        }
    }
}

/// Standalone CI/CD connector configuration (Jenkins / TeamCity).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CiConnectorConfig {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub kind: CiConnectorKind,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub username: String,
    #[serde(default, skip_serializing)]
    pub api_token: String,
    /// Jenkins job path (e.g. `job/my-app`) or TeamCity buildTypeId.
    #[serde(default)]
    pub job_or_build_type: String,
    #[serde(default = "default_true_ext")]
    pub enabled: bool,
}

impl Default for CiConnectorConfig {
    fn default() -> Self {
        Self {
            name: String::new(),
            kind: CiConnectorKind::Jenkins,
            base_url: String::new(),
            username: String::new(),
            api_token: String::new(),
            job_or_build_type: String::new(),
            enabled: true,
        }
    }
}

impl std::fmt::Debug for CiConnectorConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CiConnectorConfig")
            .field("name", &self.name)
            .field("kind", &self.kind)
            .field("base_url", &self.base_url)
            .field("username", &self.username)
            .field(
                "api_token",
                if self.api_token.is_empty() {
                    &""
                } else {
                    &"[REDACTED]"
                },
            )
            .field("job_or_build_type", &self.job_or_build_type)
            .field("enabled", &self.enabled)
            .finish()
    }
}

/// Custom Ask-AI prompt template supporting `{{branch}}`, `{{diff}}`, `{{commit}}`, `{{file}}`, `{{staged}}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiPromptTemplate {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub prompt: String,
}

pub fn default_ai_prompt_templates() -> Vec<AiPromptTemplate> {
    vec![
        AiPromptTemplate {
            name: "Security & Bug Review".to_string(),
            prompt: "Review the diff on branch {{branch}} for security vulnerabilities, edge cases, and race conditions:\n\n{{diff}}".to_string(),
        },
        AiPromptTemplate {
            name: "PR Description".to_string(),
            prompt: "Write a clear Pull Request description (Summary, Key Changes, Test Plan) for branch {{branch}}:\n\n{{diff}}".to_string(),
        },
        AiPromptTemplate {
            name: "Release Notes".to_string(),
            prompt: "Summarize commit {{commit}} on {{branch}} into concise user-facing release notes:\n\n{{diff}}".to_string(),
        },
    ]
}

/// Render an Ask-AI template by interpolating `{{ branch }}`, `{{ diff }}`, `{{ commit }}`, `{{ file }}`, `{{ staged }}`.
pub fn render_ai_prompt_template(
    template: &str,
    branch: &str,
    diff: &str,
    commit: &str,
    file: &str,
    staged: &str,
) -> String {
    let mut out = template.to_string();
    for (keys, val) in [
        (&["{{branch}}", "{{ branch }}"][..], branch),
        (&["{{diff}}", "{{ diff }}"][..], diff),
        (&["{{commit}}", "{{ commit }}"][..], commit),
        (&["{{file}}", "{{ file }}"][..], file),
        (&["{{staged}}", "{{ staged }}"][..], staged),
    ] {
        for k in keys {
            out = out.replace(k, val);
        }
    }
    out
}

/// Supported CLI coding agents executed inside isolated Git worktrees.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CodingAgentKind {
    #[default]
    Agy,
    Claude,
    Codex,
    Custom,
}

impl CodingAgentKind {
    pub fn all() -> &'static [Self] {
        &[Self::Agy, Self::Claude, Self::Codex, Self::Custom]
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Agy => "Antigravity (agy)",
            Self::Claude => "Claude Code (claude)",
            Self::Codex => "OpenAI Codex (codex)",
            Self::Custom => "Custom CLI Agent",
        }
    }

    pub fn default_command(&self) -> &'static str {
        match self {
            Self::Agy => "agy",
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Custom => "",
        }
    }
}

/// Coding Agent Worktree Orchestrator preferences.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodingAgentConfig {
    #[serde(default)]
    pub kind: CodingAgentKind,
    #[serde(default)]
    pub custom_command: String,
    #[serde(default = "default_agent_branch_prefix")]
    pub branch_prefix: String,
}

fn default_agent_branch_prefix() -> String {
    "agent/".to_string()
}

impl Default for CodingAgentConfig {
    fn default() -> Self {
        Self {
            kind: CodingAgentKind::Agy,
            custom_command: String::new(),
            branch_prefix: default_agent_branch_prefix(),
        }
    }
}

/// Spell checker configuration for commit messages (built-in EN/IT/dev dictionary + optional Hunspell `.dic`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpellCheckConfig {
    #[serde(default = "default_true_ext")]
    pub enabled: bool,
    /// Optional path to a LibreOffice / OpenOffice / Hunspell `.dic` dictionary file.
    #[serde(default)]
    pub custom_dic_path: String,
    /// User-added custom words ignored by the spell checker.
    #[serde(default)]
    pub user_words: Vec<String>,
}

impl Default for SpellCheckConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            custom_dic_path: String::new(),
            user_words: Vec::new(),
        }
    }
}

/// A flagged misspelled word inside a commit message with suggestions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MisspelledWord {
    pub word: String,
    pub start: usize,
    pub end: usize,
    pub suggestions: Vec<String>,
}

/// Lightweight commit-message spell checker supporting built-in vocabulary + Hunspell `.dic` files.
#[derive(Debug, Clone)]
pub struct CommitSpellChecker {
    words: HashSet<String>,
}

const BUILTIN_SPELL_WORDS: &str = "\
a about above across add added adding addition adjust adjusted after again against all allow \
allowed allows also always amend amended an and another any api app apply applied are around as \
ask async at auth auto avoid back badge banner base based basic batch be because been before \
begin behavior better between binary blame block blocks branch branches bug bugs build builds \
bundle button by cache cached call called can cancel case catch cause change changed changes \
check checked checker checks checkout cherry ci clean cleanup clear cli click client clone \
close closed code coding color colors column columns command commands comment comments commit \
commits committed compare complete config configure conflict conflicts connect connected console \
context continue control copy core correct count crash create created creation current custom \
dag dark data database date debug default defaults delete deleted deletion diff diffs dir \
directory dirty disable disabled discard display do dock docs doc documentation done down \
drag drop duplicate edit editor enable enabled end engine ensure entry env error errors event \
events exact example exclude execute exist existing exit expand explain export external extra \
fail failed failure fallback fast feature features fetch fetched file files filter filters find \
finish finished fix fixed fixes fixup flag flags flow focus folder font fonts force format \
forward found frame from full function functions fuzzy git github gitlab gitea gitlab-ci graph \
group groups guard gui guide guides handle handler handling hard hash head header height help \
hex hide highlight highlighter history hook hooks host hosting hotfix hover html http https \
hunk hunks icon icons id ignore ignored image import improve improved in include index info \
init inline input inspect inspector install integration interactive interface invalid issue \
issues it item items java jira job jobs journal json keep key keyboard keyring keys kind label \
labels lane lanes lang language languages large last latest launch layout lazy left legacy \
length level lfs lib library light line lines link linked links list live load loaded loading \
local lock locked log login logic long loop main mainline make manage manager map mark marker \
markers match matcher max menu merge merged merges message messages meta metadata method \
minified min missing mixed modal mode model models modify modified module modules more move \
moved multi name named names nav navigation need new next no node nodes non none not note notes \
notify null number oauth object of off offset old ollama on once one only open opened option \
options order origin original other our ours out output overlap override overview page pane \
panes panel panels param parent parents parse parsed parser part partial pass passed patch path \
paths pattern patterns per perf performance persist persisted perspective pick pill pipeline \
plain plan plugin point pop popover popup port position possible pr prefix pref prefs \
preferences preserve preview prev previous print priority private process profile project \
prompt prompts provider providers prune public pull pulled push pushed pushable query quick \
quiet rail range rate raw read ready rebase rebased rebuild recent record red redo ref refactor \
refactored reflog refs regex region release reload remote remotes remove removed rename renamed \
render renderer reorder repair replace reply repo repos repository request required reset \
resize resolve resolved resolver resource response restore result results retry return rev \
revert reverted review reviewer reviewers reword ribbon right root row rows rule rules run \
running rust safe safeguard safety save saved scale scan schema scope screen scroll search \
second section security see select selected selection self send separate server service session \
set setting settings setup sha share shared shell shortcut shortcuts show shown side sign \
signed signing simple single size skip slash slice small smart snapshot snippet soft solver \
sort source space split squash squashed ssh stage staged staging standard start started state \
static status stash stashed stashes step steps stop storage store strategy stream string strip \
struct style sub subject submodule submodules submit subview success suggest suggestion summary \
support supported switch symbol sync syntax system tab table tabs tag tags target task tasks \
team teamcity template templates test tests text theme their theirs then there this thread \
three through tile tiles time timeline timeout title to toggle token tokens tool toolbar tools \
top tree trigger trim true trunk try type types ui unable uncheck undo unified unit unknown \
unlock unpushed unstage unstaged untracked up update updated upgrade upload upstream url use \
used user using util utils valid validate value values var variable version versions vertical \
view views virtual visible visual warn warning watch watcher web white whitespace width window \
with without wizard word words work workflow workflows working workspace worktree worktrees \
wrap write wrong xml yaml yes \
aggiunto aggiungi aggiornamento aggiornato analisi anteprima apri attivo autore azione azioni \
barra blocco branch campo carica caricamento chiudi codice collegamento collegamenti colore \
colonna comando commento commit completa completato configurazione conflitto conflitti \
confronto connessione contesto continua copia correzione corretto crea creato cronologia dati \
dettaglio diff differenze directory disabilita elimina errore errori esegui esempio esporta \
esterno file filtro filtri firma firmato flusso fonte forza funzione funzioni gestore gestione \
grafo gruppo guida icone ignora immagine importa migliora miglioramento incolla indice info \
inizializza inserisci integra integrazione interfaccia interno invia istruzione larghezza \
layout lettura lingua linee link lista locale blocca log manuale menu merge messaggio messaggi \
metodo modifica modificato modulo mostra muovi navigazione nome nota note nuovo nuova opzioni \
ordine origine pagina pannello parametri padre percorso persi personalizza piano preferenze \
prepara prev precedente principale problema problemi progetto prompt provider pull push quadro \
rapido rebase recupera recupero registra regola regole remoto rimuovi rinomina riordina \
ripristina risolto risolvi risoluzione risultato ritorna salva salvato scarica schermo scuro \
seleziona selezionato selettore sezione sicurezza singolo sistema sorgente sposta stato stash \
strumenti strumento stile supporto tab tabella tag tema testo tipo titolo tutti ultimo unisci \
utente valore versione vista visualizza \
feat chore docs refactor perf ci build wip revert merge fixup squash";

impl CommitSpellChecker {
    pub fn from_config(cfg: &SpellCheckConfig) -> Self {
        let mut words: HashSet<String> = BUILTIN_SPELL_WORDS
            .split_whitespace()
            .map(|w| w.to_ascii_lowercase())
            .collect();
        for w in &cfg.user_words {
            let clean = w.trim().to_ascii_lowercase();
            if !clean.is_empty() {
                words.insert(clean);
            }
        }
        let dic_path = cfg.custom_dic_path.trim();
        if !dic_path.is_empty() {
            Self::load_hunspell_dic(Path::new(dic_path), &mut words);
        }
        Self { words }
    }

    fn load_hunspell_dic(path: &Path, words: &mut HashSet<String>) {
        let Ok(content) = std::fs::read_to_string(path) else {
            return;
        };
        for (idx, line) in content.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.is_empty() || (idx == 0 && trimmed.chars().all(|c| c.is_ascii_digit())) {
                continue;
            }
            let base = trimmed.split('/').next().unwrap_or(trimmed).trim();
            if !base.is_empty() {
                words.insert(base.to_lowercase());
            }
        }
    }

    /// Inspect commit message text and return misspelled words (skipping code spans, paths, SHAs, URLs).
    pub fn check_text(&self, text: &str) -> Vec<MisspelledWord> {
        let mut out = Vec::new();
        let bytes = text.as_bytes();
        let mut i = 0usize;
        let mut in_backticks = false;

        while i < bytes.len() {
            if bytes[i] == b'`' {
                in_backticks = !in_backticks;
                i += 1;
                continue;
            }
            if in_backticks {
                i += 1;
                continue;
            }
            // Skip tokens that look like URLs or file paths
            let rest = &text[i..];
            if rest.starts_with("http://") || rest.starts_with("https://") {
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                continue;
            }
            let ch = rest.chars().next().unwrap();
            if ch.is_alphabetic() {
                let start = i;
                while i < bytes.len() {
                    let c = text[i..].chars().next().unwrap();
                    if c.is_alphabetic() || c == '\'' {
                        i += c.len_utf8();
                    } else {
                        break;
                    }
                }
                let end = i;
                // Skip identifiers connected by `_`, `/`, `.`, or digits right before/after
                let prev_ident = start > 0
                    && matches!(bytes[start - 1], b'_' | b'/' | b'.' | b'-' | b'0'..=b'9');
                let next_ident = end < bytes.len()
                    && matches!(bytes[end], b'_' | b'/' | b'.' | b'0'..=b'9');
                if prev_ident || next_ident {
                    continue;
                }
                let token = &text[start..end];
                if token.chars().count() < 3 {
                    continue;
                }
                // Skip ALL-CAPS acronyms (e.g. JIRA, HTTP, SQL) and camelCase identifiers
                if token.chars().all(|c| c.is_uppercase()) {
                    continue;
                }
                let has_internal_upper = token.chars().skip(1).any(|c| c.is_uppercase());
                if has_internal_upper {
                    continue;
                }
                let lower = token.to_lowercase();
                if !self.is_known_word(&lower) {
                    let suggestions = self.suggest(&lower, 3);
                    out.push(MisspelledWord {
                        word: token.to_string(),
                        start,
                        end,
                        suggestions,
                    });
                }
            } else {
                i += ch.len_utf8();
            }
        }
        out
    }

    fn is_known_word(&self, lower: &str) -> bool {
        if self.words.contains(lower) {
            return true;
        }
        // Simple English/Italian suffix stripping so regular inflections aren't falsely flagged
        for suffix in ["ing", "ed", "es", "s", "ly", "er", "ment", "tion", "able"] {
            if let Some(stem) = lower.strip_suffix(suffix)
                && stem.len() >= 3
                && (self.words.contains(stem)
                    || self.words.contains(&format!("{stem}e")))
            {
                return true;
            }
        }
        false
    }

    fn suggest(&self, word: &str, max_results: usize) -> Vec<String> {
        let mut scored: Vec<(usize, &String)> = self
            .words
            .iter()
            .filter(|cand| cand.len().abs_diff(word.len()) <= 2)
            .filter_map(|cand| {
                let d = levenshtein_bounded(word, cand, 2);
                (d <= 2).then_some((d, cand))
            })
            .collect();
        scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)));
        scored
            .into_iter()
            .take(max_results)
            .map(|(_, w)| w.clone())
            .collect()
    }
}

fn levenshtein_bounded(a: &str, b: &str, max_dist: usize) -> usize {
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    if a_chars.len().abs_diff(b_chars.len()) > max_dist {
        return max_dist + 1;
    }
    let mut prev: Vec<usize> = (0..=b_chars.len()).collect();
    let mut curr = vec![0usize; b_chars.len() + 1];
    for (i, &ca) in a_chars.iter().enumerate() {
        curr[0] = i + 1;
        let mut row_min = curr[0];
        for (j, &cb) in b_chars.iter().enumerate() {
            let cost = usize::from(ca != cb);
            curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
            row_min = row_min.min(curr[j + 1]);
        }
        if row_min > max_dist {
            return max_dist + 1;
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b_chars.len()]
}

/// Build a shareable SmartLink URL pointing to an exact commit (and optional file/line) on its hosting provider,
/// falling back to a canonical `clevergit://commit/...` URI when no HTTP remote URL is configured.
pub fn build_smart_link(
    remote_url: Option<&str>,
    sha: &str,
    file_path: Option<&str>,
    line: Option<usize>,
) -> String {
    let clean_sha = sha.trim();
    if let Some(raw_remote) = remote_url
        && let Some(web_base) = remote_url_to_web_base(raw_remote)
    {
        let lower = web_base.to_ascii_lowercase();
        if lower.contains("gitlab") {
            return match file_path {
                Some(fp) if !fp.is_empty() => match line {
                    Some(l) => format!("{web_base}/-/blob/{clean_sha}/{fp}#L{l}"),
                    None => format!("{web_base}/-/blob/{clean_sha}/{fp}"),
                },
                _ => format!("{web_base}/-/commit/{clean_sha}"),
            };
        }
        if lower.contains("bitbucket.org") {
            return match file_path {
                Some(fp) if !fp.is_empty() => match line {
                    Some(l) => format!("{web_base}/src/{clean_sha}/{fp}#lines-{l}"),
                    None => format!("{web_base}/src/{clean_sha}/{fp}"),
                },
                _ => format!("{web_base}/commits/{clean_sha}"),
            };
        }
        if lower.contains("dev.azure.com") || lower.contains("visualstudio.com") {
            return match file_path {
                Some(fp) if !fp.is_empty() => {
                    format!("{web_base}?version=GC{clean_sha}&path=/{fp}")
                }
                _ => format!("{web_base}/commit/{clean_sha}"),
            };
        }
        // GitHub, Codeberg, Gitea, Forgejo, generic HTTPS Git
        return match file_path {
            Some(fp) if !fp.is_empty() => match line {
                Some(l) => format!("{web_base}/blob/{clean_sha}/{fp}#L{l}"),
                None => format!("{web_base}/blob/{clean_sha}/{fp}"),
            },
            _ => format!("{web_base}/commit/{clean_sha}"),
        };
    }

    match (file_path, line) {
        (Some(fp), Some(l)) if !fp.is_empty() => format!("clevergit://commit/{clean_sha}/{fp}#L{l}"),
        (Some(fp), None) if !fp.is_empty() => format!("clevergit://commit/{clean_sha}/{fp}"),
        _ => format!("clevergit://commit/{clean_sha}"),
    }
}

fn remote_url_to_web_base(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    let normalized = if let Some(rest) = trimmed.strip_prefix("git@") {
        let (host, path) = rest.split_once(':')?;
        format!("https://{host}/{}", path.trim_start_matches('/'))
    } else if let Some(rest) = trimmed.strip_prefix("ssh://") {
        let rest = rest.split_once('@').map(|(_, r)| r).unwrap_or(rest);
        format!("https://{rest}")
    } else if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        // Strip embedded credentials `https://user:pass@host/...`
        if let Some((scheme, after)) = trimmed.split_once("://") {
            let clean_after = match after.split_once('@') {
                Some((creds, rest)) if !creds.contains('/') => rest,
                _ => after,
            };
            format!("{scheme}://{clean_after}")
        } else {
            trimmed.to_string()
        }
    } else {
        return None;
    };
    Some(
        normalized
            .strip_suffix(".git")
            .unwrap_or(&normalized)
            .trim_end_matches('/')
            .to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_issue_links_and_git_config_parse() {
        let cfg_text = "bugtraq.url https://jira.acme.local/browse/%BUGID%\nbugtraq.logregex ([A-Z]+-\\d+)\n";
        let rules = parse_bugtraq_git_config(cfg_text);
        assert_eq!(rules.len(), 1);
        let links = extract_issue_links("Fix crash in ABC-123 and PROJ-456", &rules);
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].issue_id, "ABC-123");
        assert_eq!(links[0].url, "https://jira.acme.local/browse/ABC-123");
        assert_eq!(links[1].issue_id, "PROJ-456");
    }

    #[test]
    fn test_spell_checker_detects_typos_and_skips_code() {
        let checker = CommitSpellChecker::from_config(&SpellCheckConfig::default());
        let issues = checker.check_text("Fix comit mesage for `my_var_xyz` in src/main.rs");
        let bad_words: Vec<&str> = issues.iter().map(|m| m.word.as_str()).collect();
        assert!(bad_words.contains(&"comit"));
        assert!(bad_words.contains(&"mesage"));
        assert!(!bad_words.contains(&"my_var_xyz"));
        assert!(issues[0].suggestions.iter().any(|s| s == "commit"));
    }

    #[test]
    fn test_smart_links_across_providers() {
        assert_eq!(
            build_smart_link(Some("git@github.com:org/repo.git"), "abc1234", Some("src/lib.rs"), Some(42)),
            "https://github.com/org/repo/blob/abc1234/src/lib.rs#L42"
        );
        assert_eq!(
            build_smart_link(Some("https://gitlab.com/team/app.git"), "deadbeef", None, None),
            "https://gitlab.com/team/app/-/commit/deadbeef"
        );
        assert_eq!(
            build_smart_link(None, "1234567", None, None),
            "clevergit://commit/1234567"
        );
    }

    #[test]
    fn test_render_ai_prompt_template() {
        let rendered = render_ai_prompt_template(
            "Branch {{ branch }} changed {{file}}:\n{{diff}}",
            "feat/login",
            "+let x = 1;",
            "abc123",
            "auth.rs",
            "",
        );
        assert_eq!(rendered, "Branch feat/login changed auth.rs:\n+let x = 1;");
    }
}
