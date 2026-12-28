mod discovery;
mod execution;
mod inventory;
mod operations;
#[cfg(test)]
mod tests;

#[allow(unused_imports)]
pub(crate) use discovery::*;
#[allow(unused_imports)]
pub(crate) use execution::*;
pub(crate) use operations::{Action, MaintenanceOp, Operation, validate_tap_name};

use crate::catalog::{BUILTINS, Category, Tool, windows_packages};
use crate::ecosystems::{self, EcosystemPkg};
use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet},
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Manager {
    Mise,
    Brew,
    BrewCask,
    WinGet,
    Scoop,
    Flatpak,
    Mas,
    Npm,
    Pnpm,
    Bun,
    Cargo,
    UvTool,
    Pipx,
    Go,
}

impl Manager {
    pub const ECOSYSTEM_ALL: &'static [Manager] = &[
        Self::Scoop,
        Self::Flatpak,
        Self::Mas,
        Self::Npm,
        Self::Pnpm,
        Self::Bun,
        Self::Cargo,
        Self::UvTool,
        Self::Pipx,
        Self::Go,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Mise => "mise",
            Self::Brew => "Homebrew",
            Self::BrewCask => "Homebrew Cask",
            Self::WinGet => "WinGet",
            Self::Scoop => "Scoop",
            Self::Flatpak => "Flatpak",
            Self::Mas => "App Store (mas)",
            Self::Npm => "npm",
            Self::Pnpm => "pnpm",
            Self::Bun => "Bun",
            Self::Cargo => "Cargo",
            Self::UvTool => "uv tool",
            Self::Pipx => "pipx",
            Self::Go => "Go",
        }
    }

    pub fn short_name(self) -> &'static str {
        match self {
            Self::Mise => "mise",
            Self::Brew => "Brew",
            Self::BrewCask => "Cask",
            Self::WinGet => "WinGet",
            Self::Scoop => "Scoop",
            Self::Flatpak => "Flatpak",
            Self::Mas => "MAS",
            Self::Npm => "npm",
            Self::Pnpm => "pnpm",
            Self::Bun => "Bun",
            Self::Cargo => "Cargo",
            Self::UvTool => "uv",
            Self::Pipx => "pipx",
            Self::Go => "Go",
        }
    }

    pub fn is_ecosystem(self) -> bool {
        matches!(
            self,
            Self::Scoop
                | Self::Flatpak
                | Self::Mas
                | Self::Npm
                | Self::Pnpm
                | Self::Bun
                | Self::Cargo
                | Self::UvTool
                | Self::Pipx
                | Self::Go
        )
    }

    pub fn from_short_tag(tag: &str) -> Option<Self> {
        match tag {
            "scoop" => Some(Self::Scoop),
            "flatpak" => Some(Self::Flatpak),
            "mas" => Some(Self::Mas),
            "npm" => Some(Self::Npm),
            "pnpm" => Some(Self::Pnpm),
            "bun" => Some(Self::Bun),
            "cargo" => Some(Self::Cargo),
            "uv" => Some(Self::UvTool),
            "pipx" => Some(Self::Pipx),
            "go" => Some(Self::Go),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ManagerPaths {
    pub mise: Option<PathBuf>,
    pub brew: Option<PathBuf>,
    pub winget: Option<PathBuf>,
    pub scoop: Option<PathBuf>,
    pub flatpak: Option<PathBuf>,
    pub mas: Option<PathBuf>,
    pub npm: Option<PathBuf>,
    pub pnpm: Option<PathBuf>,
    pub bun: Option<PathBuf>,
    pub cargo: Option<PathBuf>,
    pub uv: Option<PathBuf>,
    pub pipx: Option<PathBuf>,
    pub go: Option<PathBuf>,
}

impl ManagerPaths {
    pub fn get(&self, manager: Manager) -> Option<&Path> {
        match manager {
            Manager::Mise => self.mise.as_deref(),
            Manager::Brew | Manager::BrewCask => self.brew.as_deref(),
            Manager::WinGet => self.winget.as_deref(),
            Manager::Scoop => self.scoop.as_deref(),
            Manager::Flatpak => self.flatpak.as_deref(),
            Manager::Mas => self.mas.as_deref(),
            Manager::Npm => self.npm.as_deref(),
            Manager::Pnpm => self.pnpm.as_deref(),
            Manager::Bun => self.bun.as_deref(),
            Manager::Cargo => self.cargo.as_deref(),
            Manager::UvTool => self.uv.as_deref(),
            Manager::Pipx => self.pipx.as_deref(),
            Manager::Go => self.go.as_deref(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OutdatedInfo {
    pub current: String,
    pub latest: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BinaryOrigin {
    Mise,
    Homebrew,
    WinGet,
    Cargo,
    Bun,
    NodeGlobal,
    PythonTool,
    GoBin,
    SystemOrOther,
}

impl BinaryOrigin {
    pub fn label(self) -> &'static str {
        match self {
            Self::Mise => "mise",
            Self::Homebrew => "Homebrew",
            Self::WinGet => "WinGet",
            Self::Cargo => "Cargo",
            Self::Bun => "Bun",
            Self::NodeGlobal => "npm/pnpm",
            Self::PythonTool => "uv/pipx",
            Self::GoBin => "Go",
            Self::SystemOrOther => "系统/其他",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ResolvedBinary {
    pub path: PathBuf,
    pub origin: BinaryOrigin,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PathConflict {
    pub tool_id: String,
    pub tool_name: String,
    pub resolved: PathBuf,
    pub origin: BinaryOrigin,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    pub tool: Tool,
    pub manager: Manager,
    pub package: String,
    pub version: Option<String>,
    pub active_ver: Option<String>,
    pub outdated: Option<String>,
    pub old_versions: Vec<String>,
    pub local_versions: Vec<String>,
    pub available: bool,
    // In global configuration order, with the selected slot replaced by None.
    pub mise_slots: Vec<Option<String>>,
    pub bin_path: Option<PathBuf>,
}

impl Row {
    pub fn same_target(&self, other: &Self) -> bool {
        self.manager == other.manager
            && self.package.eq_ignore_ascii_case(&other.package)
            && (self.manager != Manager::Mise || self.version == other.version)
    }

    pub fn active_version(&self) -> Option<&str> {
        self.active_ver.as_deref().or(self.version.as_deref())
    }
}

fn version_tokens(s: &str) -> Vec<Result<u64, &str>> {
    let mut tokens = Vec::new();
    for seg in s.split(['.', '_', '-', '+']) {
        if seg.is_empty() {
            continue;
        }
        if let Ok(n) = seg.parse::<u64>() {
            tokens.push(Ok(n));
            continue;
        }
        // Split mixed chunks like "rc1" into "rc" and 1.
        let bytes = seg.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let is_digit = bytes[i].is_ascii_digit();
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() == is_digit {
                i += 1;
            }
            let part = &seg[start..i];
            if is_digit {
                tokens.push(part.parse::<u64>().map_or(Err(part), Ok));
            } else {
                tokens.push(Err(part));
            }
        }
    }
    tokens
}

pub(crate) fn compare_version_str(a: &str, b: &str) -> std::cmp::Ordering {
    let ta = version_tokens(a);
    let tb = version_tokens(b);
    for (x, y) in ta.iter().zip(tb.iter()) {
        let ord = match (x, y) {
            (Ok(na), Ok(nb)) => na.cmp(nb),
            (Err(sa), Err(sb)) => sa.cmp(sb),
            (Ok(_), Err(_)) => std::cmp::Ordering::Greater,
            (Err(_), Ok(_)) => std::cmp::Ordering::Less,
        };
        if ord != std::cmp::Ordering::Equal {
            return ord;
        }
    }
    ta.len().cmp(&tb.len())
}

fn brew_opt_active_version(brew_path: Option<&Path>, formula: &str) -> Option<String> {
    let brew = brew_path?;
    let prefix = brew.parent()?.parent()?;
    let target = std::fs::read_link(prefix.join("opt").join(formula)).ok()?;
    target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
}

fn resolve_brew_versions(
    brew_path: Option<&Path>,
    formula: &str,
    raw: &str,
) -> (String, Vec<String>) {
    let mut parts: Vec<String> = raw.split_whitespace().map(String::from).collect();
    if parts.len() <= 1 {
        return (parts.pop().unwrap_or_default(), Vec::new());
    }
    let linked = brew_opt_active_version(brew_path, formula);
    let active_idx = linked
        .as_deref()
        .and_then(|link_ver| parts.iter().position(|p| p == link_ver))
        .unwrap_or_else(|| {
            parts
                .iter()
                .enumerate()
                .max_by(|(_, a), (_, b)| compare_version_str(a, b))
                .map(|(i, _)| i)
                .unwrap_or(0)
        });
    let active = parts.remove(active_idx);
    parts.sort_by(|a, b| compare_version_str(b, a));
    (active, parts)
}

#[derive(Default)]
pub(crate) struct Inventory {
    winget: Option<PathBuf>,
    packages: HashMap<String, String>,
    mise: Option<PathBuf>,
    brew: Option<PathBuf>,
    pub paths: ManagerPaths,
    pub mise_version: Option<String>,
    pub brew_version: Option<String>,
    pub winget_version: Option<String>,
    pub mise_shims_in_path: bool,
    pub registry: HashSet<String>,
    pub global: HashMap<String, Vec<Version>>,
    pub all_mise: HashMap<String, Vec<Version>>,
    pub formulas: Vec<(String, String)>,
    pub casks: Vec<(String, String)>,
    pub brew_leaves: HashSet<String>,
    pub brew_taps: Vec<String>,
    pub ecosystem_pkgs: Vec<EcosystemPkg>,
    pub outdated: HashMap<(Manager, String), OutdatedInfo>,
    pub warnings: Vec<String>,
    #[cfg(target_os = "macos")]
    pub apple_versions: [Option<String>; 2],
    pub external: HashMap<String, PathBuf>,
    pub resolved_bins: HashMap<String, ResolvedBinary>,
}
