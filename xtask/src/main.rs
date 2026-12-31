use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    error::Error,
    fs,
    path::Path,
    process::Command,
};
use syn::{Item, visit::Visit};
use walkdir::WalkDir;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Default)]
struct Audit {
    findings: BTreeSet<String>,
    host_fields: BTreeMap<String, usize>,
    host_impls: BTreeMap<String, usize>,
}

fn main() -> Result<()> {
    if env::args().skip(1).ne(["arch-check"]) {
        return Err("usage: cargo xtask arch-check".into());
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let metadata = Command::new(env!("CARGO"))
        .current_dir(root)
        .args(["metadata", "--locked", "--no-deps", "--format-version=1"])
        .output()?;
    if !metadata.status.success() {
        return Err(String::from_utf8_lossy(&metadata.stderr)
            .into_owned()
            .into());
    }
    let workspace: serde_json::Value = serde_json::from_slice(&metadata.stdout)?;
    let mut audit = Audit::default();
    for package in workspace["packages"].as_array().unwrap() {
        let name = package["name"].as_str().unwrap();
        if name == "xtask" {
            continue;
        }
        for dep in package["dependencies"].as_array().unwrap() {
            if dep["kind"].is_null() && dep["path"].is_string() {
                audit.dependency(name, dep["name"].as_str().unwrap());
            }
        }
        for target in package["targets"].as_array().unwrap() {
            let is_bin = target["kind"]
                .as_array()
                .is_some_and(|kinds| kinds.iter().any(|k| k == "bin"));
            if is_bin {
                audit.binary(name, target["name"].as_str().unwrap());
            }
        }
        let src = Path::new(package["manifest_path"].as_str().unwrap()).with_file_name("src");
        for file in WalkDir::new(&src) {
            let file = file?;
            let path = file.path();
            if path.extension().is_some_and(|ext| ext == "rs") && file.file_type().is_file() {
                let relative = path
                    .strip_prefix(&src)?
                    .to_string_lossy()
                    .replace('\\', "/");
                audit.source(name, &relative, &fs::read_to_string(path)?)?;
            }
        }
    }
    let baseline = include_str!("../architecture-baseline.txt");
    let new = audit.regressions(baseline);
    if !new.is_empty() {
        for finding in &new {
            eprintln!("+ {finding}");
        }
        return Err(format!(
            "{} architecture violations (see docs/architecture.md)",
            new.len()
        )
        .into());
    }
    println!("Architecture check passed");
    Ok(())
}

const BUSINESS_PREFIXES: &[&str] = &["Proxy", "OAuth", "Env", "Mcp", "Request"];

fn host(name: &str) -> bool {
    name.ends_with("Workspace") || name.ends_with("Workbench") || name == "ApiView"
}

impl Audit {
    fn binary(&mut self, package: &str, target_name: &str) {
        // Only glint-workbench ships a desktop GUI binary; non-GUI helper/CLI/server
        // tools remain allowed explicitly.
        let allowed = matches!(
            (package, target_name),
            ("glint-workbench", "glint-workbench")
                | ("glint-vault", "glint-vault-host")
                | ("glint-plugin-cli", "glint-pluginctl")
                | ("glint-plugin-server", "glint-plugin-server")
        );
        if !allowed {
            self.findings
                .insert(format!("standalone-bin {package} {target_name}"));
        }
    }

    fn dependency(&mut self, from: &str, to: &str) {
        if from == "glint-workbench" || to == "glint-runtime" {
            return;
        }
        if from == "glint-api" && to == "glint-http" {
            return;
        }
        // UI features contribute to the platform. Foundation crates stay below it.
        if to == "glint-platform"
            && !matches!(
                from,
                "gpui-glint"
                    | "glint-runtime"
                    | "glint-http"
                    | "glint-plugin"
                    | "glint-plugin-registry"
            )
        {
            return;
        }
        if to == "gpui-glint"
            && !matches!(
                from,
                "glint-runtime" | "glint-http" | "glint-plugin" | "glint-plugin-registry"
            )
        {
            return;
        }
        self.findings.insert(format!("dependency {from} -> {to}"));
    }

    fn source(&mut self, package: &str, path: &str, source: &str) -> Result<()> {
        let module = path.trim_end_matches(".rs");
        if module
            .split('/')
            .any(|s| s == "tests" || s.ends_with("_tests"))
        {
            return Ok(());
        }
        let toolkit = package == "gpui-glint";
        let ui = module.split('/').any(|s| s.ends_with("_ui"));
        let domain = matches!(
            package,
            "glint-runtime" | "glint-http" | "glint-plugin" | "glint-plugin-registry"
        ) || (!toolkit
            && !ui
            && module.split('/').any(|s| {
                matches!(
                    s,
                    "domain" | "model" | "storage" | "database" | "repository" | "runner"
                ) || s.ends_with("_service")
            }));
        // Avoid parsing unrelated modules, especially large editor and parser implementations.
        let relevant = if toolkit {
            BUSINESS_PREFIXES.iter().any(|word| source.contains(word))
        } else {
            (domain && source.contains("gpui"))
                || ["Workspace", "Workbench", "ApiView", "Render"]
                    .iter()
                    .any(|word| source.contains(word))
        };
        if !relevant {
            return Ok(());
        }
        let file = syn::parse_file(source).map_err(|e| format!("{package}/src/{path}: {e}"))?;
        let location = format!("{package}/src/{path}");
        if domain {
            let mut check = UiUse::default();
            check.visit_file(&file);
            for reference in check.0 {
                self.findings
                    .insert(format!("domain-ui {location} {reference}"));
            }
        }
        for item in file.items {
            let ident = match &item {
                Item::Struct(s) => {
                    if host(&s.ident.to_string()) && s.fields.len() > 40 {
                        self.host_fields.insert(
                            format!("host-fields {location} {}", s.ident),
                            s.fields.len(),
                        );
                    }
                    &s.ident
                }
                Item::Enum(e) => &e.ident,
                Item::Trait(t) => &t.ident,
                Item::Type(t) => &t.ident,
                Item::Impl(i) if !toolkit => {
                    let syn::Type::Path(ty) = &*i.self_ty else {
                        continue;
                    };
                    let name = ty.path.segments.last().unwrap().ident.to_string();
                    if let Some((_, tr, _)) = &i.trait_ {
                        if tr.segments.last().unwrap().ident == "Render" && !ui && !host(&name) {
                            self.findings.insert(format!("ui-name {location} {name}"));
                        }
                    } else if host(&name) {
                        *self
                            .host_impls
                            .entry(format!("host-impls {package} {name}"))
                            .or_default() += 1;
                    }
                    continue;
                }
                _ => continue,
            };
            if toolkit
                && BUSINESS_PREFIXES
                    .iter()
                    .any(|p| ident.to_string().starts_with(p))
            {
                self.findings
                    .insert(format!("business-type {location} {ident}"));
            }
        }
        Ok(())
    }

    fn regressions(mut self, baseline: &str) -> Vec<String> {
        let accepted: BTreeSet<_> = baseline.lines().collect();
        self.findings.retain(|s| !accepted.contains(s.as_str()));
        let limits: BTreeMap<_, usize> = baseline
            .lines()
            .filter_map(|line| {
                let (key, value) = line.rsplit_once(' ')?;
                Some((key, value.parse().ok()?))
            })
            .collect();
        for (key, count) in self.host_impls.into_iter().chain(self.host_fields) {
            if count > limits.get(key.as_str()).copied().unwrap_or(1) {
                self.findings.insert(format!("{key} {count}"));
            }
        }
        self.findings.into_iter().collect()
    }
}

#[derive(Default)]
struct UiUse(BTreeSet<&'static str>);

impl UiUse {
    fn check(&mut self, root: &syn::Ident, module: Option<&syn::Ident>) {
        if root == "gpui_glint" && module.is_some_and(|m| m == "paths" || m == "process") {
            return;
        }
        for name in ["gpui", "gpui_glint", "gpui_platform", "glint_platform"] {
            if root == name {
                self.0.insert(name);
            }
        }
    }
}

impl<'ast> Visit<'ast> for UiUse {
    fn visit_item_mod(&mut self, module: &'ast syn::ItemMod) {
        if module.ident != "tests" {
            syn::visit::visit_item_mod(self, module);
        }
    }
    fn visit_path(&mut self, path: &'ast syn::Path) {
        if let Some(first) = path.segments.first() {
            self.check(&first.ident, path.segments.get(1).map(|s| &s.ident));
        }
        syn::visit::visit_path(self, path);
    }

    fn visit_use_tree(&mut self, tree: &'ast syn::UseTree) {
        use syn::UseTree;
        match tree {
            UseTree::Path(p) => self.check(
                &p.ident,
                match p.tree.as_ref() {
                    UseTree::Path(sub) => Some(&sub.ident),
                    UseTree::Name(sub) => Some(&sub.ident),
                    UseTree::Rename(sub) => Some(&sub.ident),
                    _ => None,
                },
            ),
            UseTree::Name(n) => self.check(&n.ident, None),
            UseTree::Rename(r) => self.check(&r.ident, None),
            UseTree::Group(_) => syn::visit::visit_use_tree(self, tree),
            UseTree::Glob(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dependency_direction_and_exact_exceptions() {
        let mut audit = Audit::default();
        audit.dependency("glint-workbench", "glint-agent");
        audit.dependency("glint-agent", "gpui-glint");
        audit.dependency("glint-agent", "glint-api");
        audit.dependency("glint-api", "glint-agent");
        audit.dependency("glint-runtime", "gpui-glint");
        assert_eq!(
            audit.regressions("dependency glint-api -> glint-agent"),
            [
                "dependency glint-agent -> glint-api",
                "dependency glint-runtime -> gpui-glint"
            ]
        );
    }

    #[test]
    fn platform_contracts_do_not_reverse_feature_or_toolkit_dependencies() {
        let mut audit = Audit::default();
        audit.dependency("glint-api", "glint-platform");
        audit.dependency("glint-platform", "gpui-glint");
        audit.dependency("glint-platform", "glint-api");
        audit.dependency("gpui-glint", "glint-platform");
        assert_eq!(
            audit.regressions(""),
            [
                "dependency glint-platform -> glint-api",
                "dependency gpui-glint -> glint-platform"
            ]
        );
    }

    #[test]
    fn workbench_core_cannot_depend_on_feature_crates() {
        let mut audit = Audit::default();
        audit.dependency("glint-workbench", "glint-workbench-core");
        audit.dependency("glint-workbench-core", "glint-platform");
        audit.dependency("glint-workbench-core", "gpui-glint");
        audit.dependency("glint-workbench-core", "glint-api");
        audit.dependency("glint-workbench-core", "glint-agent");
        audit.dependency("glint-workbench-core", "glint-mdeditor");
        assert_eq!(
            audit.regressions(""),
            [
                "dependency glint-workbench-core -> glint-agent",
                "dependency glint-workbench-core -> glint-api",
                "dependency glint-workbench-core -> glint-mdeditor"
            ]
        );
    }

    #[test]
    fn http_engine_is_headless_and_only_consumes_runtime() {
        let mut audit = Audit::default();
        audit.dependency("glint-api", "glint-http");
        audit.dependency("glint-http", "glint-runtime");
        audit.dependency("glint-http", "gpui-glint");
        audit.dependency("glint-http", "glint-platform");
        audit.dependency("glint-http", "glint-api");
        assert_eq!(
            audit.regressions(""),
            [
                "dependency glint-http -> glint-api",
                "dependency glint-http -> glint-platform",
                "dependency glint-http -> gpui-glint"
            ]
        );
    }

    #[test]
    fn api_root_remains_subject_to_host_limits() {
        let mut audit = Audit::default();
        audit
            .source("glint-api", "api_ui.rs", "impl ApiView {} impl ApiView {}")
            .unwrap();
        assert_eq!(audit.regressions(""), ["host-impls glint-api ApiView 2"]);
    }

    #[test]
    fn detect_imports_and_paths_in_service_submodules() {
        let mut audit = Audit::default();
        audit
            .source(
                "app",
                "jobs_service/mod.rs",
                r#"
            use glint_platform::NavEntry;
            use gpui as ui;
            use gpui_glint::paths::display_path;
            type Theme = gpui_glint::theme::ThemePreset;
            mod tests { use gpui_platform::test; }
        "#,
            )
            .unwrap();
        audit
            .source(
                "app",
                "model.rs",
                r#"use gpui_glint::process::background_command; const LABEL: &str = "gpui"; // use gpui::App;"#,
            )
            .unwrap();
        audit
            .source("app", "jobs_ui/model.rs", "use gpui::App;")
            .unwrap();
        assert_eq!(
            audit.regressions("domain-ui app/src/jobs_service/mod.rs gpui_glint"),
            [
                "domain-ui app/src/jobs_service/mod.rs glint_platform",
                "domain-ui app/src/jobs_service/mod.rs gpui"
            ]
        );
    }

    #[test]
    fn check_render_paths_and_business_type_names() {
        let mut audit = Audit::default();
        let render = "impl gpui::Render for EditorView {}";
        audit.source("app", "editor_ui/views.rs", render).unwrap();
        audit.source("app", "editor_ui.rs", render).unwrap();
        audit.source("app", "editor.rs", render).unwrap();
        audit
            .source(
                "gpui-glint",
                "components/card.rs",
                "pub struct Card; pub enum OAuthState {}",
            )
            .unwrap();
        assert_eq!(
            audit.regressions(""),
            [
                "business-type gpui-glint/src/components/card.rs OAuthState",
                "ui-name app/src/editor.rs EditorView"
            ]
        );
    }

    #[test]
    fn host_limits_allow_reductions_but_reject_growth() {
        let fields: String = (0..41).map(|i| format!("f{i}: u8,")).collect();
        let mut audit = Audit::default();
        audit
            .source(
                "app",
                "lib.rs",
                &format!("struct Workspace {{ {fields} }} impl Workspace {{}}"),
            )
            .unwrap();
        audit
            .source("app", "view.rs", "impl crate::Workspace {}")
            .unwrap();
        assert_eq!(
            audit
                .regressions("host-fields app/src/lib.rs Workspace 42\nhost-impls app Workspace 1"),
            ["host-impls app Workspace 2"]
        );
    }
}
