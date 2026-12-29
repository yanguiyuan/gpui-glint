//! SQLite persistence (`~/.glint/review/review.sqlite3`) for review history,
//! suppressed false-positive fingerprints, and rule health metrics.

use crate::model::{ReviewFinding, ReviewReport, RuleMetrics};
use rusqlite::{Connection, params};
use std::collections::{HashMap, HashSet};
use std::path::Path;

pub struct ReviewStorage {
    conn: Connection,
}

impl ReviewStorage {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("创建审查数据目录失败: {e}"))?;
        }
        let conn = Connection::open(path).map_err(|e| format!("打开 review.sqlite3 失败: {e}"))?;
        conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS review_runs (
                run_id TEXT PRIMARY KEY,
                repo_key TEXT NOT NULL,
                target_label TEXT NOT NULL,
                scanned_files INTEGER NOT NULL,
                findings_json TEXT NOT NULL,
                ai_model_used TEXT,
                created_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS suppressed_findings (
                repo_key TEXT NOT NULL,
                fingerprint TEXT NOT NULL,
                rule_id TEXT NOT NULL,
                reason TEXT NOT NULL,
                created_at TEXT NOT NULL,
                PRIMARY KEY (repo_key, fingerprint)
            );
            CREATE TABLE IF NOT EXISTS rule_metrics (
                rule_id TEXT PRIMARY KEY,
                hits INTEGER NOT NULL DEFAULT 0,
                accepted INTEGER NOT NULL DEFAULT 0,
                dismissed INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS ai_hunk_cache (
                cache_key TEXT PRIMARY KEY,
                repo_key TEXT NOT NULL,
                file_path TEXT NOT NULL,
                model_used TEXT NOT NULL,
                findings_json TEXT NOT NULL,
                created_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_ai_hunk_cache_repo
                ON ai_hunk_cache (repo_key, created_at DESC);
            ",
        )
        .map_err(|e| format!("初始化 review.sqlite3 表结构失败: {e}"))?;
        Ok(Self { conn })
    }

    pub fn record_report(&self, report: &ReviewReport) -> Result<(), String> {
        let json = serde_json::to_string(&report.findings)
            .map_err(|e| format!("序列化审查结果失败: {e}"))?;
        self.conn
            .execute(
                "INSERT OR REPLACE INTO review_runs
                 (run_id, repo_key, target_label, scanned_files, findings_json, ai_model_used, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    report.run_id,
                    report.repo_key,
                    report.target_label,
                    report.scanned_files as i64,
                    json,
                    report.ai_model_used,
                    report.created_at,
                ],
            )
            .map_err(|e| format!("写入审查记录失败: {e}"))?;

        for f in &report.findings {
            let _ = self.conn.execute(
                "INSERT INTO rule_metrics (rule_id, hits, accepted, dismissed)
                 VALUES (?1, 1, 0, 0)
                 ON CONFLICT(rule_id) DO UPDATE SET hits = hits + 1",
                params![f.rule_id],
            );
        }
        Ok(())
    }

    pub fn suppress_finding(
        &self,
        repo_key: &str,
        fingerprint: &str,
        rule_id: &str,
        reason: &str,
    ) -> Result<(), String> {
        let now = chrono::Utc::now().to_rfc3339();
        self.conn
            .execute(
                "INSERT OR REPLACE INTO suppressed_findings
                 (repo_key, fingerprint, rule_id, reason, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![repo_key, fingerprint, rule_id, reason, now],
            )
            .map_err(|e| format!("记录误报屏蔽失败: {e}"))?;
        let _ = self.conn.execute(
            "INSERT INTO rule_metrics (rule_id, hits, accepted, dismissed)
             VALUES (?1, 0, 0, 1)
             ON CONFLICT(rule_id) DO UPDATE SET dismissed = dismissed + 1",
            params![rule_id],
        );
        Ok(())
    }

    pub fn record_accepted(&self, rule_id: &str) {
        let _ = self.conn.execute(
            "INSERT INTO rule_metrics (rule_id, hits, accepted, dismissed)
             VALUES (?1, 0, 1, 0)
             ON CONFLICT(rule_id) DO UPDATE SET accepted = accepted + 1",
            params![rule_id],
        );
    }

    pub fn suppressed_fingerprints(&self, repo_key: &str) -> HashSet<String> {
        let Ok(mut stmt) = self
            .conn
            .prepare("SELECT fingerprint FROM suppressed_findings WHERE repo_key = ?1")
        else {
            return HashSet::new();
        };
        let Ok(rows) = stmt.query_map(params![repo_key], |row| row.get::<_, String>(0)) else {
            return HashSet::new();
        };
        rows.flatten().collect()
    }

    pub fn all_metrics(&self) -> HashMap<String, RuleMetrics> {
        let Ok(mut stmt) = self
            .conn
            .prepare("SELECT rule_id, hits, accepted, dismissed FROM rule_metrics")
        else {
            return HashMap::new();
        };
        let Ok(rows) = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                RuleMetrics {
                    hits: row.get::<_, i64>(1)?.max(0) as u64,
                    accepted: row.get::<_, i64>(2)?.max(0) as u64,
                    dismissed: row.get::<_, i64>(3)?.max(0) as u64,
                },
            ))
        }) else {
            return HashMap::new();
        };
        rows.flatten().collect()
    }

    /// Returns the most recent review reports for `repo_key` (newest first).
    pub fn recent_runs(&self, repo_key: &str, limit: usize) -> Vec<ReviewReport> {
        let Ok(mut stmt) = self.conn.prepare(
            "SELECT run_id, repo_key, target_label, scanned_files, findings_json, ai_model_used, created_at
             FROM review_runs
             WHERE repo_key = ?1
             ORDER BY created_at DESC
             LIMIT ?2",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![repo_key, limit as i64], |row| {
            let findings_json: String = row.get(4)?;
            let findings = serde_json::from_str(&findings_json).unwrap_or_default();
            Ok(ReviewReport {
                run_id: row.get(0)?,
                repo_key: row.get(1)?,
                target_label: row.get(2)?,
                scanned_files: row.get::<_, i64>(3)?.max(0) as usize,
                applied_pattern_rules: 0,
                applied_ast_rules: 0,
                applied_ai_rules: 0,
                findings,
                ai_model_used: row.get(5)?,
                ai_error: None,
                ast_notice: None,
                created_at: row.get(6)?,
            })
        }) else {
            return Vec::new();
        };
        rows.flatten().collect()
    }

    /// Looks up cached AI semantic findings for an unchanged file hunk + rule/model key.
    pub fn get_ai_hunk_cache(&self, cache_key: &str) -> Option<(String, Vec<ReviewFinding>)> {
        let mut stmt = self
            .conn
            .prepare("SELECT model_used, findings_json FROM ai_hunk_cache WHERE cache_key = ?1")
            .ok()?;
        let (model_used, findings_json): (String, String) = stmt
            .query_row(params![cache_key], |row| Ok((row.get(0)?, row.get(1)?)))
            .ok()?;
        let findings: Vec<ReviewFinding> = serde_json::from_str(&findings_json).ok()?;
        Some((model_used, findings))
    }

    /// Stores verified AI semantic findings for a file hunk + rule/model key, pruning
    /// oldest entries per repo beyond 500 records.
    pub fn put_ai_hunk_cache(
        &self,
        cache_key: &str,
        repo_key: &str,
        file_path: &str,
        model_used: &str,
        findings: &[ReviewFinding],
    ) -> Result<(), String> {
        let json = serde_json::to_string(findings)
            .map_err(|e| format!("序列化 AI 增量缓存失败: {e}"))?;
        let now = chrono::Utc::now().to_rfc3339();
        self.conn
            .execute(
                "INSERT OR REPLACE INTO ai_hunk_cache
                 (cache_key, repo_key, file_path, model_used, findings_json, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![cache_key, repo_key, file_path, model_used, json, now],
            )
            .map_err(|e| format!("写入 AI 增量缓存失败: {e}"))?;
        let _ = self.conn.execute(
            "DELETE FROM ai_hunk_cache
             WHERE repo_key = ?1
               AND cache_key NOT IN (
                   SELECT cache_key FROM ai_hunk_cache
                   WHERE repo_key = ?1
                   ORDER BY created_at DESC
                   LIMIT 500
               )",
            params![repo_key],
        );
        Ok(())
    }
}
