use crate::model::{
    CommentItem, ListResponse, PriorityLevel, ProviderMeta, SourceConfig, StatusCategory,
    StatusOption, TransitionOption, ViewDef, WorkItem, WorkItemDetail,
};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SavedWorkspace {
    #[serde(default)]
    pub sources: Vec<SourceConfig>,
    #[serde(default)]
    pub active_source: Option<Uuid>,
    #[serde(default)]
    pub sidebar_width: Option<f32>,
}

pub fn default_config_path() -> PathBuf {
    base_dir().join("req_sources.json")
}

pub fn default_db_path() -> PathBuf {
    base_dir().join("req_cache.db")
}

fn base_dir() -> PathBuf {
    if let Ok(home) = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")) {
        return PathBuf::from(home).join(".glint");
    }
    PathBuf::from(".glint")
}

pub fn load_config(path: &Path) -> SavedWorkspace {
    let mut saved = std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<SavedWorkspace>(&raw).ok())
        .unwrap_or_default();
    if saved.sources.is_empty() {
        let local = SourceConfig::local_default();
        saved.active_source = Some(local.id);
        saved.sources.push(local);
    }
    if saved.active_source.is_none() {
        saved.active_source = saved.sources.first().map(|s| s.id);
    }
    saved
}

pub fn save_config(path: &Path, state: &SavedWorkspace) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败：{e}"))?;
    }
    let json = serde_json::to_string_pretty(state)
        .map_err(|e| format!("序列化需求数据源配置失败：{e}"))?;
    std::fs::write(path, json).map_err(|e| format!("保存需求数据源配置失败：{e}"))?;
    Ok(())
}

fn open_db(path: &Path) -> Result<Connection, String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建缓存目录失败：{e}"))?;
    }
    let conn = Connection::open(path).map_err(|e| format!("打开需求缓存数据库失败：{e}"))?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS cached_lists (
            source_id TEXT NOT NULL,
            view_id TEXT NOT NULL,
            payload_json TEXT NOT NULL,
            updated_at INTEGER NOT NULL,
            PRIMARY KEY (source_id, view_id)
        );
        CREATE TABLE IF NOT EXISTS local_items (
            source_id TEXT NOT NULL,
            id TEXT NOT NULL,
            key_str TEXT NOT NULL,
            title TEXT NOT NULL,
            description TEXT NOT NULL,
            item_type TEXT NOT NULL,
            parent_id TEXT,
            status_id TEXT NOT NULL,
            status_name TEXT NOT NULL,
            status_category TEXT NOT NULL,
            priority_level TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL,
            PRIMARY KEY (source_id, id)
        );
        CREATE TABLE IF NOT EXISTS local_comments (
            id TEXT PRIMARY KEY,
            source_id TEXT NOT NULL,
            item_id TEXT NOT NULL,
            author TEXT NOT NULL,
            body TEXT NOT NULL,
            created_at INTEGER NOT NULL
        );",
    )
    .map_err(|e| format!("初始化需求数据库表失败：{e}"))?;
    Ok(conn)
}

pub fn load_cached_list(db_path: &Path, source_id: Uuid, view_id: &str) -> Option<ListResponse> {
    let conn = open_db(db_path).ok()?;
    let payload: String = conn
        .query_row(
            "SELECT payload_json FROM cached_lists WHERE source_id = ?1 AND view_id = ?2",
            params![source_id.to_string(), view_id],
            |row| row.get(0),
        )
        .ok()?;
    serde_json::from_str(&payload).ok()
}

pub fn save_cached_list(
    db_path: &Path,
    source_id: Uuid,
    view_id: &str,
    resp: &ListResponse,
) -> Result<(), String> {
    let conn = open_db(db_path)?;
    let json = serde_json::to_string(resp).map_err(|e| format!("序列化缓存失败：{e}"))?;
    let now = chrono::Utc::now().timestamp();
    conn.execute(
        "INSERT INTO cached_lists (source_id, view_id, payload_json, updated_at)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(source_id, view_id) DO UPDATE SET payload_json = excluded.payload_json, updated_at = excluded.updated_at",
        params![source_id.to_string(), view_id, json, now],
    )
    .map_err(|e| format!("写入列表缓存失败：{e}"))?;
    Ok(())
}

// --- Built-in Local Provider ---

pub fn local_meta() -> ProviderMeta {
    ProviderMeta {
        provider_name: "本地 SQLite".into(),
        current_user: Some("我".into()),
        supports_hierarchy: true,
        supports_write: true,
        views: vec![
            ViewDef {
                id: "active".into(),
                name: "进行中与待办".into(),
                count: None,
            },
            ViewDef {
                id: "all".into(),
                name: "全部需求".into(),
                count: None,
            },
            ViewDef {
                id: "done".into(),
                name: "已完成".into(),
                count: None,
            },
        ],
        statuses: vec![
            StatusOption {
                id: "todo".into(),
                name: "未开始".into(),
                category: StatusCategory::Todo,
                color: None,
            },
            StatusOption {
                id: "in_progress".into(),
                name: "进行中".into(),
                category: StatusCategory::InProgress,
                color: None,
            },
            StatusOption {
                id: "done".into(),
                name: "已完成".into(),
                category: StatusCategory::Done,
                color: None,
            },
        ],
    }
}

fn parse_status_cat(raw: &str) -> StatusCategory {
    match raw {
        "in_progress" => StatusCategory::InProgress,
        "done" => StatusCategory::Done,
        "cancelled" => StatusCategory::Cancelled,
        _ => StatusCategory::Todo,
    }
}

fn status_cat_str(cat: StatusCategory) -> &'static str {
    match cat {
        StatusCategory::Todo => "todo",
        StatusCategory::InProgress => "in_progress",
        StatusCategory::Done => "done",
        StatusCategory::Cancelled => "cancelled",
    }
}

fn parse_priority(raw: &str) -> PriorityLevel {
    match raw {
        "urgent" => PriorityLevel::Urgent,
        "high" => PriorityLevel::High,
        "low" => PriorityLevel::Low,
        _ => PriorityLevel::Normal,
    }
}

fn priority_str(p: PriorityLevel) -> &'static str {
    match p {
        PriorityLevel::Urgent => "urgent",
        PriorityLevel::High => "high",
        PriorityLevel::Normal => "normal",
        PriorityLevel::Low => "low",
    }
}

pub fn local_list(db_path: &Path, source_id: Uuid, view_id: &str) -> Result<ListResponse, String> {
    let conn = open_db(db_path)?;
    let mut stmt = conn
        .prepare(
            "SELECT id, key_str, title, item_type, parent_id, status_id, status_name, status_category, priority_level, created_at, updated_at
             FROM local_items WHERE source_id = ?1 ORDER BY updated_at DESC",
        )
        .map_err(|e| format!("查询本地需求失败：{e}"))?;
    let rows = stmt
        .query_map(params![source_id.to_string()], |row| {
            let cat = parse_status_cat(&row.get::<_, String>(7)?);
            let prio = parse_priority(&row.get::<_, String>(8)?);
            Ok(WorkItem {
                id: row.get(0)?,
                key: row.get(1)?,
                title: row.get(2)?,
                item_type: row.get(3)?,
                parent_id: row.get(4)?,
                children_count: 0,
                status_id: row.get(5)?,
                status_name: row.get(6)?,
                status_category: cat,
                status_color: None,
                priority_level: prio,
                priority_label: prio.label().into(),
                assignee: Some("我".into()),
                owner: Some("我".into()),
                project: Some("本地工作区".into()),
                iteration: None,
                web_url: None,
                web_links: Vec::new(),
                created_at: Some(row.get(9)?),
                updated_at: Some(row.get(10)?),
                extra_fields: Vec::new(),
            })
        })
        .map_err(|e| format!("读取本地需求失败：{e}"))?;

    let mut items = Vec::new();
    for item in rows.flatten() {
        let keep = match view_id {
            "active" => matches!(
                item.status_category,
                StatusCategory::Todo | StatusCategory::InProgress
            ),
            "done" => item.status_category == StatusCategory::Done,
            _ => true,
        };
        if keep {
            items.push(item);
        }
    }
    let total = items.len() as u32;
    Ok(ListResponse {
        items,
        next_cursor: None,
        total: Some(total),
    })
}

pub fn local_detail(
    db_path: &Path,
    source_id: Uuid,
    item_id: &str,
) -> Result<WorkItemDetail, String> {
    let conn = open_db(db_path)?;
    let (item, description) = conn
        .query_row(
            "SELECT id, key_str, title, description, item_type, parent_id, status_id, status_name, status_category, priority_level, created_at, updated_at
             FROM local_items WHERE source_id = ?1 AND id = ?2",
            params![source_id.to_string(), item_id],
            |row| {
                let cat = parse_status_cat(&row.get::<_, String>(8)?);
                let prio = parse_priority(&row.get::<_, String>(9)?);
                let item = WorkItem {
                    id: row.get(0)?,
                    key: row.get(1)?,
                    title: row.get(2)?,
                    item_type: row.get(4)?,
                    parent_id: row.get(5)?,
                    children_count: 0,
                    status_id: row.get(6)?,
                    status_name: row.get(7)?,
                    status_category: cat,
                    status_color: None,
                    priority_level: prio,
                    priority_label: prio.label().into(),
                    assignee: Some("我".into()),
                    owner: Some("我".into()),
                    project: Some("本地工作区".into()),
                    iteration: None,
                    web_url: None,
                    web_links: Vec::new(),
                    created_at: Some(row.get(10)?),
                    updated_at: Some(row.get(11)?),
                    extra_fields: Vec::new(),
                };
                Ok((item, row.get::<_, String>(3)?))
            },
        )
        .map_err(|e| format!("未找到本地需求：{e}"))?;

    let mut stmt = conn
        .prepare(
            "SELECT id, author, body, created_at FROM local_comments
             WHERE source_id = ?1 AND item_id = ?2 ORDER BY created_at ASC",
        )
        .map_err(|e| format!("查询评论失败：{e}"))?;
    let comments = stmt
        .query_map(params![source_id.to_string(), item_id], |row| {
            Ok(CommentItem {
                id: row.get(0)?,
                author: row.get(1)?,
                body: row.get(2)?,
                created_at: Some(row.get(3)?),
            })
        })
        .map_err(|e| format!("读取评论失败：{e}"))?
        .flatten()
        .collect();

    let transitions = [
        ("todo", "设为未开始", "未开始"),
        ("in_progress", "开始处理", "进行中"),
        ("done", "标记已完成", "已完成"),
    ]
    .into_iter()
    .filter(|(id, _, _)| *id != item.status_id)
    .map(|(id, name, target_name)| TransitionOption {
        id: id.into(),
        name: name.into(),
        target_status_id: Some(id.into()),
        target_status_name: Some(target_name.into()),
    })
    .collect();

    Ok(WorkItemDetail {
        item,
        description,
        fields: Vec::new(),
        children: Vec::new(),
        comments,
        transitions,
    })
}

pub fn local_create(
    db_path: &Path,
    source_id: Uuid,
    title: &str,
    description: &str,
    item_type: &str,
    priority: PriorityLevel,
    parent_id: Option<&str>,
) -> Result<WorkItem, String> {
    let conn = open_db(db_path)?;
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM local_items WHERE source_id = ?1",
            params![source_id.to_string()],
            |row| row.get(0),
        )
        .unwrap_or(0);
    let id = Uuid::new_v4().to_string();
    let key = format!("REQ-{}", count + 1);
    let now = chrono::Utc::now().timestamp();
    let item_type = if item_type.trim().is_empty() {
        "需求"
    } else {
        item_type.trim()
    };
    conn.execute(
        "INSERT INTO local_items (source_id, id, key_str, title, description, item_type, parent_id, status_id, status_name, status_category, priority_level, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'todo', '未开始', 'todo', ?8, ?9, ?9)",
        params![
            source_id.to_string(),
            id,
            key,
            title.trim(),
            description,
            item_type,
            parent_id,
            priority_str(priority),
            now
        ],
    )
    .map_err(|e| format!("创建本地需求失败：{e}"))?;
    Ok(WorkItem {
        id,
        key,
        title: title.trim().into(),
        item_type: item_type.into(),
        parent_id: parent_id.map(str::to_owned),
        children_count: 0,
        status_id: "todo".into(),
        status_name: "未开始".into(),
        status_category: StatusCategory::Todo,
        status_color: None,
        priority_level: priority,
        priority_label: priority.label().into(),
        assignee: Some("我".into()),
        owner: Some("我".into()),
        project: Some("本地工作区".into()),
        iteration: None,
        web_url: None,
        web_links: Vec::new(),
        created_at: Some(now),
        updated_at: Some(now),
        extra_fields: Vec::new(),
    })
}

pub fn local_transition(
    db_path: &Path,
    source_id: Uuid,
    item_id: &str,
    target_status: &str,
) -> Result<(), String> {
    let conn = open_db(db_path)?;
    let (status_name, cat) = match target_status {
        "in_progress" => ("进行中", StatusCategory::InProgress),
        "done" => ("已完成", StatusCategory::Done),
        "cancelled" => ("已取消", StatusCategory::Cancelled),
        _ => ("未开始", StatusCategory::Todo),
    };
    let now = chrono::Utc::now().timestamp();
    conn.execute(
        "UPDATE local_items SET status_id = ?1, status_name = ?2, status_category = ?3, updated_at = ?4
         WHERE source_id = ?5 AND id = ?6",
        params![
            target_status,
            status_name,
            status_cat_str(cat),
            now,
            source_id.to_string(),
            item_id
        ],
    )
    .map_err(|e| format!("更新本地需求状态失败：{e}"))?;
    Ok(())
}

pub fn local_comment(
    db_path: &Path,
    source_id: Uuid,
    item_id: &str,
    body: &str,
) -> Result<(), String> {
    let conn = open_db(db_path)?;
    let id = Uuid::new_v4().to_string();
    let now = chrono::Utc::now().timestamp();
    conn.execute(
        "INSERT INTO local_comments (id, source_id, item_id, author, body, created_at)
         VALUES (?1, ?2, ?3, '我', ?4, ?5)",
        params![id, source_id.to_string(), item_id, body.trim(), now],
    )
    .map_err(|e| format!("添加本地评论失败：{e}"))?;
    Ok(())
}
