use crate::{Manifest, Plugin, PluginError};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

pub type ManifestValidator = Arc<dyn Fn(&Manifest) -> Result<(), PluginError> + Send + Sync>;

/// Root application data directory shared by plugins, plugin registry, and legacy API DB.
pub fn data_dir() -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os("GLINT_PLUGIN_DATA_DIR") {
        return Ok(dir.into());
    }
    if let Some(db_path) = std::env::var_os("GLINT_API_DB_PATH") {
        let p = PathBuf::from(db_path);
        if let Some(parent) = p.parent().filter(|parent| !parent.as_os_str().is_empty()) {
            return Ok(parent.to_path_buf());
        }
    }
    #[cfg(target_os = "windows")]
    {
        let base = std::env::var_os("LOCALAPPDATA")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .ok_or("无法确定 Windows 用户数据目录：LOCALAPPDATA 和 USERPROFILE 均未设置")?;
        Ok(base.join("Glint API"))
    }
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var_os("HOME").ok_or("无法确定用户数据目录")?;
        Ok(PathBuf::from(home).join("Library/Application Support/Glint API"))
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let home = std::env::var_os("HOME").ok_or("无法确定用户数据目录")?;
        Ok(std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(home).join(".local/share"))
            .join("glint-api"))
    }
}

pub fn plugins_directory() -> Result<PathBuf, String> {
    Ok(data_dir()?.join("plugins"))
}

pub fn registry_store() -> Result<glint_plugin_registry::PluginStore, String> {
    glint_plugin_registry::PluginStore::new(data_dir()?.join("plugin-registry"))
}

pub fn load_catalog(
    bundled: &[Plugin],
    validator: &dyn Fn(&Manifest) -> Result<(), PluginError>,
) -> (Vec<Plugin>, Vec<String>) {
    let mut plugins = bundled.to_vec();
    let mut errors = Vec::new();
    if let Ok(directory) = plugins_directory()
        && let Ok(entries) = std::fs::read_dir(directory)
    {
        let mut entries: Vec<_> = entries
            .flatten()
            .filter(|e| {
                e.file_type().is_ok_and(|t| t.is_dir())
                    && e.path().join("glint-plugin.json").is_file()
            })
            .collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries.into_iter().take(100) {
            match Plugin::load(&entry.path()).and_then(|p| {
                validator(&p.manifest)?;
                Ok(p)
            }) {
                Ok(plugin) if !plugins.iter().any(|p| p.manifest.id == plugin.manifest.id) => {
                    plugins.push(plugin)
                }
                _ => errors.push("有插件清单无效、ID 重复或声明了不支持的权限".into()),
            }
        }
    }
    if let Ok(store) = registry_store() {
        match store.installed() {
            Ok(records) => {
                for record in records {
                    match store.load(&record).and_then(|plugin| {
                        validator(&plugin.manifest).map_err(|e| e.to_string())?;
                        Ok(plugin)
                    }) {
                        Ok(plugin) => plugins.push(plugin),
                        Err(_) => errors.push("有远程插件损坏或与当前应用不兼容".into()),
                    }
                }
            }
            Err(_) => errors.push("无法读取已安装远程插件".into()),
        }
    }
    (plugins, errors)
}

pub fn local_plugin_directory(plugin: &Plugin, bundled_ids: &[String]) -> Option<PathBuf> {
    if plugin.origin.is_some() || bundled_ids.iter().any(|id| id == &plugin.manifest.id) {
        return None;
    }
    let root = plugins_directory().ok()?;
    let candidate = root.join(sanitize_plugin_dir_name(&plugin.manifest.id));
    if Plugin::load(&candidate).is_ok_and(|loaded| loaded.manifest.id == plugin.manifest.id) {
        return Some(candidate);
    }
    let entries = std::fs::read_dir(&root).ok()?;
    for entry in entries.flatten() {
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let path = entry.path();
        if Plugin::load(&path).is_ok_and(|loaded| loaded.manifest.id == plugin.manifest.id) {
            return Some(path);
        }
    }
    None
}

fn sanitize_plugin_dir_name(plugin_id: &str) -> String {
    let sanitized: String = plugin_id
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    if sanitized.is_empty() || sanitized == "." || sanitized == ".." {
        "local-plugin".into()
    } else {
        sanitized
    }
}

fn copy_plugin_dir_recursive(source: &Path, dest: &Path, depth: usize) -> Result<(), String> {
    if depth > 8 {
        return Err("插件目录嵌套层级过深，已中止安装".into());
    }
    std::fs::create_dir_all(dest).map_err(|e| format!("无法创建插件目录：{e}"))?;
    let entries = std::fs::read_dir(source).map_err(|e| format!("无法读取插件目录：{e}"))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("读取插件文件失败：{e}"))?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if matches!(name_str.as_ref(), ".git" | "node_modules" | "target") {
            continue;
        }
        let file_type = entry
            .file_type()
            .map_err(|e| format!("无法读取文件类型：{e}"))?;
        if file_type.is_symlink() {
            continue;
        }
        let src_path = entry.path();
        let dst_path = dest.join(&name);
        if file_type.is_dir() {
            copy_plugin_dir_recursive(&src_path, &dst_path, depth + 1)?;
        } else if file_type.is_file() {
            std::fs::copy(&src_path, &dst_path)
                .map_err(|e| format!("复制插件文件 {} 失败：{e}", name_str))?;
        }
    }
    Ok(())
}

pub fn install_local_plugin(
    source: &Path,
    bundled_ids: &[String],
    validator: &dyn Fn(&Manifest) -> Result<(), PluginError>,
) -> Result<Plugin, String> {
    let target_root = plugins_directory()?;
    install_local_plugin_into(source, &target_root, bundled_ids, validator)
}

pub fn install_local_plugin_into(
    source: &Path,
    target_root: &Path,
    bundled_ids: &[String],
    validator: &dyn Fn(&Manifest) -> Result<(), PluginError>,
) -> Result<Plugin, String> {
    let source_dir = if source.is_file()
        && source
            .file_name()
            .is_some_and(|name| name == "glint-plugin.json")
    {
        source.parent().ok_or("无法确定插件所在目录")?.to_path_buf()
    } else if source.is_dir() {
        source.to_path_buf()
    } else {
        return Err("请选择包含 glint-plugin.json 的插件目录".into());
    };
    if !source_dir.join("glint-plugin.json").is_file() {
        return Err("所选目录中未找到 glint-plugin.json".into());
    }
    let plugin = Plugin::load(&source_dir)
        .and_then(|plugin| {
            validator(&plugin.manifest)?;
            Ok(plugin)
        })
        .map_err(|e| format!("插件清单或脚本校验失败：{e}"))?;
    if bundled_ids.iter().any(|id| id == &plugin.manifest.id) {
        return Err(format!("插件 ID「{}」与内置插件冲突", plugin.manifest.id));
    }
    std::fs::create_dir_all(target_root).map_err(|e| format!("无法创建本地插件目录：{e}"))?;
    let dest_dir = target_root.join(sanitize_plugin_dir_name(&plugin.manifest.id));
    let same_dir = match (
        std::fs::canonicalize(&source_dir),
        std::fs::canonicalize(&dest_dir),
    ) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    if !same_dir {
        if let Ok(entries) = std::fs::read_dir(target_root) {
            for entry in entries.flatten() {
                if !entry.file_type().is_ok_and(|t| t.is_dir()) {
                    continue;
                }
                let path = entry.path();
                if path == dest_dir
                    || Plugin::load(&path)
                        .is_ok_and(|existing| existing.manifest.id == plugin.manifest.id)
                {
                    let _ = std::fs::remove_dir_all(&path);
                }
            }
        }
        copy_plugin_dir_recursive(&source_dir, &dest_dir, 0)?;
    }
    Plugin::load(&dest_dir)
        .and_then(|loaded| {
            validator(&loaded.manifest)?;
            Ok(loaded)
        })
        .map_err(|e| format!("安装后校验插件失败：{e}"))
}

pub fn uninstall_local_plugin(plugin_id: &str) -> Result<(), String> {
    let target_root = plugins_directory()?;
    uninstall_local_plugin_from(plugin_id, &target_root)
}

pub fn uninstall_local_plugin_from(plugin_id: &str, target_root: &Path) -> Result<(), String> {
    let mut removed = false;
    if let Ok(entries) = std::fs::read_dir(target_root) {
        for entry in entries.flatten() {
            if !entry.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let path = entry.path();
            if Plugin::load(&path).is_ok_and(|plugin| plugin.manifest.id == plugin_id) {
                std::fs::remove_dir_all(&path).map_err(|e| format!("移除本地插件目录失败：{e}"))?;
                removed = true;
            }
        }
    }
    if removed {
        Ok(())
    } else {
        Err("未在本地插件目录中找到该插件".into())
    }
}
