//! Windows Defender real-time protection exclusion detection and elevated one-click setup.
//!
//! On non-Windows platforms all runtime checks are safe no-ops returning
//! [`DefenderStatus::NotApplicable`].

use base64::Engine as _;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    process::Command,
};

const DISMISSED_FILE: &str = "defender_dismissed.json";
const EXCLUDED_CACHE_FILE: &str = "defender_excluded.json";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DefenderStatus {
    /// The project directory (or one of its ancestors) is already excluded.
    Excluded,
    /// Windows Defender real-time protection is active and the project path is not excluded.
    NeedsExclusion,
    /// Non-Windows platform, Defender is unavailable, or real-time protection is disabled.
    NotApplicable,
    /// Checking Defender preferences failed (e.g. policy restriction or PowerShell error).
    CheckFailed(String),
}

fn hidden_command(program: &str) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    cmd
}

/// Normalize a Windows filesystem path for case-insensitive prefix comparison.
pub fn normalize_windows_path(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('"');
    let without_verbatim = trimmed
        .strip_prefix(r"\\?\UNC\")
        .map(|rest| format!(r"\\{rest}"))
        .or_else(|| trimmed.strip_prefix(r"\\?\").map(str::to_owned))
        .unwrap_or_else(|| trimmed.to_owned());
    let mut normalized = without_verbatim.replace('/', "\\").to_ascii_lowercase();
    while normalized.len() > 3 && normalized.ends_with('\\') {
        normalized.pop();
    }
    normalized
}

/// Returns `true` when `target` is identical to or nested inside any path in `exclusions`.
pub fn is_path_excluded(target: &Path, exclusions: &[String]) -> bool {
    let target_norm = normalize_windows_path(&target.to_string_lossy());
    if target_norm.is_empty() {
        return false;
    }
    for raw in exclusions {
        let excl = normalize_windows_path(raw);
        if excl.is_empty() {
            continue;
        }
        if target_norm == excl {
            return true;
        }
        if excl.ends_with('\\') {
            if target_norm.starts_with(&excl) {
                return true;
            }
        } else if let Some(rest) = target_norm.strip_prefix(&excl)
            && rest.starts_with('\\')
        {
            return true;
        }
    }
    false
}

/// Build a PowerShell script that adds `paths` to Windows Defender's exclusion list.
pub fn build_add_exclusion_script(paths: &[PathBuf]) -> String {
    let mut lines = Vec::with_capacity(paths.len() + 1);
    lines.push("$ErrorActionPreference = 'Stop'".to_owned());
    for path in paths {
        let display = path.to_string_lossy();
        let cleaned = display
            .strip_prefix(r"\\?\")
            .unwrap_or(&display)
            .replace('\'', "''");
        lines.push(format!("Add-MpPreference -ExclusionPath '{cleaned}'"));
    }
    lines.join("; ")
}

/// Encode a PowerShell command string as UTF-16LE Base64 for `-EncodedCommand`.
pub fn encode_powershell_utf16le_base64(script: &str) -> String {
    let bytes: Vec<u8> = script
        .encode_utf16()
        .flat_map(|unit| unit.to_le_bytes())
        .collect();
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

#[derive(Debug, PartialEq, Eq)]
pub struct DefenderProbe {
    pub real_time_enabled: bool,
    pub exclusions: Vec<String>,
    /// True on Windows 11 / hardened Windows 10 where non-admin `Get-MpPreference`
    /// returns `"N/A: Must be an administrator to view exclusions"`.
    pub exclusions_restricted: bool,
}

fn is_restricted_exclusion_entry(entry: &str) -> bool {
    let lower = entry.trim().to_ascii_lowercase();
    lower.starts_with("n/a:")
        || lower.contains("must be an administrator")
        || lower.contains("需要管理员")
}

/// Parse the structured stdout emitted by our PowerShell probe script.
pub fn parse_probe_output(stdout: &str) -> Result<DefenderProbe, String> {
    let mut real_time_enabled = None;
    let mut exclusions = Vec::new();
    let mut exclusions_restricted = false;
    for line in stdout.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(val) = line.strip_prefix("RTP=") {
            real_time_enabled = Some(val.eq_ignore_ascii_case("true"));
        } else if let Some(path) = line.strip_prefix("EXCL=") {
            let trimmed = path.trim();
            if !trimmed.is_empty() {
                if is_restricted_exclusion_entry(trimmed) {
                    exclusions_restricted = true;
                } else {
                    exclusions.push(trimmed.to_owned());
                }
            }
        }
    }
    let Some(real_time_enabled) = real_time_enabled else {
        return Err("未获取到 Windows Defender 状态".to_owned());
    };
    Ok(DefenderProbe {
        real_time_enabled,
        exclusions,
        exclusions_restricted,
    })
}

/// Check whether `project_root` is excluded from Windows Defender real-time scanning.
pub fn check_project_exclusion(project_root: &Path) -> DefenderStatus {
    #[cfg(not(windows))]
    {
        let _ = project_root;
        DefenderStatus::NotApplicable
    }

    #[cfg(windows)]
    {
        let target = std::fs::canonicalize(project_root).unwrap_or_else(|_| project_root.to_owned());
        let script = r#"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
try {
    $status = Get-MpComputerStatus -ErrorAction Stop
    Write-Output ("RTP=" + [string]$status.RealTimeProtectionEnabled)
    $pref = Get-MpPreference -ErrorAction Stop
    if ($pref.ExclusionPath) {
        foreach ($p in $pref.ExclusionPath) {
            if ($p) { Write-Output ("EXCL=" + $p) }
        }
    }
} catch {
    Write-Error $_.Exception.Message
    exit 1
}
"#;
        let output = match hidden_command("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                script,
            ])
            .output()
        {
            Ok(out) => out,
            Err(_) => return DefenderStatus::NotApplicable,
        };

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            let lower = stderr.to_ascii_lowercase();
            if lower.contains("not recognized")
                || lower.contains("invalid class")
                || lower.contains("0x800106ba")
            {
                return DefenderStatus::NotApplicable;
            }
            return DefenderStatus::CheckFailed(if stderr.is_empty() {
                "无法读取 Windows Defender 配置".to_owned()
            } else {
                stderr
            });
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        match parse_probe_output(&stdout) {
            Ok(probe) if !probe.real_time_enabled => DefenderStatus::NotApplicable,
            Ok(probe) => {
                if is_path_excluded(&target, &probe.exclusions)
                    || is_path_excluded(project_root, &probe.exclusions)
                {
                    DefenderStatus::Excluded
                } else if probe.exclusions_restricted
                    && (is_cached_excluded(&target) || is_cached_excluded(project_root))
                {
                    DefenderStatus::Excluded
                } else {
                    DefenderStatus::NeedsExclusion
                }
            }
            Err(err) => DefenderStatus::CheckFailed(err),
        }
    }
}

/// Request UAC elevation to add `project_root` to Windows Defender's exclusion list.
pub fn add_project_exclusion_elevated(project_root: &Path) -> Result<(), String> {
    #[cfg(not(windows))]
    {
        let _ = project_root;
        Err("当前系统不支持 Windows Defender 排除项配置".to_owned())
    }

    #[cfg(windows)]
    {
        let target = std::fs::canonicalize(project_root).unwrap_or_else(|_| project_root.to_owned());
        let inner_script = build_add_exclusion_script(&[target.clone()]);
        let encoded = encode_powershell_utf16le_base64(&inner_script);
        let launcher = format!(
            "$ErrorActionPreference = 'Stop'; \
             $p = Start-Process -FilePath 'powershell.exe' \
             -ArgumentList @('-NoProfile','-ExecutionPolicy','Bypass','-EncodedCommand','{encoded}') \
             -Verb RunAs -Wait -WindowStyle Hidden -PassThru; \
             exit $p.ExitCode"
        );
        let output = hidden_command("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                &launcher,
            ])
            .output()
            .map_err(|err| format!("无法启动 PowerShell 提权窗口：{err}"))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            if stderr.contains("canceled by the user") || stderr.contains("已取消") {
                return Err("已取消管理员权限授权".to_owned());
            }
            return Err(if stderr.is_empty() {
                "添加 Windows Defender 排除项失败（可能需要管理员权限，或受安全策略限制）"
                    .to_owned()
            } else {
                format!("添加 Windows Defender 排除项失败：{stderr}")
            });
        }

        // Elevated `Add-MpPreference` exited with code 0. Record locally because
        // Windows 11 hides `ExclusionPath` from non-elevated `Get-MpPreference`.
        let _ = record_excluded_path(&target);
        if target != project_root {
            let _ = record_excluded_path(project_root);
        }

        match check_project_exclusion(&target) {
            DefenderStatus::Excluded | DefenderStatus::NotApplicable | DefenderStatus::CheckFailed(_) => Ok(()),
            DefenderStatus::NeedsExclusion => {
                Err("提权命令已结束，但未能确认路径已加入排除列表".to_owned())
            }
        }
    }
}

fn store_path(filename: &str) -> PathBuf {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".glint-workbench").join(filename)
}

fn dismissed_store_path() -> PathBuf {
    store_path(DISMISSED_FILE)
}

fn excluded_cache_path() -> PathBuf {
    store_path(EXCLUDED_CACHE_FILE)
}

fn is_cached_excluded(project_root: &Path) -> bool {
    let cached: Vec<String> = load_dismissed_from(&excluded_cache_path())
        .into_iter()
        .collect();
    is_path_excluded(project_root, &cached)
}

fn record_excluded_path(project_root: &Path) -> Result<(), String> {
    let store = excluded_cache_path();
    let mut entries = load_dismissed_from(&store);
    entries.insert(normalize_windows_path(&project_root.to_string_lossy()));
    save_dismissed_to(&store, &entries)
}

fn load_dismissed_from(path: &Path) -> BTreeSet<String> {
    let Ok(bytes) = std::fs::read(path) else {
        return BTreeSet::new();
    };
    serde_json::from_slice::<BTreeSet<String>>(&bytes).unwrap_or_default()
}

fn save_dismissed_to(path: &Path, entries: &BTreeSet<String>) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("无法创建配置目录：{e}"))?;
    }
    let data = serde_json::to_vec_pretty(entries).map_err(|e| format!("序列化失败：{e}"))?;
    std::fs::write(path, data).map_err(|e| format!("写入配置失败：{e}"))
}

pub fn is_dismissed(project_root: &Path) -> bool {
    let key = normalize_windows_path(&project_root.to_string_lossy());
    load_dismissed_from(&dismissed_store_path()).contains(&key)
}

pub fn dismiss_path(project_root: &Path) -> Result<(), String> {
    let store = dismissed_store_path();
    let mut entries = load_dismissed_from(&store);
    entries.insert(normalize_windows_path(&project_root.to_string_lossy()));
    save_dismissed_to(&store, &entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_exclusion_matches_exact_and_ancestors_without_sibling_false_positives() {
        let exclusions = vec![
            r"D:\Workspace\OpenSource".to_owned(),
            r"C:/Users/Dev/Projects/".to_owned(),
        ];
        assert!(is_path_excluded(
            Path::new(r"D:\Workspace\OpenSource"),
            &exclusions
        ));
        assert!(is_path_excluded(
            Path::new(r"\\?\D:\Workspace\OpenSource\gpui-glint"),
            &exclusions
        ));
        assert!(is_path_excluded(
            Path::new(r"d:/workspace/opensource/gpui-glint"),
            &exclusions
        ));
        assert!(is_path_excluded(
            Path::new(r"C:\Users\Dev\Projects\app"),
            &exclusions
        ));
        assert!(!is_path_excluded(
            Path::new(r"D:\Workspace\OpenSource2\repo"),
            &exclusions
        ));
        assert!(!is_path_excluded(
            Path::new(r"E:\Other\repo"),
            &exclusions
        ));
    }

    #[test]
    fn add_exclusion_script_escapes_single_quotes_and_strips_verbatim_prefix() {
        let script = build_add_exclusion_script(&[PathBuf::from(r"\\?\D:\Work's\gpui-glint")]);
        assert!(script.contains("Add-MpPreference -ExclusionPath 'D:\\Work''s\\gpui-glint'"));
    }

    #[test]
    fn parse_probe_output_extracts_rtp_and_exclusions() {
        let out = "RTP=True\r\nEXCL=D:\\Workspace\r\nEXCL=C:\\Code\\App\r\n";
        let probe = parse_probe_output(out).unwrap();
        assert!(probe.real_time_enabled);
        assert!(!probe.exclusions_restricted);
        assert_eq!(
            probe.exclusions,
            vec!["D:\\Workspace".to_owned(), "C:\\Code\\App".to_owned()]
        );
    }

    #[test]
    fn parse_probe_output_detects_windows_11_restricted_exclusions() {
        let out = "RTP=True\r\nEXCL=N/A: Must be an administrator to view exclusions\r\n";
        let probe = parse_probe_output(out).unwrap();
        assert!(probe.real_time_enabled);
        assert!(probe.exclusions_restricted);
        assert!(probe.exclusions.is_empty());
    }

    #[test]
    fn utf16le_base64_encoding_matches_powershell_expected_bytes() {
        let encoded = encode_powershell_utf16le_base64("hi");
        assert_eq!(encoded, "aABpAA==");
    }
}
