//! Windows per-user Markdown (.md / .markdown / .mdown / .mkd) file association helpers.
//!
//! Registers `GlintWorkbench.Markdown` under `HKCU\Software\Classes` and
//! `HKCU\Software\RegisteredApplications` (no admin privileges required), so
//! Explorer "Open with" and Windows Default Apps recognize Glint Workbench.

#![cfg_attr(not(target_os = "windows"), allow(dead_code))]

use std::path::Path;

pub const PROG_ID: &str = "GlintWorkbench.Markdown";
pub const APP_NAME: &str = "Glint Workbench";
pub const APP_DESCRIPTION: &str = "Glint Workbench Markdown Editor";
pub const MARKDOWN_EXTENSIONS: &[&str] = &[".md", ".markdown", ".mdown", ".mkd"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryEntry {
    pub key: String,
    pub value_name: Option<String>,
    pub value_data: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegisterOutcome {
    /// Registered and ready to open `.md` files immediately.
    Registered,
    /// Registered in Windows Default Apps, and another app currently holds a
    /// Windows-protected `UserChoice` hash so Settings was opened for 1-click confirmation.
    RegisteredNeedsUserChoice,
}

/// Builds the complete HKCU registry entry plan for a given executable path.
pub fn build_registration_entries(exe_path: &Path) -> Vec<RegistryEntry> {
    let exe = exe_path.to_string_lossy().into_owned();
    let exe_name = exe_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "glint-workbench.exe".to_owned());
    let icon = format!("{exe},0");
    let open_command = format!("\"{exe}\" \"%1\"");
    let app_key = format!(r"HKCU\Software\Classes\Applications\{exe_name}");
    let cap_key = format!(r"HKCU\Software\{APP_NAME}\Capabilities");

    let mut entries = vec![
        RegistryEntry {
            key: format!(r"HKCU\Software\Classes\{PROG_ID}"),
            value_name: None,
            value_data: "Markdown Document".to_owned(),
        },
        RegistryEntry {
            key: format!(r"HKCU\Software\Classes\{PROG_ID}\DefaultIcon"),
            value_name: None,
            value_data: icon.clone(),
        },
        RegistryEntry {
            key: format!(r"HKCU\Software\Classes\{PROG_ID}\shell\open\command"),
            value_name: None,
            value_data: open_command.clone(),
        },
        RegistryEntry {
            key: app_key.clone(),
            value_name: Some("FriendlyAppName".to_owned()),
            value_data: APP_NAME.to_owned(),
        },
        RegistryEntry {
            key: format!(r"{app_key}\DefaultIcon"),
            value_name: None,
            value_data: icon,
        },
        RegistryEntry {
            key: format!(r"{app_key}\shell\open\command"),
            value_name: None,
            value_data: open_command,
        },
        RegistryEntry {
            key: cap_key.clone(),
            value_name: Some("ApplicationName".to_owned()),
            value_data: APP_NAME.to_owned(),
        },
        RegistryEntry {
            key: cap_key.clone(),
            value_name: Some("ApplicationDescription".to_owned()),
            value_data: APP_DESCRIPTION.to_owned(),
        },
        RegistryEntry {
            key: r"HKCU\Software\RegisteredApplications".to_owned(),
            value_name: Some(APP_NAME.to_owned()),
            value_data: format!(r"Software\{APP_NAME}\Capabilities"),
        },
    ];

    for ext in MARKDOWN_EXTENSIONS {
        entries.push(RegistryEntry {
            key: format!(r"HKCU\Software\Classes\{ext}"),
            value_name: None,
            value_data: PROG_ID.to_owned(),
        });
        entries.push(RegistryEntry {
            key: format!(r"HKCU\Software\Classes\{ext}\OpenWithProgids"),
            value_name: Some(PROG_ID.to_owned()),
            value_data: String::new(),
        });
        entries.push(RegistryEntry {
            key: format!(r"{app_key}\SupportedTypes"),
            value_name: Some((*ext).to_owned()),
            value_data: String::new(),
        });
        entries.push(RegistryEntry {
            key: format!(r"{cap_key}\FileAssociations"),
            value_name: Some((*ext).to_owned()),
            value_data: PROG_ID.to_owned(),
        });
    }

    entries
}

#[cfg(target_os = "windows")]
pub fn register_current_exe(open_settings_if_locked: bool) -> Result<RegisterOutcome, String> {
    let exe = std::env::current_exe().map_err(|e| format!("无法获取当前程序路径：{e}"))?;
    let entries = build_registration_entries(&exe);
    for entry in entries {
        reg_add(&entry)?;
    }
    notify_shell_assoc_changed();
    if has_other_user_choice(".md") {
        if open_settings_if_locked {
            open_windows_default_apps();
        }
        Ok(RegisterOutcome::RegisteredNeedsUserChoice)
    } else {
        Ok(RegisterOutcome::Registered)
    }
}

#[cfg(target_os = "windows")]
pub fn unregister_current_exe() -> Result<(), String> {
    let exe_name = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "glint-workbench.exe".to_owned());

    let _ = reg_delete_key(&format!(r"HKCU\Software\Classes\{PROG_ID}"));
    let _ = reg_delete_key(&format!(r"HKCU\Software\Classes\Applications\{exe_name}"));
    let _ = reg_delete_key(&format!(r"HKCU\Software\{APP_NAME}\Capabilities"));
    let _ = reg_delete_value(r"HKCU\Software\RegisteredApplications", APP_NAME);
    for ext in MARKDOWN_EXTENSIONS {
        let _ = reg_delete_value(&format!(r"HKCU\Software\Classes\{ext}\OpenWithProgids"), PROG_ID);
        if reg_query_default(&format!(r"HKCU\Software\Classes\{ext}")).as_deref() == Some(PROG_ID) {
            let _ = reg_delete_default(&format!(r"HKCU\Software\Classes\{ext}"));
        }
    }
    notify_shell_assoc_changed();
    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub fn register_current_exe(_open_settings_if_locked: bool) -> Result<RegisterOutcome, String> {
    Err("Windows 默认 .md 打开方式绑定仅支持在 Windows 平台执行。".to_owned())
}

#[cfg(not(target_os = "windows"))]
pub fn unregister_current_exe() -> Result<(), String> {
    Err("Windows 默认 .md 打开方式取消仅支持在 Windows 平台执行。".to_owned())
}

#[cfg(target_os = "windows")]
fn reg_command() -> std::process::Command {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut cmd = std::process::Command::new("reg.exe");
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

#[cfg(target_os = "windows")]
fn reg_add(entry: &RegistryEntry) -> Result<(), String> {
    let mut cmd = reg_command();
    cmd.arg("add").arg(&entry.key);
    match &entry.value_name {
        Some(name) => {
            cmd.arg("/v").arg(name);
        }
        None => {
            cmd.arg("/ve");
        }
    }
    cmd.arg("/t")
        .arg("REG_SZ")
        .arg("/d")
        .arg(&entry.value_data)
        .arg("/f");
    let output = cmd
        .output()
        .map_err(|e| format!("无法调用 reg.exe 写入注册表：{e}"))?;
    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err(format!("写入注册表 {} 失败：{}", entry.key, stderr.trim()))
    }
}

#[cfg(target_os = "windows")]
fn reg_delete_key(key: &str) -> Result<(), String> {
    let output = reg_command()
        .args(["delete", key, "/f"])
        .output()
        .map_err(|e| e.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

#[cfg(target_os = "windows")]
fn reg_delete_value(key: &str, value: &str) -> Result<(), String> {
    let output = reg_command()
        .args(["delete", key, "/v", value, "/f"])
        .output()
        .map_err(|e| e.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

#[cfg(target_os = "windows")]
fn reg_delete_default(key: &str) -> Result<(), String> {
    let output = reg_command()
        .args(["delete", key, "/ve", "/f"])
        .output()
        .map_err(|e| e.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

#[cfg(target_os = "windows")]
fn reg_query_default(key: &str) -> Option<String> {
    let output = reg_command().args(["query", key, "/ve"]).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    stdout.lines().find_map(|line| {
        let parts: Vec<&str> = line.split("REG_SZ").collect();
        (parts.len() == 2).then(|| parts[1].trim().to_owned())
    })
}

#[cfg(target_os = "windows")]
fn has_other_user_choice(ext: &str) -> bool {
    let key = format!(
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{ext}\UserChoice"
    );
    let Ok(output) = reg_command()
        .args(["query", &key, "/v", "ProgId"])
        .output()
    else {
        return false;
    };
    if !output.status.success() {
        return false;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    stdout
        .lines()
        .find_map(|line| {
            let parts: Vec<&str> = line.split("REG_SZ").collect();
            (parts.len() == 2).then(|| parts[1].trim().to_owned())
        })
        .is_some_and(|prog_id| !prog_id.is_empty() && prog_id != PROG_ID)
}

#[cfg(target_os = "windows")]
fn notify_shell_assoc_changed() {
    use windows_sys::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, std::ptr::null(), std::ptr::null());
    }
}

#[cfg(target_os = "windows")]
fn open_windows_default_apps() {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let _ = std::process::Command::new("cmd.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .args([
            "/C",
            "start",
            "",
            "ms-settings:defaultapps?registeredAppUser=Glint%20Workbench",
        ])
        .spawn();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn registration_plan_covers_progid_capabilities_and_markdown_extensions() {
        let exe = PathBuf::from(r"C:\Users\demo\AppData\Local\Programs\Glint Workbench\glint-workbench.exe");
        let entries = build_registration_entries(&exe);

        assert!(entries.iter().any(|e| {
            e.key == r"HKCU\Software\Classes\GlintWorkbench.Markdown\shell\open\command"
                && e.value_name.is_none()
                && e.value_data
                    == r#""C:\Users\demo\AppData\Local\Programs\Glint Workbench\glint-workbench.exe" "%1""#
        }));
        assert!(entries.iter().any(|e| {
            e.key == r"HKCU\Software\RegisteredApplications"
                && e.value_name.as_deref() == Some("Glint Workbench")
                && e.value_data == r"Software\Glint Workbench\Capabilities"
        }));
        for ext in [".md", ".markdown", ".mdown", ".mkd"] {
            assert!(entries.iter().any(|e| {
                e.key == format!(r"HKCU\Software\Classes\{ext}\OpenWithProgids")
                    && e.value_name.as_deref() == Some(PROG_ID)
            }));
            assert!(entries.iter().any(|e| {
                e.key == r"HKCU\Software\Glint Workbench\Capabilities\FileAssociations"
                    && e.value_name.as_deref() == Some(ext)
                    && e.value_data == PROG_ID
            }));
        }
    }
}
