use std::collections::HashSet;
use std::path::PathBuf;

use cg_core::{PersistedLeftBottomTab, PersistedTileId, PersistedTileRow, WorkspaceConfig};

use crate::state::LeftBottomTab;

/// Dockable and resizable tiles inside the right workspace area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WorkspaceTile {
    Files,
    Commit,
    Changes,
    Journal,
    CommitGraph,
}

impl WorkspaceTile {
    fn to_persisted(self) -> PersistedTileId {
        match self {
            Self::Files => PersistedTileId::Files,
            Self::Commit => PersistedTileId::Commit,
            Self::Changes => PersistedTileId::Changes,
            Self::Journal => PersistedTileId::Journal,
            Self::CommitGraph => PersistedTileId::CommitGraph,
        }
    }

    fn from_persisted(id: PersistedTileId) -> Self {
        match id {
            PersistedTileId::Files => Self::Files,
            PersistedTileId::Commit => Self::Commit,
            PersistedTileId::Changes => Self::Changes,
            PersistedTileId::Journal => Self::Journal,
            PersistedTileId::CommitGraph => Self::CommitGraph,
        }
    }
}

/// A horizontal row of resizable tiles inside the right workspace area.
#[derive(Debug, Clone)]
pub struct TileRow {
    pub height_weight: f32,
    pub tiles: Vec<(WorkspaceTile, f32)>,
}

/// Drop zone when dragging a tile onto another tile in the right workspace area.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileDropZone {
    Swap,
    DockLeft,
    DockRight,
    InsertRowAbove,
    InsertRowBelow,
}

pub(crate) struct WorkspaceLayoutState {
    pub(crate) left_bottom_tab: LeftBottomTab,
    pub(crate) left_sidebar_width: f32,
    pub(crate) left_sidebar_split_ratio: f32,
    pub(crate) selected_directory: Option<String>,
    pub(crate) expanded_repos: HashSet<PathBuf>,
    pub(crate) expanded_dirs: HashSet<String>,
    pub(crate) collapsed_branch_sections: HashSet<String>,
    pub(crate) branch_filter_query: String,
    pub(crate) branch_tree_cursor: Option<usize>,
    pub(crate) branch_tree_focused: bool,
    pub(crate) wt_tile_rows: Vec<TileRow>,
    pub(crate) std_tile_rows: Vec<TileRow>,
    pub(crate) dragging_tile: Option<WorkspaceTile>,
    pub(crate) pending_tile_action: Option<(WorkspaceTile, WorkspaceTile, TileDropZone)>,
    pub(crate) reset_tiles_requested: bool,
    pub(crate) files_split_ratio: f32,
    pub(crate) diff_sbs_split_ratio: f32,
    pub(crate) window_width: f32,
    pub(crate) window_height: f32,
    pub(crate) window_x: Option<f32>,
    pub(crate) window_y: Option<f32>,
    pub(crate) window_maximized: bool,
    pub(crate) creating_repo_group: bool,
    pub(crate) new_repo_group_name: String,
    pub(crate) renaming_repo_group: Option<String>,
    pub(crate) rename_repo_group_buf: String,
}

impl WorkspaceLayoutState {
    pub(crate) fn default_wt_tile_rows() -> Vec<TileRow> {
        vec![
            TileRow {
                height_weight: 0.35,
                tiles: vec![
                    (WorkspaceTile::Files, 0.66),
                    (WorkspaceTile::Commit, 0.34),
                ],
            },
            TileRow {
                height_weight: 0.40,
                tiles: vec![(WorkspaceTile::Changes, 1.0)],
            },
            TileRow {
                height_weight: 0.25,
                tiles: vec![(WorkspaceTile::Journal, 1.0)],
            },
        ]
    }

    pub(crate) fn default_std_tile_rows() -> Vec<TileRow> {
        vec![
            TileRow {
                height_weight: 0.50,
                tiles: vec![
                    (WorkspaceTile::Files, 0.48),
                    (WorkspaceTile::Changes, 0.52),
                ],
            },
            TileRow {
                height_weight: 0.50,
                tiles: vec![
                    (WorkspaceTile::CommitGraph, 0.54),
                    (WorkspaceTile::Commit, 0.46),
                ],
            },
        ]
    }

    pub(crate) fn from_config(cfg: &WorkspaceConfig) -> Self {
        let mut expanded_repos = HashSet::new();
        for r in &cfg.repositories {
            expanded_repos.insert(r.path.clone());
        }
        let mut expanded_dirs = HashSet::new();
        expanded_dirs.insert(".github".to_string());
        expanded_dirs.insert("tests".to_string());
        expanded_dirs.insert("crates".to_string());

        let left_bottom_tab = match cfg.layout.left_bottom_tab {
            PersistedLeftBottomTab::Branches => LeftBottomTab::Branches,
            PersistedLeftBottomTab::PullRequests => LeftBottomTab::PullRequests,
        };
        let wt_rows = convert_from_persisted_rows(&cfg.layout.wt_tile_rows);
        let std_rows = convert_from_persisted_rows(&cfg.layout.std_tile_rows);

        Self {
            left_bottom_tab,
            left_sidebar_width: cfg.layout.left_sidebar_width.clamp(160.0, 520.0),
            left_sidebar_split_ratio: cfg.layout.left_sidebar_split_ratio.clamp(0.15, 0.85),
            selected_directory: None,
            expanded_repos,
            expanded_dirs,
            collapsed_branch_sections: HashSet::new(),
            branch_filter_query: String::new(),
            branch_tree_cursor: None,
            branch_tree_focused: false,
            wt_tile_rows: if wt_rows.is_empty() {
                Self::default_wt_tile_rows()
            } else {
                wt_rows
            },
            std_tile_rows: if std_rows.is_empty() {
                Self::default_std_tile_rows()
            } else {
                std_rows
            },
            dragging_tile: None,
            pending_tile_action: None,
            reset_tiles_requested: false,
            files_split_ratio: cfg.layout.files_split_ratio.clamp(0.15, 0.85),
            diff_sbs_split_ratio: cfg.layout.diff_sbs_split_ratio.clamp(0.20, 0.80),
            window_width: cfg.layout.window_width.max(1024.0),
            window_height: cfg.layout.window_height.max(640.0),
            window_x: cfg.layout.window_x,
            window_y: cfg.layout.window_y,
            window_maximized: cfg.layout.window_maximized,
            creating_repo_group: false,
            new_repo_group_name: String::new(),
            renaming_repo_group: None,
            rename_repo_group_buf: String::new(),
        }
    }

    pub(crate) fn sync_to_config(&self, cfg: &mut WorkspaceConfig) {
        cfg.layout.left_bottom_tab = match self.left_bottom_tab {
            LeftBottomTab::Branches => PersistedLeftBottomTab::Branches,
            LeftBottomTab::PullRequests => PersistedLeftBottomTab::PullRequests,
        };
        cfg.layout.left_sidebar_width = self.left_sidebar_width.clamp(160.0, 520.0);
        cfg.layout.left_sidebar_split_ratio = self.left_sidebar_split_ratio.clamp(0.15, 0.85);
        cfg.layout.wt_tile_rows = convert_to_persisted_rows(&self.wt_tile_rows);
        cfg.layout.std_tile_rows = convert_to_persisted_rows(&self.std_tile_rows);
        cfg.layout.files_split_ratio = self.files_split_ratio.clamp(0.15, 0.85);
        cfg.layout.diff_sbs_split_ratio = self.diff_sbs_split_ratio.clamp(0.20, 0.80);
        cfg.layout.window_width = self.window_width.max(1024.0);
        cfg.layout.window_height = self.window_height.max(640.0);
        cfg.layout.window_x = self.window_x;
        cfg.layout.window_y = self.window_y;
        cfg.layout.window_maximized = self.window_maximized;
    }
}

fn convert_from_persisted_rows(rows: &[PersistedTileRow]) -> Vec<TileRow> {
    rows.iter()
        .filter(|r| !r.tiles.is_empty())
        .map(|r| TileRow {
            height_weight: r.height_weight.max(0.1),
            tiles: r
                .tiles
                .iter()
                .map(|&(id, w)| (WorkspaceTile::from_persisted(id), w.max(0.1)))
                .collect(),
        })
        .collect()
}

fn convert_to_persisted_rows(rows: &[TileRow]) -> Vec<PersistedTileRow> {
    rows.iter()
        .filter(|r| !r.tiles.is_empty())
        .map(|r| PersistedTileRow {
            height_weight: r.height_weight.max(0.1),
            tiles: r
                .tiles
                .iter()
                .map(|&(id, w)| (id.to_persisted(), w.max(0.1)))
                .collect(),
        })
        .collect()
}
