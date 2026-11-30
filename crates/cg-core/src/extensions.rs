use std::collections::HashSet;
use std::path::Path;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::i18n::AppLanguage;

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

/// Render an Ask-AI template by interpolating `{{ branch }}`, `{{ diff }}`, `{{ commit }}`, `{{ file }}`, `{{ staged }}`
/// in a single left-to-right pass so literal `{{...}}` tokens inside replacement values (e.g. a diff) are never re-expanded.
pub fn render_ai_prompt_template(
    template: &str,
    branch: &str,
    diff: &str,
    commit: &str,
    file: &str,
    staged: &str,
) -> String {
    let mut out = String::with_capacity(template.len() + diff.len());
    let mut rest = template;
    while let Some(open_idx) = rest.find("{{") {
        out.push_str(&rest[..open_idx]);
        let after_open = &rest[open_idx + 2..];
        if let Some(close_idx) = after_open.find("}}") {
            let token_inner = &after_open[..close_idx];
            if let Some(nested_open) = token_inner.find("{{") {
                out.push_str("{{");
                out.push_str(&token_inner[..nested_open]);
                rest = &after_open[nested_open..];
                continue;
            }
            let replacement = match token_inner.trim() {
                "branch" => Some(branch),
                "diff" => Some(diff),
                "commit" => Some(commit),
                "file" => Some(file),
                "staged" => Some(staged),
                _ => None,
            };
            if let Some(val) = replacement {
                out.push_str(val);
            } else {
                out.push_str("{{");
                out.push_str(token_inner);
                out.push_str("}}");
            }
            rest = &after_open[close_idx + 2..];
        } else {
            out.push_str(&rest[open_idx..]);
            rest = "";
            break;
        }
    }
    out.push_str(rest);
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

/// Language selection mode for commit message spell checking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SpellCheckLanguageMode {
    /// Automatically match the active CleverGit GUI language (default).
    #[default]
    FollowGui,
    /// Disable spell checking regardless of GUI language.
    Disabled,
    /// Force spell checking in a specific language.
    Specific(AppLanguage),
}

impl SpellCheckLanguageMode {
    pub fn all() -> &'static [Self] {
        &[
            Self::FollowGui,
            Self::Disabled,
            Self::Specific(AppLanguage::English),
            Self::Specific(AppLanguage::Italian),
            Self::Specific(AppLanguage::Spanish),
            Self::Specific(AppLanguage::French),
            Self::Specific(AppLanguage::German),
            Self::Specific(AppLanguage::Japanese),
        ]
    }

    /// Resolve the target spell-check language given the active GUI language.
    /// Returns `None` when explicitly `Disabled`.
    pub fn resolve(&self, gui_lang: AppLanguage) -> Option<AppLanguage> {
        match self {
            Self::FollowGui => Some(gui_lang),
            Self::Disabled => None,
            Self::Specific(lang) => Some(*lang),
        }
    }
}

/// Spell checker configuration for commit messages (built-in multi-language/dev dictionary + optional Hunspell `.dic`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpellCheckConfig {
    #[serde(default = "default_true_ext")]
    pub enabled: bool,
    #[serde(default)]
    pub language_mode: SpellCheckLanguageMode,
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
            language_mode: SpellCheckLanguageMode::FollowGui,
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

/// Lightweight commit-message spell checker supporting built-in multi-language vocabulary + Hunspell `.dic` files.
#[derive(Debug, Clone)]
pub struct CommitSpellChecker {
    words: HashSet<String>,
    language: Option<AppLanguage>,
    active: bool,
    auto_disabled_for_language: bool,
}

const BUILTIN_COMMON_DEV_WORDS: &str = "\
feat fix chore docs refactor perf ci build wip revert merge fixup squash style test tests \
git github gitlab gitlab-ci gitea codeberg bitbucket gerrit bugtraq branch branches commit \
commits committed committing amend amended checkout cherry clone cloned diff diffs fetch \
fetched head hook hooks hunk hunks index init lfs log main mainline master merged merges \
origin patch patches pull pulled push pushed pushable prune rebase rebased ref refs reflog \
remote remotes repo repos repository reset rev reword sha oid stage staged staging stash \
stashed stashes submodule submodules sync tag tags trunk unstage unstaged untracked upstream \
worktree worktrees bisect blame conflict conflicts sparse monorepo stacked stack pickaxe \
cherrypick api app apps arg args async auth auto backend binary bug bugs builds cache \
cached cli cmd code config core css dag data database debug default defaults deps dev dir \
dock doc dom e2e env error errors file files fixme font fonts frontend func graph gui hash \
hex html http https i18n l10n a11y icon icons id ide info input java jira json jwt key \
keyboard keyring keys label layout lib lint linux llm login macos markdown max meta metadata \
min modal oauth ollama open openai anthropic mistral agy os output param params parse parsed \
parser plugin popover popup port pref prefix prefs prev prompt prompts pr prs mr mrs query \
readme regex render req res rust cargo clippy sdk server setup shell slash sql ssh ssl tls \
tab tabs theme todo toggle token tokens toml toolbar tooltip ts tsx js jsx py tui ui unix \
uri url urls utf util utils ux var vars ver view webhook widget widgets win windows wsl xml \
yaml";

const BUILTIN_WORDS_EN: &str = "\
a about above across add added adding addition adjust adjusted after again against all allow \
allowed allows already also always am among an and another any anyone anything anywhere \
applied apply are around as ask asked asking at avoid back badge banner base based basic \
batch be because been before begin behavior better between big block blocks both bottom box \
bring brings broken bundle button by call called calling can cancel cannot case cases catch \
cause center change changed changes check checked checker checks clean cleanup clear click \
client close closed closer closing coding color colors column columns command commands \
comment comments compare complete completed completely component components configure \
configured confirm connect connected connection console const constant container contains \
content context continue control copy copied correct count crash crashed create created \
creation current currently custom cut dark date day days default delete deleted deletion \
detail details detect detected did directory dirty disable disabled discard display \
displayed do docs documentation does doing done down drag drop duplicate each earlier early \
edit editor either else empty enable enabled end ending engine ensure entries entry equal \
even event events every exact example except exclude execute exist existing exit expand \
explain export extend extended external extra fail failed failing failure fallback fast \
faster feature features few filter filters final finally find finding finish finished first \
fixed fixes flag flags flow focus folder font fonts force forced form format formatting \
forward found frame from full fully function functions fuzzy general generate generated get \
gets getting give given go goes going good great grid group groups guard guide guides had \
handle handled handler handling hard has have having header height help helpful here hide \
highlight highlighter history host hosting hotfix hover how idea if ignore ignored image \
images immediately implement implemented import important improve improved improvement in \
include included including inline inner input inside inspect inspector install installed \
instance instead integration interactive interface into invalid is issue issues it item items \
its itself job jobs join journal just keep keeping kept kind know known label labels lane \
lanes lang language languages large larger last late later latest launch lazy lead leading \
left legacy length less let letter level library light like likely line lines link linked \
links list listed listen live load loaded loading local lock locked logic long longer look \
looking loop lost low lower made make makes making manage manager many map mapping mark \
marker markers match matcher matching may maybe mean means meanwhile memory menu message \
messages method methods might minified minimum minor minus missing mixed mode model models \
modify modified module modules more most move moved moving much multi multiple must name \
named names native nav navigate navigation near need needed needs neither never new newer \
newest next nice no node nodes non none nor normal normalize not note notes nothing notice \
notify now null number numbers object objects obtain of off offset old older on once one \
only open opened opening operate operation option options or order ordered original other \
others otherwise our ours out outer output over overall overlap override overview own owner \
page pane panes panel panels parent parents part partial pass passed passing path paths \
pattern patterns per performance perhaps persist persisted perspective pick pill pipeline \
place plain plan please plus point points pop position possible post power prefer \
preferences preserve pretty preview previous primary print priority private problem problems \
process profile project projects proper properly protect provide provided provider providers \
public publish published purpose put puts quick quickly quiet quite rail raise range rate \
rather raw read ready real really reason rebuild recent recently record records red redo \
reduce reduced refactor refactored region regular reject related relation release released \
reload rely remain remaining remember remove removed rename renamed render renderer reorder \
repair replace replaced reply report request requested require required requirement resize \
resolve resolved resolver resource resources response restore restored result results \
retain retry return returned reuse reveal reverse revert reverted review reviewer reviewers \
ribbon right root rotate rough round route row rows rule rules run running safe safeguard \
safely safety same save saved saving scale scan scenario scene schema scope screen scroll \
search searching second section security see seeing seek select selected selection self send \
sender sense separate sequence series serious serve service session set setting settings \
several share shared short shortcut shortcuts should show showing shown side sign signed \
signing similar simple simply since single size skip skipped slice slow small smaller smart \
snapshot snippet soft solid solution solve solver some someone something sometimes soon sort \
sorted source space spaces span special specific split stable standard start started starting \
state static status stay step steps still stop stopped storage store stored strategy stream \
strict string strings strip strong struct structure study style sub subject submit submitted \
subview success successful such suggest suggestion summary support supported suppose sure \
surface swap switch symbol syntax system table tables take taken taking target task tasks \
team teamcity template templates temporary text than thank that the their theirs them then \
there these they thin thing things think this those though thought thread threads three \
through throw tile tiles time timeline timeout title to today together too tool toolbar \
tools top total touch toward track tracked tracking trailing transfer transform transition \
tree trigger trim true trimmed try trying turn turned twice two type types typical unable \
uncheck under undo unified unique unit unknown unless unlike unlock unpushed until up \
update updated upgrade upload upon upper upward url use used useful user using usual \
usually valid validate validation value values variable version versions vertical via view \
views virtual visible visual want wanted warn warning watch watcher way ways we web week \
well were what whatever when where whether which while white whitespace who whole whom \
whose why wide width will window windows with within without wizard word words work \
working workflow workflows works workspace wrap write writing written wrong wrote yes yet \
you your yours zero";

const BUILTIN_WORDS_IT: &str = "\
a ad aggiungi aggiunto aggiornamento aggiornato aggiorna aggiornare al agli ai alla alle allo \
allinea allineare alto alta anche ancora annulla annullare anteprima aperto apri aprire \
attiva attivare attivo autore autori avanti avvia avviare azione azioni barra bassa basso \
bene blocco blocca bloccare bottone bottoni buon buona buono cambio cambia cambiare campo \
campi cancella cancellare carico carica caricare caricamento cartella cartelle caso casi \
cerca cercare che chi chiaro chiara chiave chiavi chiudi chiudere chiuso ci clic codice \
collega collegare collegamento collegamenti colonna colonne colore colori comandi comando \
come commenti commento completa completare completo con condividi condividere confermare \
conferma configura configurare configurazione conflitti conflitto confronta confronto \
connessione connetti connettere contesto continua continuare controllo controlla copia \
copiare correggi correggere corretto correzione cosa crea creare creato creazione cronologia \
cui da dagli dai dal dalla dalle dallo dati dato dentro deve devono di diff differenze \
differenza disabilita disabilitare disattiva disattivare documentazione documenti documento \
dopo dove dov due ecc elenco elimina eliminare era erano errore errori esegui eseguire \
esempi esempio esporta esportare essere esterna esterno estrai estrarre fa fare fatto filtra \
filtrare filtro filtri finestra finestre fino firma firmare firmato flussi flusso fonte fonti \
forza forzare fra funzione funzioni gestisci gestire gestione gestore già gli grafo grande \
grazie gruppi gruppo guida hanno icone ieri ignora ignorare il immagine immagini importa \
importare imposta impostare impostazioni in incolla indice indici indirizzo indietro \
inizializza inizializzare inizio inserisci inserire insieme integra integrare integrazione \
interfaccia interna interno invece invia inviare io istruzione istruzioni la larghezza \
lavoro le leggi leggere lettura li linea linee lingua lingue lista liste lo locali locale \
logica loro lunghezza ma mai male manuale mappa me meno mentre menu messaggi messaggio \
metodi metodo migliora migliorare miglioramento mio modalità modifica modificare modificato \
modifiche moduli modulo molto mostra mostrare muovi muovere nascondi nascondere navigazione \
ne negli nei nel nella nelle nello niente no noi nomi nome non nostro nota note notifica \
nulla nuova nuove nuovi nuovo o oggetto oggetti ogni oltre opzione opzioni ora ordina \
ordinare ordine origine pagina pagine pannelli pannello parametri parametro parte parti \
passaggio per perché però persisti persistere personalizza piani piano più poco poi \
posizione preferenza preferenze prepara preparare precedente principali principale problemi \
problema procedura processo progetti progetto proprio prova provare prove pulisci pulire \
pulizia può quadro quale quali quando quanto quasi quell quella quelle quelli quello quest \
questa queste questi questo qui quindi rami ramo rapida rapido recupera recuperare recupero \
registra registrare regola regole relativa relativo remota remoti remoto remote ricarica \
ricaricare ricerca ricevi ricevere riduci ridurre riferimento riferimenti riga righe rimosso \
rimuovi rimuovere rinomina rinominare riordina riordinare ripara riparare ripristina \
ripristinare risolto risolvi risolvere risoluzione risorsa risorse risposta risposte \
risultati risultato ritorna ritornare salva salvato salvare salvataggio scarica scaricare \
scelta schermo schermata scorrimento scrivi scrivere scura scuro se seleziona selezionare \
selezionato selezione selettore sempre semplifica semplificare senza sezione sezioni si \
sicurezza sicuro singola singolo sistema sistemi sono sopra sorgente sorgenti sostituito \
sostituisci sotto spazi spazio spiega spiegare spiegazione sposta spostare stampa stampare \
stato stata stati state stessa stesso stili stile stringa stringhe strumento strumenti \
struttura strutture su sugli sui sul sulla sulle sullo sua sue suoi suo supporta \
supportare supporto sviluppo tabella tabelle tanto tasti tasto tema temi tempo testi testo \
ti tipi tipo titoli titolo tra traduci tradurre traduzione tre troppo trova trovare tutta \
tutte tutti tutto ultima ultimo un una uno usa usare utente utenti utilizza utilizzo valida \
validare valore valori variabili variabile vecchia vecchio vedi vedere verifica verificare \
versione versioni verso vista visualizza visualizzare vi volta voi vostro vuota vuoto è";

const BUILTIN_WORDS_ES: &str = "\
a abrir acción acciones activar actual actualizar actualización agregar agregado ahora ajustar \
ajuste algo alguna algunas alguno algunos alinear almacenar alta alto aunque autor autores añadir \
añadido antes aplicar archivo archivos arreglar arreglo asunto atrás ayuda baja bajo barra \
barras base bases bien bloquear bloqueo borrar botón botones buscar búsqueda cada cadena \
cadenas caja cambiar cambio cambios campo campos cancelar capa capas carga cargar carpeta \
carpetas caso casos cerrar clave claves código códigos color colores columna columnas comando \
comandos combinar comentario comentarios como cómo comparar compartir completa completar \
completo comprobar con conectar conexión configuración configurar confirmar conflicto \
conflictos conjunto consejo consulta consultar contexto continuar contraseña control copia \
copiar correcta correcto corrección corregir cortar creación crear cuando cuándo cuenta \
cuentas cuerpo curso dar dato datos debe deber debido decir defecto dejar del dentro desde \
desactivar deshacer después detalle detalles devolver diferencia diferencias dirección \
directorio directorios diseño disponible documentación documento donde dónde dos durante \
ejemplo ejemplos ejecutar elemento elementos eliminar ella ellas ello ellos empezar encontrar \
enlace enlaces entorno entrada entradas entre enviar envío equipo error errores escala \
escribir ese esa eso esos esas espacio espacios esperar establecer estado estados estar este \
esta esto estos estas estilo estilos etiqueta etiquetas evento eventos evitar exacto excepción \
existe existir exportar externa externo extra extraer fallar fallo fallos favorito fecha \
fechas fichero ficheros fila filas filtrar filtro filtros final firma firmar flujo fondo \
forma formato fuente fuentes fuera fuerza función funciones fusionar fusión generar gestión \
gestor gráfico grupo grupos guardar guía haber hacer hacia hasta hay herramienta herramientas \
historial hora icono iconos idioma idiomas ignorar igual imagen imágenes importar imprimir \
incluir índice índices iniciar inicializar inicio inmediato insertar instalar integración \
integrar intentar interfaz interna interno inválido ir izquierda derecha junto la las lado \
largo le lectura leer lenguaje lento letra libre limpiar limpieza línea líneas lista listas \
listo llamada llamar llave local locales lógica los luego lugar manejar manejo mantener \
manual mapa marca marcar marco más mayor mediante mejor mejora mejorar menor menos mensaje \
mensajes menú mes meter método métodos mientras misma mismo modo modos modificación \
modificar módulo módulos mostrar motivo mover mucho muy nada navegar navegación necesario \
negro ningún ninguna ninguno nivel nombre nombres normal nota notas notificar nueva nuevas \
nuevo nuevos número números nunca objeto objetos obtener ocultar opción opciones orden \
ordenar origen oscura oscuro otra otras otro otros página páginas palabra palabras panel \
paneles pantalla para parámetro parámetros parecer parte partes pasar paso pasos pegar \
pequeño perder perfil permitir pero persistir pestaña pestañas plan poco poder poner por \
porque posición posible precio preciso preferencia preferencias pregunta preparar previa \
previo primera primero principal principales privado probar problema problemas proceso \
procesos programa proyecto proyectos prueba pruebas publicar público puede pueden punto \
puntos que qué quedar querer quien quién quitar rama ramas rango rápida rápido razón real \
recargar recibir reciente recoger recordar recuperar recurso recursos red reducir reemplazar \
referencia registrar registro regla reglas rehacer relación remota remotas remoto remotos \
renombrar reparar repetir repositorio repositorios resolución resolver respaldo responder \
respuesta restaurar resto resultado resultados resumen retirar retraso revisar revisión \
ruta rutas saber sacar salida salir saltar salvo sección secciones seguir según segundo \
seguridad seguro selección seleccionar selector sencillo señal separar ser servicio sesión \
siempre siguiente simple sin sino sistema sistemas sitio sobre solamente solo sólo solución \
solucionar soportar soporte subir suceso suelo superar superior sus sustituir tabla tablas \
también tamaño tampoco tanto tarde tarea tareas tecla teclado tema temas temporal tener \
terminar texto textos tiempo tiene tienen tipo tipos título títulos tocar toda todas todo \
todos tomar trabajar trabajo traducción traducir traer tras tratar tres última último un una \
unas uno unos única único unir usar uso usuario usuarios útil validar válida válido valor \
valores vamos varios varias variable variables veces ventana ventanas ver verdad verificar \
versión versiones vez vía vieja viejo vista vistas volver vuelta y zona";

const BUILTIN_WORDS_FR: &str = "\
à abord accéder accès action actions activer actuel actuelle adapter affichage afficher afin \
aide aider ainsi ajout ajouter ajouté aligner aller alors améliorer amélioration ancien \
ancienne annuler aperçu apparaître appel appeler appliquer après arbre archive arrêt arrêter \
arrière article aspect assez assister associer assurer atelier attendre attente au aucun \
aucune aujourd'hui auprès aussi autant auteur auteurs autoriser autour autre autres aux \
avant avec avoir axe barre bas base baser besoin bien bientôt bloc bloquer bon bonne bord \
bouton boutons branche branches bref bureau but cacher cadre calcul calculer car caractère \
carte cas cause ce ceci cela celle celles celui centre cependant certain certaine ces cet \
cette chaîne chaînes changement changer champ champs chaque charge chargement charger chemin \
chemins chercher chez choisir choix chose cible clair claire clavier clé clés code coller \
colonne colonnes combien commande commandes comme commencer comment commentaire commentaires \
comparer complet complète compléter comprendre compte concerner condition configuration \
configurer confirmer conflit conflits connecter connexion conserver console constante \
construire contenu contexte continuer contre contrôle contrôler copie copier correction \
corriger corrigé côté couleur couleurs couper courant cours court courte création créer \
critère dans date dates de début décaler déclencher décor découvrir défaut définir déjà \
délai demande demander démarrer dépôt dépôts depuis dernier dernière derrière dès désactiver \
descendre description dessous dessus détail détails devant devenir devoir dialogue différence \
différences différent direct direction distance distant distante disponible divers doit donc \
donnée données donner dont dossier dossiers double doublon droit droite durée échec échouer \
écran écrire éditeur édition effectuer effet également élément éléments elle elles empêcher \
emploi en encore endroit enfin enlever enregistrement enregistrer ensemble ensuite entier \
entière entre entrée entrer environnement envoi envoyer épurer équipe erreur erreurs espace \
espaces essai essayer est étant étape étapes état états étiquette étiquettes être événement \
éviter exact exacte exemple exemples exécuter existe existant exister explication expliquer \
exporter externe extraire face facile façon faire fait faite falloir fausse faux fenêtre \
fenêtres fermeture fermer feuille fichier fichiers fil filtre filtres filtrer fin final \
finale finir fixe flux fois fonction fonctionner fonctions fond forcer format forme fort \
fournir frais fusion fusionner garder gauche général générer gérer gestion gestionnaire \
glisser grand grande graphe grille groupe groupes guide haut heure historique hors icône \
icônes ici idée ignorer image images importer imprimer inclure index indice indiquer info \
initial initialiser insérer installer instant intégration intégrer interface interne \
invalide inverser jamais jeton jetons jeu joindre jour journal journaux jusque juste lancer \
langue langues largeur hauteur lecture léger légère le les lettre leur leurs lever libre \
lien liens lier lieu ligne lignes limite limiter lire liste listes local locale locaux \
logique loin long longue longueur lors lorsque lourd lui maintenant maintenir mais mal \
malgré manuel manuelle marche marque marquer masquer matériel mauvais meilleur même mêmes \
mémoire menu menus message messages mesure méthode méthodes mettre mieux milieu mince mineur \
minute mise mode modes modèle modification modifier module modules moins mois moment monde \
monter montrer mot mots moteur motif moyen multiple natif native navigation naviguer \
nécessaire nettoyage nettoyer neuf niveau noir nom nombre nombreux nommer non norme note \
notes notifier notre nôtre nouveau nouveaux nouvelle nouvelles nul nulle numéro objet \
objets obtenir occasion octets offrir onglet onglets option options ordre ordonner origine \
outil outils ouvert ouverte ouvrir ouverture page pages panneau panneaux paquet par \
paramètre paramètres parcours pareil parent parents parfois parler part partager partie \
partir partout pas passe passer pause pendant penser perdre père permettre persister \
personnaliser petit petite peu peut peuvent phase pièce pile place placer plage plan plein \
pleine plupart plus plusieurs plutôt point points police portée porter poser position \
possible poste pour pourquoi pouvoir précédent précédente précis préférence préférences \
premier première prendre préparer près présent presque prêt prête prévoir principal \
principale principaux priorité prise privé problème problèmes prochain proche produire \
produit profil projet projets propre protéger prouver provenir puis puisque purger quand \
quant quasi quel quelle quelles quels quelque quelques question qui quitter quoi racine \
rafraîchir raison rallonger ramener rang rapide rappeler rapport rare recharger recherche \
rechercher récemment récent récente recevoir reculer récupérer redémarrer réduire réel \
refaire référence refuser règle règles régler régulier relier remplir remplacer rencontrer \
rendre renommer renvoyer réparer répéter répertoire répondre réponse reprendre requête \
réseau réserver résolu résolution résoudre ressource restaurer reste rester résultat \
résultats résumé résumer rétablir retard retenir retirer retour retourner retrouver réussir \
revenir revoir rien rôle rouge route ruban sans sauf sauter sauvegarde sauvegarder sauver \
savoir scinder séance section sections sécurité sélectionner sélection selon semaine sembler \
sens séparer série serrer service servir session seul seule seulement siècle sien signal \
signature signe signer simple simplement simplifier sinon site situation soit sombre \
sommaire somme son sont sorte sortie sortir souci soudain souhaiter source sources sous \
souvent spécial stable statut stocker structure style styles subir succès suffire suite \
suivant suivante suivre sujet supplémentaire supporter support suppression supprimer sur sûr \
surcharge surface surveiller symbole système table tableau tâche tâches taille tandis tant \
tard taux tel telle témoin temps tendre tenir tenter terme terminer test tester tête texte \
textes thème tiers tirer titre titres toile tolérer tomber ton tôt touche toucher toujours \
tour tourner tout tous toute toutes trace tracer traduction traduire trait traitement \
traiter trame transmettre travail travailler travers très tri trier trop trouver type types \
ultime un une unique unir unité usage user utile utiliser utilisateur utilisateurs valable \
valide valider valeur valeurs valoir variable variables varier vérification vérifier \
véritable verrou verrouiller vers version versions vert vertical vide vider vie vieille \
vieux vitesse vite vivre voici voie voilà voir voisin voix volonté votre vôtre vouloir \
vous vrai vraie vraiment vue vues zone";

const BUILTIN_WORDS_DE: &str = "\
abbrechen abbruch aber ablauf ablegen abschnitt abstand achtung aktualisieren \
aktualisierung aktuell aktuelle aktiv aktivieren akzeptieren alle allein allem allen aller \
alles allgemein als alt alte ältere alternativ anbieten ändern änderung änderungen anders \
anfang anfangen anforderung anfrage angabe angaben angeben angezeigt anhang anklicken \
anlegen anleitung anmelden anmeldung anpassen anpassung ansicht ansichten anstatt antwort \
antworten anwendung anzahl anzeige anzeigen arbeit arbeiten archiv art auch auf aufgabe \
aufgaben auflösen aufräumen aufruf aufrufen aufwand aus ausblenden ausdruck ausführen \
ausführung ausgabe ausgang ausgeführt ausgewählt ausnahme ausrichten ausschalten \
ausschließen außen äußere auswahl auswählen auswirkung automatisch autor autoren bald \
balken basis bauen beachten bearbeiten bearbeitung bedarf bedeutung bedienen bedingung \
beenden befehl befehle beginn beginnen begrenzen behalten behandeln behandlung beheben \
behebung behoben bei beide beim beispiel beispiele beitrag bekannt belastung beliebig \
bemerken benachrichtigung benennen benötigen benutzer beobachten berechnen bereich \
bereiche bereinigen bereinigung bereit bereits bericht berichten berücksichtigen \
beschäftigt beschleunigen beschreiben beschreibung besser bestätigen bestehen bestimmen \
bestimmt besuch betrachten betreff betrieb bevor bewegen bezeichnung beziehung bezug bild \
bilder bildschirm binden bis bisher bitte blatt bleiben block blockieren brauchen breit \
breite bringen buchstabe bündel chronik dabei dadurch dafür dagegen daher damals damit \
danach daneben dank dann daran darauf daraus darf darin darstellen darstellung darüber \
darum darunter dass datei dateien daten datenbank datum dauer dauern davon davor dazu \
deaktivieren decken definieren dein dem dementsprechend den denen denken denn der deren \
derselbe des deshalb dessen desto detail details deutlich deutsch dialog dicht dienen \
dienst dies diese dieselbe diesem diesen dieser dieses ding direkt dokument dokumentation \
doppelt dort drehen dringend dritte druck drucken dunkel dünn durch durchführen dürfen eben \
ebenfalls ebenso echt ecke editor effekt egal eher eigen eigene eigenschaft eigenschaften \
eigentlich ein einander einbinden eindeutig eine einem einen einer eines einfach einfügen \
eingabe eingaben eingang eingegeben eingerichtet eingeschaltet einheit einige einladen \
einmal einrichten einrichtung eins einsatz einschalten einschränken einstellen einstellung \
einstellungen eintrag einträge einzel einzeln einzelne element elemente empfangen ende \
enden endlich eng entdecken entfernen entfernt enthalten entlang entscheiden entscheidung \
entsprechen entsprechend entstehen entweder entwickeln entwicklung entwurf ereignis erfassen \
erforderlich erfordern erfolg erfolgen erfolgreich ergänzen ergänzung ergeben ergebnis \
ergebnisse erhalten erheben erhöhen erinnern erkennen erklären erklärung erlauben erledigen \
ermöglichen erneut erreichen ersatz erscheinen ersetzen erst erste erstellen erstellung \
erwarten erweitern erweiterung erzeugen etwa etwas extern externe fach fähig fall fällen \
falls falsch falsche farbe farben fassen fast fehler fehlerhaft fehlerbehandlung feld felder \
fenster fern ferne fertig fest festlegen finden fläche fließen fluss folge folgen folgend \
fordern form format formatieren formular fortsetzen frage fragen frei freigeben fremd früh \
früher fügen fühlen führen führung füllen funktion funktionen funktionieren für ganz gar \
geben gebiet gebrauch geduld geeignet gefahr gegen gegensatz gegenüber gehalt gehen gehören \
gelangen geld gelingen gelten gemäß gemeinsam genau generieren genug genügen gerade gerät \
gering gern gesamt geschlossen geschwindigkeit gesetz gesichert gespräch gestalten \
gestatten gestern getrennt gewählt gewährleisten gewinnen gewiss gewohnt gibt gilt glatt \
gleich gleiche gleichzeitig glied grafik grenze groß große größe grün grund grundlage \
gruppe gruppen gültig günstig gut gute haben haken halb halten haltung hand handeln \
handlung hängen hart häufig haupt heben heil heiß heißen helfen hell her heraus herstellen \
herunterladen heute hier hilfe hin hinauf hinaus hindern hinein hinter hinunter hinweis \
hinweise hinzufügen hoch höchst hoffen höhe holen hören hülle ideal idee identisch ihm ihn \
ihnen ihr ihre ihrem ihren ihrer ihres immer importieren indem inhalt inhalte \
initialisieren innen innerhalb insgesamt installieren instanz integrieren integration \
intern interne irrtum jahr jede jedem jeden jeder jedes jedoch jemals jemand jene jetzt \
jeweils kalt kampf kann kante kapitel karte kasten kaufen kaum kein keine keinem keinen \
keiner keines kennen kern kette klappen klar klären klasse klein kleine klicken klient knapp \
knopf knoten kombination kommen kommentar kommentare kompakt komponente konflikt konflikte \
konfigurieren konfiguration können konsole konstant kontakt konto kontrolle konzept kopf \
kopie kopieren körper korrekt korrektur korrigieren kosten kraft kreis kritisch kümmern \
kunde kunst kurz kürzen kürzlich laden ladung lage lager land lang länge länger langsam \
lassen last lauf laufen laufend laufzeit laut lauten leben leer leeren legen lehren leicht \
leise leiste leisten leistung leiten leiter leitung lernen lesen leser letzt letzte \
letzten leute licht lieb lieber liefern liegen linie linien links liste listen loch locker \
logik lohnen lokal lokale löschen lösen lösung lösungen luft lust machen macht mal man \
manch manche mangel mann manual marke markieren markierung maß masse material maximal \
mehr mehrere mehrfach mein meinen meist meistens melden meldung meldungen menge mensch \
menü merken merkmal messen methode methoden minder mindestens minimal mischen mit mitglied \
mitteilen mitteilung mittel mitten mittler modus mögen möglich möglichkeit monat morgen \
mühe müssen muster mut nach nachdem nachher nachricht nachrichten nächst nächste nacht \
nah nähe nahe name namen nämlich natürlich neben nehmen nein nennen nerv nett neu neue \
neuem neuen neuer neues neulich nicht nichts nie nieder niedrig niemals niemand noch norm \
normal not note notieren notiz notizen notwendig null nummer nun nur nutzen nutzer \
nützlich nutzung oben ober oberfläche obgleich objekt objekte obwohl oder offen offenbar \
öffentlich öffnen öffnung oft ohne ohr optik optimal option optionen ordnen ordner ordnung \
original ort paar packen paket pakete panel papier parameter partei passen passend \
passiert passwort pause person pfad pfade pfeil pflege pflegen pflicht phase plan planen \
platz plötzlich plus punkt punkte prüfen prüfung quelle quellen quer rahmen rand rang rasch \
rat raten raum raus reagieren real rechnen rechnung recht rechte rechts rechtschreibprüfung \
rechtschreibung rede reden redigieren regel regeln regelmäßig register registrieren reich \
reichen reihe rein reinigen reise reiter relevant reparatur reparieren rest retten \
richtung richtig riesig ring risiko roh rolle rollen rot rücken rückgängig rückkehr rufen \
ruhe ruhig rund runde sache sagen sammeln sammlung samt sanft satz sauber schade schaden \
schaffen schalten schalter schaltfläche scharf schätzen schauen schein scheinen scheitern \
schicht schicken schieben schief schiene schlecht schließen schließlich schlimm schloss \
schluss schlüssel schmal schnell schnitt schnittstelle schon schön schreiben schritt \
schritte schrift schuld schützen schwach schwarz schwer schwierig schwung sechs sehen \
sehr sein seine seinem seinen seiner seines seit seite seiten seither sekunde selber \
selbst selten seltsam senden senken setzen sich sicher sicherheit sichern sicherung sicht \
sichtbar sie sieben sieg siehe signal sind sinn sinnvoll situation sitz sitzen sitzung \
skala skript sobald soeben sofern sofort sogar solange solch solche sollen somit sondern \
sonst sorge sorgen sorte sortieren sortierung sowie sowohl spalt spalte spalten sparen \
spaß spät später speicher speichern speicherung speziell spiegel spiel spielen spitze \
sprache sprachen sprechen springen spruch sprung spur staat stabil stamm stand standard \
ständig stark start starten statt status stecken stehen steigen steigern steil stelle \
stellen stellung stern stets steuer steuern steuerung stift still stimme stimmen stopp \
stoppen stören stoßen strecke streichen streng strich strom struktur stück stufe stunde \
stütze stützen suche suchen suchlauf summe symbol symbole system systeme tabelle tabellen \
tag tage täglich taste tasten tastatur tat tätig tatsache tatsächlich tausch tauschen \
tausend technik technisch teil teile teilen teils teilung text texte thema themen theorie \
tief tiefe titel total tragen träger trauen treffen treiben trennen trennung treten treu \
tritt trocken trotz trotzdem tun tür über überall übergeben überhaupt überholen überlegen \
übernehmen überprüfen überraschen übersetzen übersetzung übersicht übertragen üblich \
übrig übrigens übung uhr umbau umbenennen umbruch umfang umfeld umgang umgeben umgebung \
umgehen umgekehrt umkreis umstand umstellen umwandeln umwelt unabhängig unbedingt und \
unfähig unfall ungefähr ungültig union unmittelbar unmöglich unruhig uns unser unsere \
unserem unseren unserer unseres unsicher unten unter unterbrechen unterdrücken untere \
unteren unterhalb unterhalten unterlage unternehmen unterrichten unterscheiden unterschied \
unterschrift unterstützen unterstützung untersuchen untersuchung unterwegs unwichtig \
unzufrieden ursache ursprung ursprünglich urteil verabschieden verändern veränderung \
verantwortlich verarbeiten verarbeitung verb verbessern verbesserung verbieten verbinden \
verbindung verbleiben verbrauchen verbreiten verbringen verdanken verdienen verdoppeln \
verdrängen verein vereinbaren vereinfachen vereinen verfahren verfallen verfassen \
verfehlen verfolgen verfügbar verfügen vergangen vergeben vergeblich vergehen vergessen \
vergleichen vergleich vergrößern verhalten verhältnis verhandeln verhindern verkauf \
verkaufen verkehr verkehren verkleinern verkünden verlangen verlängern verlassen verlauf \
verlaufen verlegen verleihen verletzen verlieren verlust vermeiden vermerken vermindern \
vermissen vermitteln vermögen vermuten vermutlich vernachlässigen vernehmen verneinen \
vernichten veröffentlichen verpassen verpflichten verraten verringern versagen \
versammeln versand versäumen verschaffen verschieben verschieden verschiedene \
verschlechtern verschließen verschwinden versehen versenden versetzen versichern \
version versionen versorgen verspäten versprechen verstand verständlich verständnis \
verstärken verstecken verstehen verstellen verstoßen versuch versuchen verteidigen \
verteilen vertiefen vertrag vertragen vertrauen vertreten verursachen verurteilen \
verwalten verwaltung verwandeln verwandt verwechseln verweigern verweilen verweisen \
verwenden verwendung verwerfen verwickeln verwirren verwundern verzeihen verzichten \
verzögern verzweifeln viel viele vielen vieles vielleicht vielmehr vier vierte viertel \
voll völlig vollständig vom von vor voran voraus vorbei vorbereiten vorder vordergrund \
vorgang vorgehen vorgeschlagen vorhaben vorhanden vorher vorig vorläufig vorliegen vorn \
vorne vornehmen vorschlag vorschlagen vorschrift vorsicht vorsichtig vorstellen \
vorstellung vorteil vorüber vorwärts vorwurf vorziehen wach wachen wachsen wahl wählen \
wahr während wahrheit wahrscheinlich wandeln wann ware wäre waren warm warnen warnung \
warnungen warten warum was waschen wechseln wecken weder weg wegen weich weichen weigern \
weil weile weise weisen weiß weit weiter weitere weiterhin welche welchem welchen \
welcher welches welle welt wenden wenig wenige weniger wenigstens wenn wer werden werfen \
werk werkzeug wert werte wesen wesentlich weshalb wessen wichtig wichtige widersprechen \
widerstand widmen wie wieder wiederholen wiederum wieso wieviel wille willkommen winken \
wir wird wirken wirklich wirkung wissen wissenschaft wo wobei woche wodurch wofür woher \
wohin wohl wollen womit wonach woran worauf woraus worden worin wort wörter worum worüber \
worunter wovon wovor wozu wunsch wünschen würde würden würdig wurzel zahl zahlen zählen \
zeichen zeichnen zeichnung zeigen zeile zeilen zeit zentral zentrum zerstören zeug ziehen \
ziel ziele zielen ziemlich ziffer zitat zögern zone zu zudem zuerst zufall zufällig \
zufrieden zug zugang zugänglich zugeben zugleich zukunft zuletzt zum zumal zumindest \
zunächst zunehmen zur zurecht zurück zurücksetzen zusammen zusammenfassen zusammenhang \
zusätzlich zustand zuständig zustehen zustimmen zutreffen zuverlässig zuvor zuweilen \
zuweisen zwar zweck zwei zweifel zweifeln zweig zweige zweite zwingen zwischen zwölf";

const ENGLISH_CONTRACTIONS: &[&str] = &[
    "don't", "doesn't", "didn't", "isn't", "aren't", "wasn't", "weren't", "won't", "wouldn't",
    "can't", "couldn't", "shouldn't", "haven't", "hasn't", "hadn't", "i'm", "i've", "i'll", "i'd",
    "he's", "she's", "it's", "that's", "there's", "here's", "what's", "who's", "let's", "we're",
    "you're", "they're", "we've", "you've", "they've", "we'll", "you'll", "they'll", "it'll",
    "we'd", "you'd", "they'd",
];

fn builtin_words_for_language(lang: AppLanguage) -> &'static str {
    match lang {
        AppLanguage::English => BUILTIN_WORDS_EN,
        AppLanguage::Italian => BUILTIN_WORDS_IT,
        AppLanguage::Spanish => BUILTIN_WORDS_ES,
        AppLanguage::French => BUILTIN_WORDS_FR,
        AppLanguage::German => BUILTIN_WORDS_DE,
        AppLanguage::Japanese => "",
    }
}

fn is_latin_alphabetic(c: char) -> bool {
    c.is_ascii_alphabetic()
        || matches!(
            c as u32,
            0x00C0..=0x00D6 | 0x00D8..=0x00F6 | 0x00F8..=0x024F | 0x1E00..=0x1EFF
        )
}

fn is_ascii_consonant(b: u8) -> bool {
    b.is_ascii_alphabetic() && !matches!(b.to_ascii_lowercase(), b'a' | b'e' | b'i' | b'o' | b'u')
}

impl CommitSpellChecker {
    pub fn from_config(cfg: &SpellCheckConfig) -> Self {
        Self::from_config_for_language(cfg, AppLanguage::English)
    }

    pub fn from_config_for_language(cfg: &SpellCheckConfig, gui_lang: AppLanguage) -> Self {
        if !cfg.enabled {
            return Self {
                words: HashSet::new(),
                language: None,
                active: false,
                auto_disabled_for_language: false,
            };
        }
        let Some(lang) = cfg.language_mode.resolve(gui_lang) else {
            return Self {
                words: HashSet::new(),
                language: None,
                active: false,
                auto_disabled_for_language: false,
            };
        };

        let mut custom_words = HashSet::new();
        let dic_path = cfg.custom_dic_path.trim();
        let custom_dic_loaded = if !dic_path.is_empty() {
            Self::load_hunspell_dic(Path::new(dic_path), &mut custom_words)
        } else {
            0
        };

        if lang == AppLanguage::Japanese && custom_dic_loaded == 0 {
            return Self {
                words: HashSet::new(),
                language: Some(AppLanguage::Japanese),
                active: false,
                auto_disabled_for_language: true,
            };
        }

        let mut words: HashSet<String> = BUILTIN_COMMON_DEV_WORDS
            .split_whitespace()
            .chain(builtin_words_for_language(lang).split_whitespace())
            .map(|w| w.to_lowercase())
            .collect();

        for w in &cfg.user_words {
            let clean = w.trim().to_lowercase();
            if !clean.is_empty() {
                words.insert(clean);
            }
        }
        words.extend(custom_words);

        Self {
            words,
            language: Some(lang),
            active: true,
            auto_disabled_for_language: false,
        }
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn is_auto_disabled_for_language(&self) -> bool {
        self.auto_disabled_for_language
    }

    pub fn effective_language(&self) -> Option<AppLanguage> {
        self.language
    }

    fn load_hunspell_dic(path: &Path, words: &mut HashSet<String>) -> usize {
        let Ok(content) = std::fs::read_to_string(path) else {
            return 0;
        };
        let mut inserted = 0usize;
        for (idx, line) in content.lines().enumerate() {
            let trimmed = if idx == 0 {
                line.trim().trim_start_matches('\u{FEFF}').trim()
            } else {
                line.trim()
            };
            if trimmed.is_empty() || (idx == 0 && trimmed.chars().all(|c| c.is_ascii_digit())) {
                continue;
            }
            let base = trimmed
                .split(['/', '\t', ' '])
                .next()
                .unwrap_or(trimmed)
                .trim();
            if !base.is_empty() && words.insert(base.to_lowercase()) {
                inserted += 1;
            }
        }
        inserted
    }

    /// Inspect commit message text and return misspelled words (skipping code spans, paths, SHAs, URLs, emails, trailers, and non-Latin text).
    pub fn check_text(&self, text: &str) -> Vec<MisspelledWord> {
        if !self.active {
            return Vec::new();
        }
        let mut out = Vec::new();
        let bytes = text.as_bytes();
        let mut i = 0usize;
        let mut in_backticks = false;

        while i < bytes.len() {
            if !in_backticks && (i == 0 || bytes[i - 1] == b'\n') {
                let line_rest = &text[i..];
                let trimmed_line = line_rest.trim_start_matches([' ', '\t']);
                let lower_prefix: String = trimmed_line.chars().take(20).collect::<String>().to_ascii_lowercase();
                if [
                    "co-authored-by:",
                    "signed-off-by:",
                    "reviewed-by:",
                    "acked-by:",
                    "tested-by:",
                    "reported-by:",
                    "suggested-by:",
                    "authored-by:",
                    "helped-by:",
                ]
                .iter()
                .any(|t| lower_prefix.starts_with(t))
                {
                    while i < bytes.len() && bytes[i] != b'\n' {
                        i += 1;
                    }
                    continue;
                }
            }
            if bytes[i] == b'`' {
                in_backticks = !in_backticks;
                i += 1;
                continue;
            }
            if in_backticks {
                i += 1;
                continue;
            }
            // Skip tokens that look like URLs
            let rest = &text[i..];
            if rest.starts_with("http://")
                || rest.starts_with("https://")
                || rest.starts_with("ssh://")
                || rest.starts_with("git://")
            {
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                continue;
            }
            let ch = rest.chars().next().unwrap();
            if ch.is_alphabetic() {
                let mut start = i;
                while i < bytes.len() {
                    let c = text[i..].chars().next().unwrap();
                    if c.is_alphabetic() || c == '\'' || c == '\u{2019}' {
                        i += c.len_utf8();
                    } else {
                        break;
                    }
                }
                let mut end = i;

                // Trim leading and trailing apostrophes while keeping valid UTF-8 byte boundaries
                while start < end {
                    let first = text[start..end].chars().next().unwrap();
                    if first == '\'' || first == '\u{2019}' {
                        start += first.len_utf8();
                    } else {
                        break;
                    }
                }
                while start < end {
                    let last = text[start..end].chars().next_back().unwrap();
                    if last == '\'' || last == '\u{2019}' {
                        end -= last.len_utf8();
                    } else {
                        break;
                    }
                }
                if start >= end {
                    continue;
                }

                // Skip identifiers/emails connected by `_`, `/`, `.`, `-`, `@`, or digits right before/after
                let prev_ident = start > 0
                    && matches!(
                        bytes[start - 1],
                        b'_' | b'/' | b'.' | b'-' | b'0'..=b'9' | b'@'
                    );
                let next_ident = end < bytes.len()
                    && matches!(bytes[end], b'_' | b'/' | b'.' | b'-' | b'0'..=b'9' | b'@');
                if prev_ident || next_ident {
                    continue;
                }

                let token = &text[start..end];
                if token.chars().count() < 3 {
                    continue;
                }
                // Skip tokens containing any non-Latin alphabetic character (e.g. Japanese, CJK, Cyrillic)
                if token
                    .chars()
                    .filter(|&c| c != '\'' && c != '\u{2019}')
                    .any(|c| !is_latin_alphabetic(c))
                {
                    continue;
                }
                // Skip ALL-CAPS acronyms (e.g. JIRA, HTTP, SQL) and camelCase identifiers
                if token
                    .chars()
                    .filter(|c| c.is_alphabetic())
                    .all(|c| c.is_uppercase())
                {
                    continue;
                }
                let has_internal_upper = token.chars().skip(1).any(|c| c.is_uppercase());
                if has_internal_upper {
                    continue;
                }
                let lower = token.to_lowercase().replace('\u{2019}', "'");
                if !self.is_known_word(&lower) {
                    let (final_start, final_word, final_lower) =
                        self.trim_elision_for_flag(text, start, end, &lower);
                    if final_word.chars().count() < 3 {
                        continue;
                    }
                    let suggestions = self.suggest(&final_lower, 3);
                    out.push(MisspelledWord {
                        word: final_word.to_string(),
                        start: final_start,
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

    fn trim_elision_for_flag<'a>(
        &self,
        text: &'a str,
        start: usize,
        end: usize,
        lower: &str,
    ) -> (usize, &'a str, String) {
        let elisions: &[&str] = match self.language {
            Some(AppLanguage::Italian) => &[
                "dell'", "nell'", "all'", "sull'", "dall'", "coll'", "quest'", "quell'", "anch'",
                "gliel'", "dov'", "com'", "l'", "d'", "un'", "c'", "s'", "n'", "m'", "t'", "v'",
            ],
            Some(AppLanguage::French) => &[
                "jusqu'", "lorsqu'", "puisqu'", "quelqu'", "presqu'", "qu'", "l'", "d'", "c'",
                "j'", "m'", "n'", "s'", "t'",
            ],
            _ => &[],
        };
        for prefix in elisions {
            if let Some(rem_lower) = lower.strip_prefix(prefix) {
                // Find the apostrophe in the original slice to advance `start` safely on UTF-8 boundaries
                if let Some(apos_idx) = text[start..end].find(['\'', '\u{2019}']) {
                    let apos_len = text[start + apos_idx..end].chars().next().unwrap().len_utf8();
                    let new_start = start + apos_idx + apos_len;
                    if new_start < end {
                        return (new_start, &text[new_start..end], rem_lower.to_string());
                    }
                }
            }
        }
        (start, &text[start..end], lower.to_string())
    }

    fn is_known_word(&self, lower: &str) -> bool {
        if self.is_known_stem(lower) {
            return true;
        }
        let lang = self.language.unwrap_or(AppLanguage::English);
        match lang {
            AppLanguage::English => {
                if let Some(stem) = lower.strip_suffix("'s").or_else(|| lower.strip_suffix("s'"))
                    && stem.chars().count() >= 2
                    && self.is_known_stem(stem)
                {
                    return true;
                }
                for prefix in ["un", "re", "non", "pre", "auto", "sub", "multi"] {
                    if let Some(rem) = lower.strip_prefix(prefix)
                        && rem.chars().count() >= 3
                        && self.is_known_stem(rem)
                    {
                        return true;
                    }
                }
                false
            }
            AppLanguage::Italian => {
                for elision in [
                    "dell'", "nell'", "all'", "sull'", "dall'", "coll'", "quest'", "quell'",
                    "anch'", "gliel'", "dov'", "com'", "l'", "d'", "un'", "c'", "s'", "n'", "m'",
                    "t'", "v'",
                ] {
                    if let Some(rem) = lower.strip_prefix(elision)
                        && (rem == "è" || self.is_known_stem(rem))
                    {
                        return true;
                    }
                }
                for prefix in ["ri", "dis", "pre", "auto", "de"] {
                    if let Some(rem) = lower.strip_prefix(prefix)
                        && rem.chars().count() >= 4
                        && self.is_known_stem(rem)
                    {
                        return true;
                    }
                }
                false
            }
            AppLanguage::Spanish => {
                for prefix in ["re", "des", "pre", "auto", "sub"] {
                    if let Some(rem) = lower.strip_prefix(prefix)
                        && rem.chars().count() >= 4
                        && self.is_known_stem(rem)
                    {
                        return true;
                    }
                }
                false
            }
            AppLanguage::French => {
                for elision in [
                    "jusqu'", "lorsqu'", "puisqu'", "quelqu'", "presqu'", "qu'", "l'", "d'", "c'",
                    "j'", "m'", "n'", "s'", "t'",
                ] {
                    if let Some(rem) = lower.strip_prefix(elision)
                        && (matches!(
                            rem,
                            "il" | "elle" | "on" | "un" | "une" | "est" | "y" | "a" | "ai" | "en"
                        ) || self.is_known_stem(rem))
                    {
                        return true;
                    }
                }
                for prefix in ["re", "ré", "dés", "dé", "pré", "auto", "sous"] {
                    if let Some(rem) = lower.strip_prefix(prefix)
                        && rem.chars().count() >= 4
                        && self.is_known_stem(rem)
                    {
                        return true;
                    }
                }
                false
            }
            AppLanguage::German => {
                for prefix in [
                    "zurück", "über", "unter", "ent", "ver", "zer", "auf", "aus", "ein", "mit",
                    "nach", "vor", "neu", "be", "er", "ab", "an", "ge", "um", "zu",
                ] {
                    if let Some(rem) = lower.strip_prefix(prefix)
                        && rem.chars().count() >= 4
                        && self.is_known_stem(rem)
                    {
                        return true;
                    }
                }
                if lower.chars().count() >= 8 {
                    for (idx, _) in lower.char_indices() {
                        let left = &lower[..idx];
                        let right = &lower[idx..];
                        if left.chars().count() < 3 || right.chars().count() < 3 {
                            continue;
                        }
                        if !self.is_known_stem(right) {
                            continue;
                        }
                        if self.is_known_stem(left) {
                            return true;
                        }
                        for link in ["es", "en", "s", "n"] {
                            if let Some(trimmed_left) = left.strip_suffix(link)
                                && trimmed_left.chars().count() >= 3
                                && self.is_known_stem(trimmed_left)
                            {
                                return true;
                            }
                        }
                    }
                }
                false
            }
            AppLanguage::Japanese => false,
        }
    }

    fn is_known_stem(&self, lower: &str) -> bool {
        if self.words.contains(lower) {
            return true;
        }
        let lang = self.language.unwrap_or(AppLanguage::English);
        match lang {
            AppLanguage::English => {
                if ENGLISH_CONTRACTIONS.contains(&lower) {
                    return true;
                }
                for suffix in [
                    "ings", "ing", "ied", "ies", "ier", "iest", "ed", "es", "s", "ly", "ers", "er",
                    "est", "ments", "ment", "ations", "ation", "tions", "tion", "ables", "able",
                    "ness", "less", "ful", "ity", "ized", "ised", "izing", "ising", "ize", "ise",
                ] {
                    if let Some(stem) = lower.strip_suffix(suffix)
                        && stem.chars().count() >= 3
                    {
                        if self.words.contains(stem) || self.words.contains(&format!("{stem}e")) {
                            return true;
                        }
                        if suffix.starts_with('i') && self.words.contains(&format!("{stem}y")) {
                            return true;
                        }
                        let sb = stem.as_bytes();
                        if sb.len() >= 4
                            && sb[sb.len() - 1] == sb[sb.len() - 2]
                            && is_ascii_consonant(sb[sb.len() - 1])
                            && self.words.contains(&stem[..stem.len() - 1])
                        {
                            return true;
                        }
                    }
                }
                false
            }
            AppLanguage::Italian => {
                for clitic in ["lo", "la", "li", "le", "ci", "vi", "ne", "si", "mi", "ti"] {
                    if let Some(stem) = lower.strip_suffix(clitic)
                        && stem.chars().count() >= 4
                    {
                        if stem.ends_with('r') && self.words.contains(&format!("{stem}e")) {
                            return true;
                        }
                        if self.words.contains(stem) {
                            return true;
                        }
                    }
                }
                for suffix in [
                    "zione", "zioni", "sione", "sioni", "mento", "menti", "isco", "isci", "isce",
                    "iscono", "avamo", "avano", "evano", "ivano", "iamo", "ando", "endo", "ato",
                    "ata", "ati", "ate", "uto", "uta", "uti", "ute", "ito", "ita", "iti", "ite",
                    "are", "ere", "ire", "ano", "ono", "che", "ghe", "chi", "ghi", "o", "a", "i",
                    "e",
                ] {
                    if let Some(stem) = lower.strip_suffix(suffix)
                        && stem.chars().count() >= 3
                    {
                        if self.words.contains(stem)
                            || self.words.contains(&format!("{stem}a"))
                            || self.words.contains(&format!("{stem}e"))
                            || self.words.contains(&format!("{stem}i"))
                            || self.words.contains(&format!("{stem}o"))
                            || self.words.contains(&format!("{stem}are"))
                            || self.words.contains(&format!("{stem}ere"))
                            || self.words.contains(&format!("{stem}ire"))
                        {
                            return true;
                        }
                        if matches!(suffix, "che" | "chi")
                            && (self.words.contains(&format!("{stem}ca"))
                                || self.words.contains(&format!("{stem}co")))
                        {
                            return true;
                        }
                        if matches!(suffix, "ghe" | "ghi")
                            && (self.words.contains(&format!("{stem}ga"))
                                || self.words.contains(&format!("{stem}go")))
                        {
                            return true;
                        }
                    }
                }
                false
            }
            AppLanguage::Spanish => {
                for enclitic in ["los", "las", "les", "nos", "lo", "la", "le", "se", "me", "te"] {
                    if let Some(stem) = lower.strip_suffix(enclitic)
                        && stem.chars().count() >= 4
                        && self.words.contains(stem)
                    {
                        return true;
                    }
                }
                for suffix in [
                    "aciones", "ación", "iendo", "amos", "emos", "imos", "ados", "adas", "idos",
                    "idas", "ando", "ado", "ada", "ido", "ida", "ces", "es", "os", "as", "an",
                    "en", "ar", "er", "ir", "s",
                ] {
                    if let Some(stem) = lower.strip_suffix(suffix)
                        && stem.chars().count() >= 3
                    {
                        if self.words.contains(stem)
                            || self.words.contains(&format!("{stem}a"))
                            || self.words.contains(&format!("{stem}e"))
                            || self.words.contains(&format!("{stem}o"))
                            || self.words.contains(&format!("{stem}ar"))
                            || self.words.contains(&format!("{stem}er"))
                            || self.words.contains(&format!("{stem}ir"))
                        {
                            return true;
                        }
                        if suffix == "ces" && self.words.contains(&format!("{stem}z")) {
                            return true;
                        }
                    }
                }
                false
            }
            AppLanguage::French => {
                for suffix in [
                    "issant", "issons", "issez", "issent", "eaux", "aux", "euses", "euse", "aient",
                    "ées", "és", "ée", "é", "ant", "ons", "ez", "ent", "ais", "ait", "er", "ir",
                    "re", "es", "it", "is", "s", "x",
                ] {
                    if let Some(stem) = lower.strip_suffix(suffix)
                        && stem.chars().count() >= 3
                    {
                        if self.words.contains(stem)
                            || self.words.contains(&format!("{stem}e"))
                            || self.words.contains(&format!("{stem}er"))
                            || self.words.contains(&format!("{stem}ir"))
                            || self.words.contains(&format!("{stem}re"))
                        {
                            return true;
                        }
                        if suffix == "aux" && self.words.contains(&format!("{stem}al")) {
                            return true;
                        }
                        if suffix == "eaux" && self.words.contains(&format!("{stem}eau")) {
                            return true;
                        }
                        if matches!(suffix, "euse" | "euses")
                            && self.words.contains(&format!("{stem}eur"))
                        {
                            return true;
                        }
                    }
                }
                false
            }
            AppLanguage::German => {
                for suffix in [
                    "ungen", "heiten", "keiten", "schaften", "enden", "ender", "endes", "ende",
                    "end", "ten", "est", "ung", "en", "em", "er", "es", "te", "et", "st", "e", "n",
                    "s", "t",
                ] {
                    if let Some(stem) = lower.strip_suffix(suffix)
                        && stem.chars().count() >= 3
                        && !(suffix == "n" && stem.ends_with('n'))
                        && (self.words.contains(stem)
                            || self.words.contains(&format!("{stem}e"))
                            || self.words.contains(&format!("{stem}n"))
                            || self.words.contains(&format!("{stem}en")))
                    {
                        return true;
                    }
                }
                false
            }
            AppLanguage::Japanese => false,
        }
    }

    fn suggest(&self, word: &str, max_results: usize) -> Vec<String> {
        let word_chars = word.chars().count();
        let mut scored: Vec<(usize, &String)> = self
            .words
            .iter()
            .filter(|cand| cand.chars().count().abs_diff(word_chars) <= 2)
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

    #[test]
    fn test_render_ai_prompt_template_single_pass_no_reexpansion() {
        let malicious_diff = "+let tpl = \"{{file}} {{ file }} {{commit}} {{ commit }} {{staged}} {{ staged }} {{branch}}\";";
        let rendered = render_ai_prompt_template(
            "Commit {{commit}} on {{ branch }} ({{ file }}, staged={{staged}}):\n{{diff}}\nUnknown={{unknown}}",
            "feat/{{diff}}",
            malicious_diff,
            "deadbeef",
            "src/extensions.rs",
            "yes",
        );
        assert_eq!(
            rendered,
            format!(
                "Commit deadbeef on feat/{{{{diff}}}} (src/extensions.rs, staged=yes):\n{malicious_diff}\nUnknown={{{{unknown}}}}"
            )
        );
    }

    #[test]
    fn test_spell_check_config_legacy_deserialization_defaults_to_follow_gui() {
        let cfg: SpellCheckConfig = serde_json::from_str("{}").expect("empty config parses");
        assert!(cfg.enabled);
        assert_eq!(cfg.language_mode, SpellCheckLanguageMode::FollowGui);
        assert_eq!(
            cfg.language_mode.resolve(AppLanguage::Italian),
            Some(AppLanguage::Italian)
        );
        assert_eq!(SpellCheckLanguageMode::Disabled.resolve(AppLanguage::English), None);
        assert_eq!(
            SpellCheckLanguageMode::Specific(AppLanguage::German).resolve(AppLanguage::English),
            Some(AppLanguage::German)
        );
    }

    #[test]
    fn test_spell_checker_language_mode_disabled_and_enabled_false_return_empty() {
        let mut cfg = SpellCheckConfig {
            enabled: false,
            ..Default::default()
        };
        let disabled_by_flag =
            CommitSpellChecker::from_config_for_language(&cfg, AppLanguage::English);
        assert!(!disabled_by_flag.is_active());
        assert!(!disabled_by_flag.is_auto_disabled_for_language());
        assert_eq!(disabled_by_flag.effective_language(), None);
        assert!(disabled_by_flag.check_text("comit mesage tpyo").is_empty());

        cfg.enabled = true;
        cfg.language_mode = SpellCheckLanguageMode::Disabled;
        let disabled_by_mode =
            CommitSpellChecker::from_config_for_language(&cfg, AppLanguage::Italian);
        assert!(!disabled_by_mode.is_active());
        assert!(disabled_by_mode.check_text("aggiornamnto erore").is_empty());
    }

    #[test]
    fn test_spell_checker_italian_phrases_elisions_and_typos() {
        let cfg = SpellCheckConfig::default();
        let checker = CommitSpellChecker::from_config_for_language(&cfg, AppLanguage::Italian);
        assert!(checker.is_active());
        assert_eq!(checker.effective_language(), Some(AppLanguage::Italian));

        let clean = checker.check_text(
            "Aggiorna la documentazione dell'utente e risolvi l'errore per i nuovi file; aggiornarlo c'è l’aggiornamento",
        );
        assert!(clean.is_empty(), "Unexpected Italian flags: {clean:?}");

        let typo = checker.check_text("Aggiorna la documentazone");
        assert_eq!(typo.len(), 1);
        assert_eq!(typo[0].word, "documentazone");
        assert!(typo[0].suggestions.iter().any(|s| s == "documentazione"));
    }

    #[test]
    fn test_spell_checker_spanish_phrases_and_typos() {
        let cfg = SpellCheckConfig::default();
        let checker = CommitSpellChecker::from_config_for_language(&cfg, AppLanguage::Spanish);
        assert!(checker.is_active());

        let clean = checker.check_text(
            "Agregar soporte, cambio agregado, añadir y corregir errores en la configuración y añadirlo",
        );
        assert!(clean.is_empty(), "Unexpected Spanish flags: {clean:?}");

        let typo = checker.check_text("Corregir la configurasion");
        assert_eq!(typo.len(), 1);
        assert_eq!(typo[0].word, "configurasion");
        assert!(typo[0].suggestions.iter().any(|s| s == "configuración"));
    }

    #[test]
    fn test_spell_checker_french_phrases_elisions_and_typos() {
        let cfg = SpellCheckConfig::default();
        let checker = CommitSpellChecker::from_config_for_language(&cfg, AppLanguage::French);
        assert!(checker.is_active());

        let clean = checker.check_text(
            "Ajouter la gestion d'erreur pour l'utilisateur et mettre à jour c'est qu'il aujourd'hui",
        );
        assert!(clean.is_empty(), "Unexpected French flags: {clean:?}");

        let typo = checker.check_text("Corriger l'utilisater");
        assert_eq!(typo.len(), 1);
        assert_eq!(typo[0].word, "utilisater");
        assert!(typo[0].suggestions.iter().any(|s| s == "utilisateur"));
    }

    #[test]
    fn test_spell_checker_german_phrases_participles_compounds_and_typos() {
        let cfg = SpellCheckConfig::default();
        let checker = CommitSpellChecker::from_config_for_language(&cfg, AppLanguage::German);
        assert!(checker.is_active());

        let clean = checker
            .check_text("Fehlerbehandlung geändert und Prüfung für neue Dateien aktualisiert");
        assert!(clean.is_empty(), "Unexpected German flags: {clean:?}");

        let typo = checker.check_text("Prüfung für Dateienn Änderng");
        let words: Vec<&str> = typo.iter().map(|m| m.word.as_str()).collect();
        assert!(words.contains(&"Dateienn"));
        assert!(words.contains(&"Änderng"));
    }

    #[test]
    fn test_spell_checker_japanese_auto_disable_and_non_latin_skipping() {
        let cfg = SpellCheckConfig::default();
        let ja_checker = CommitSpellChecker::from_config_for_language(&cfg, AppLanguage::Japanese);
        assert!(!ja_checker.is_active());
        assert!(ja_checker.is_auto_disabled_for_language());
        assert_eq!(ja_checker.effective_language(), Some(AppLanguage::Japanese));
        assert!(ja_checker.check_text("feat: ログイン修正 and tpyo").is_empty());

        // In English mode, Japanese tokens are skipped while Latin typos are still caught
        let en_checker = CommitSpellChecker::from_config_for_language(&cfg, AppLanguage::English);
        let mixed = en_checker.check_text("feat: ログイン修正 and tpyo");
        let words: Vec<&str> = mixed.iter().map(|m| m.word.as_str()).collect();
        assert_eq!(words, vec!["tpyo"]);
    }

    #[test]
    fn test_spell_checker_japanese_with_custom_dic_override_and_bom() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let dic_path = dir.path().join("custom_ja.dic");
        std::fs::write(&dic_path, "\u{FEFF}2\nromajiword/AB\nCustomTerm\n").expect("write dic");

        let cfg = SpellCheckConfig {
            enabled: true,
            language_mode: SpellCheckLanguageMode::Specific(AppLanguage::Japanese),
            custom_dic_path: dic_path.to_string_lossy().to_string(),
            user_words: vec!["Perché".to_string()],
        };
        let checker = CommitSpellChecker::from_config_for_language(&cfg, AppLanguage::Japanese);
        assert!(checker.is_active());
        assert!(!checker.is_auto_disabled_for_language());

        let issues = checker.check_text("feat: ログイン修正 romajiword CustomTerm Perché badtpyo");
        let words: Vec<&str> = issues.iter().map(|m| m.word.as_str()).collect();
        assert_eq!(words, vec!["badtpyo"]);

        // Missing .dic safely auto-disables Japanese
        let missing_cfg = SpellCheckConfig {
            enabled: true,
            language_mode: SpellCheckLanguageMode::Specific(AppLanguage::Japanese),
            custom_dic_path: dir.path().join("missing.dic").to_string_lossy().to_string(),
            user_words: Vec::new(),
        };
        let missing =
            CommitSpellChecker::from_config_for_language(&missing_cfg, AppLanguage::Japanese);
        assert!(!missing.is_active());
        assert!(missing.is_auto_disabled_for_language());
    }

    #[test]
    fn test_spell_checker_quoted_offsets_emails_and_english_inflections() {
        let checker = CommitSpellChecker::from_config_for_language(
            &SpellCheckConfig::default(),
            AppLanguage::English,
        );
        let text = "Fix 'comit' and ’mesage’";
        let issues = checker.check_text(text);
        assert_eq!(issues.len(), 2);
        assert_eq!(issues[0].word, "comit");
        assert_eq!(&text[issues[0].start..issues[0].end], "comit");
        assert_eq!(issues[1].word, "mesage");
        assert_eq!(&text[issues[1].start..issues[1].end], "mesage");

        let clean = checker.check_text(
            "committed skipped applied retries don't user's users' https://example.com/a ssh://git.example.com/repo\nCo-authored-by: Jane Doe <jane@example.com>",
        );
        assert!(clean.is_empty(), "Unexpected issues: {clean:?}");
    }

    #[test]
    fn test_spell_checker_contractions_hyphens_and_hunspell_morph_tags() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let dic_path = dir.path().join("morph.dic");
        std::fs::write(
            &dic_path,
            "\u{FEFF}3\r\nmycustomword\tpo:noun\r\nanotherword/S\tpo:verb\r\nspacedterm po:adj\r\n",
        )
        .expect("write dic");

        let cfg = SpellCheckConfig {
            enabled: true,
            language_mode: SpellCheckLanguageMode::Specific(AppLanguage::English),
            custom_dic_path: dic_path.to_string_lossy().to_string(),
            user_words: Vec::new(),
        };
        let checker = CommitSpellChecker::from_config_for_language(&cfg, AppLanguage::English);

        let clean = checker.check_text(
            "I'm sure I've done I'll see I'd use he's she's we'd you'd they'd. Check comit-mesage@example.com with fix-tpyo and tpyo-fix. Add mycustomword anotherword spacedterm.",
        );
        assert!(clean.is_empty(), "Unexpected false positives: {clean:?}");
    }
}
