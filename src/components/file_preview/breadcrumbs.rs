use crate::components::{Icon, IconSvg};
use crate::theme::ThemePreset;
use gpui::{Styled, rgb};

pub(super) fn file_or_folder_icon(directory: bool, name: &str) -> IconSvg {
    let icon = if directory {
        Icon::Folder
    } else {
        Icon::for_file_name(name)
    }
    .render(15.);
    if !directory {
        if let Some(color) = Icon::color_for_file_name(name) {
            return icon.text_color(rgb(color));
        }
    }
    icon
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BreadcrumbSegment {
    pub name: String,
    pub path: String,
    pub dir_path: String,
    pub is_file: bool,
}

pub fn split_breadcrumbs(full_path: &str, is_leaf_file: bool) -> Vec<BreadcrumbSegment> {
    let trimmed = full_path.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }

    let (prefix, path_part) = if let Some(rest) = trimmed.strip_prefix("ssh://") {
        if let Some(slash_idx) = rest.find('/') {
            (format!("ssh://{}", &rest[..slash_idx]), &rest[slash_idx..])
        } else {
            (format!("ssh://{rest}"), "")
        }
    } else {
        (String::new(), trimmed)
    };

    if path_part.is_empty() {
        if !prefix.is_empty() {
            return vec![BreadcrumbSegment {
                name: prefix.clone(),
                path: prefix.clone(),
                dir_path: prefix,
                is_file: false,
            }];
        }
        return Vec::new();
    }

    let p = std::path::Path::new(path_part);
    let mut prefix_str = prefix;
    let mut has_root = false;
    let mut normal_names = Vec::new();

    for comp in p.components() {
        match comp {
            std::path::Component::Prefix(pfx) => {
                prefix_str = pfx.as_os_str().to_string_lossy().into_owned();
            }
            std::path::Component::RootDir => {
                has_root = true;
            }
            std::path::Component::Normal(name) => {
                normal_names.push(name.to_string_lossy().into_owned());
            }
            _ => {}
        }
    }

    let sep = if !prefix_str.is_empty() && !prefix_str.starts_with("ssh://") {
        '\\'
    } else {
        '/'
    };

    if normal_names.is_empty() {
        let display = if has_root {
            if prefix_str.is_empty() {
                "/".to_owned()
            } else if prefix_str.ends_with('/') || prefix_str.ends_with('\\') {
                prefix_str
            } else {
                format!("{prefix_str}{sep}")
            }
        } else {
            prefix_str
        };
        return vec![BreadcrumbSegment {
            name: display.clone(),
            path: display.clone(),
            dir_path: display,
            is_file: false,
        }];
    }

    let skip_first = has_root
        && normal_names.len() >= 2
        && (normal_names[0].eq_ignore_ascii_case("users")
            || normal_names[0].eq_ignore_ascii_case("home"));

    let mut segments = Vec::new();
    let mut current_path = if has_root {
        if prefix_str.is_empty() {
            "/".to_owned()
        } else if prefix_str.ends_with('/') || prefix_str.ends_with('\\') {
            prefix_str.clone()
        } else {
            format!("{prefix_str}{sep}")
        }
    } else if !prefix_str.is_empty() {
        format!("{prefix_str}{sep}")
    } else {
        String::new()
    };

    let total = normal_names.len();
    for (i, name) in normal_names.into_iter().enumerate() {
        let is_last = i + 1 == total;
        let is_file = is_last && is_leaf_file;

        if current_path.is_empty()
            || current_path == "/"
            || current_path.ends_with('/')
            || current_path.ends_with('\\')
        {
            current_path.push_str(&name);
        } else {
            current_path.push(sep);
            current_path.push_str(&name);
        }

        if i == 0 && skip_first {
            continue;
        }

        let dir_path = if is_file {
            std::path::Path::new(&current_path)
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| ".".to_owned())
        } else {
            current_path.clone()
        };

        segments.push(BreadcrumbSegment {
            name,
            path: current_path.clone(),
            dir_path,
            is_file,
        });
    }

    segments
}

pub const ELLIPSIS_BREADCRUMB_INDEX: usize = usize::MAX;

pub fn calculate_visible_breadcrumb_start(
    segments: &[BreadcrumbSegment],
    available_width: f32,
) -> usize {
    if segments.len() <= 1 {
        return 0;
    }

    let estimate_item_width = |seg: &BreadcrumbSegment| -> f32 {
        let mut text_w = 0.0;
        for ch in seg.name.chars() {
            if ch.is_ascii() {
                text_w += 7.0;
            } else {
                text_w += 13.0;
            }
        }
        let icon_w = if seg.is_file { 17.0 } else { 0.0 };
        // chevron (12) + padding (8) + gap (4) + icon + text
        24.0 + icon_w + text_w
    };

    let total_width: f32 = segments.iter().map(estimate_item_width).sum();
    if total_width <= available_width {
        return 0;
    }

    let ellipsis_width = 34.0;
    let space = (available_width - ellipsis_width).max(60.0);

    let last_idx = segments.len() - 1;
    let mut used = estimate_item_width(&segments[last_idx]);
    let mut start_idx = last_idx;

    while start_idx > 0 {
        let prev_idx = start_idx - 1;
        let w = estimate_item_width(&segments[prev_idx]);
        if used + w <= space {
            used += w;
            start_idx = prev_idx;
        } else {
            break;
        }
    }

    start_idx
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeGitStatus {
    Ignored,
    Untracked,
    Added,
    Renamed,
    Modified,
    Deleted,
    Conflict,
}

impl TreeGitStatus {
    pub fn priority(self) -> u8 {
        match self {
            Self::Ignored => 0,
            Self::Deleted => 1,
            Self::Untracked => 2,
            Self::Added => 3,
            Self::Renamed => 4,
            Self::Modified => 5,
            Self::Conflict => 6,
        }
    }

    pub fn badge(self) -> Option<&'static str> {
        match self {
            Self::Ignored => None,
            Self::Untracked => Some("U"),
            Self::Added => Some("A"),
            Self::Renamed => Some("R"),
            Self::Modified => Some("M"),
            Self::Deleted => Some("D"),
            Self::Conflict => Some("!"),
        }
    }

    pub fn color(self, theme: ThemePreset) -> Option<u32> {
        match self {
            Self::Ignored => None,
            Self::Modified | Self::Renamed => Some(theme.palette().accent),
            Self::Added | Self::Untracked => {
                Some(if theme.is_dark() { 0x34d399 } else { 0x16833a })
            }
            Self::Deleted | Self::Conflict => {
                Some(if theme.is_dark() { 0xff6961 } else { 0xd9342b })
            }
        }
    }
}

