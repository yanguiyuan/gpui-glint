//! Pure domain model for the IDE Notification Center.

use crate::lsp_installer::install_spec_for_binary;
use std::path::PathBuf;

const MAX_NOTIFICATIONS: usize = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum NotificationLevel {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotificationAction {
    ExcludeWindowsDefender {
        path: PathBuf,
    },
    DismissWindowsDefender {
        path: PathBuf,
    },
    InstallLanguageServer {
        extension: String,
        binary: String,
        language: String,
    },
    RetryLanguageServer {
        extension: String,
    },
}

impl NotificationAction {
    pub fn label(&self) -> String {
        match self {
            Self::ExcludeWindowsDefender { .. } => "一键排除".to_owned(),
            Self::DismissWindowsDefender { .. } => "不再提示".to_owned(),
            Self::InstallLanguageServer { binary, .. } => {
                if let Some(spec) = install_spec_for_binary(binary) {
                    format!("一键安装 ({})", spec.display_command)
                } else {
                    format!("一键安装 {binary}")
                }
            }
            Self::RetryLanguageServer { .. } => "重新启动".to_owned(),
        }
    }

    pub fn is_secondary(&self) -> bool {
        matches!(
            self,
            Self::DismissWindowsDefender { .. } | Self::RetryLanguageServer { .. }
        )
    }
}

#[derive(Clone, Debug)]
pub struct ProjectNotification {
    pub id: u64,
    pub key: Option<String>,
    pub level: NotificationLevel,
    pub title: String,
    pub detail: String,
    pub timestamp: String,
    pub read: bool,
    pub busy: bool,
    pub actions: Vec<NotificationAction>,
}

#[derive(Default, Debug)]
pub struct NotificationStore {
    pub open: bool,
    pub items: Vec<ProjectNotification>,
    next_id: u64,
}

impl NotificationStore {
    pub fn unread_count(&self) -> usize {
        self.items.iter().filter(|item| !item.read).count()
    }

    pub fn highest_unread_level(&self) -> Option<NotificationLevel> {
        self.items
            .iter()
            .filter(|item| !item.read)
            .map(|item| item.level)
            .max()
    }

    pub fn mark_all_read(&mut self) {
        for item in &mut self.items {
            item.read = true;
        }
    }

    pub fn clear_all(&mut self) {
        self.items.retain(|item| item.busy);
    }

    pub fn dismiss(&mut self, id: u64) {
        self.items.retain(|item| item.id != id);
    }

    /// Insert a new notification or update an existing one sharing `key`.
    pub fn upsert(
        &mut self,
        key: Option<String>,
        level: NotificationLevel,
        title: impl Into<String>,
        detail: impl Into<String>,
        busy: bool,
        actions: Vec<NotificationAction>,
    ) -> u64 {
        let timestamp = chrono::Local::now().format("%H:%M").to_string();
        let title = title.into();
        let detail = detail.into();
        let read = self.open;

        if let Some(ref k) = key
            && let Some(pos) = self
                .items
                .iter()
                .position(|item| item.key.as_deref() == Some(k.as_str()))
        {
            let mut existing = self.items.remove(pos);
            existing.level = level;
            existing.title = title;
            existing.detail = detail;
            existing.timestamp = timestamp;
            existing.read = read;
            existing.busy = busy;
            existing.actions = actions;
            let id = existing.id;
            self.items.insert(0, existing);
            return id;
        }

        self.next_id += 1;
        let id = self.next_id;
        self.items.insert(
            0,
            ProjectNotification {
                id,
                key,
                level,
                title,
                detail,
                timestamp,
                read,
                busy,
                actions,
            },
        );
        if self.items.len() > MAX_NOTIFICATIONS {
            self.items.truncate(MAX_NOTIFICATIONS);
        }
        id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upsert_deduplicates_by_key_and_tracks_unread_level() {
        let mut store = NotificationStore::default();
        let id1 = store.upsert(
            Some("lsp:rs:/repo".into()),
            NotificationLevel::Error,
            "Rust 语言服务器不可用",
            "未找到 rust-analyzer",
            false,
            vec![NotificationAction::InstallLanguageServer {
                extension: "rs".into(),
                binary: "rust-analyzer".into(),
                language: "Rust".into(),
            }],
        );
        assert_eq!(store.unread_count(), 1);
        assert_eq!(store.highest_unread_level(), Some(NotificationLevel::Error));

        let id2 = store.upsert(
            Some("lsp:rs:/repo".into()),
            NotificationLevel::Success,
            "Rust 语言服务器已就绪",
            "ok",
            false,
            vec![],
        );
        assert_eq!(id1, id2);
        assert_eq!(store.items.len(), 1);
        assert_eq!(
            store.highest_unread_level(),
            Some(NotificationLevel::Success)
        );

        store.mark_all_read();
        assert_eq!(store.unread_count(), 0);
        assert_eq!(store.highest_unread_level(), None);
    }

    #[test]
    fn clear_all_preserves_busy_notifications() {
        let mut store = NotificationStore::default();
        store.upsert(
            Some("busy".into()),
            NotificationLevel::Info,
            "安装中",
            "",
            true,
            vec![],
        );
        store.upsert(
            Some("done".into()),
            NotificationLevel::Info,
            "已完成",
            "",
            false,
            vec![],
        );
        store.clear_all();
        assert_eq!(store.items.len(), 1);
        assert_eq!(store.items[0].key.as_deref(), Some("busy"));
    }
}
