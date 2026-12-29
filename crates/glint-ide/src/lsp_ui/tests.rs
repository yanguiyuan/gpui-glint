use super::info_popup::{format_link_display_label, infer_language_from_path};
use super::popups::extract_identifier_at;
use super::{LspInfoPopup, LspView};
use crate::lsp::{DiagnosticItem, DiagnosticSeverity};
use gpui_glint::theme::ThemePreset;

#[test]
fn infer_language_handles_common_extensions() {
    assert_eq!(infer_language_from_path("src/main.rs"), "rust");
    assert_eq!(infer_language_from_path("cmd/app/main.GO"), "go");
    assert_eq!(infer_language_from_path("web/index.tsx"), "typescript");
    assert_eq!(infer_language_from_path("README.unknown"), "text");
}

#[test]
fn format_link_display_label_formats_pkg_go_dev_and_fallback() {
    assert_eq!(
        format_link_display_label("`fmt.Println` on pkg.go.dev", "https://pkg.go.dev/fmt"),
        "pkg.go.dev 的 `fmt.Println`"
    );
    assert_eq!(
        format_link_display_label("   ", "https://example.com/doc"),
        "https://example.com/doc"
    );
}

#[test]
fn extract_identifier_at_finds_word_around_cursor() {
    let src = "fn open_commit_tab(id: String) {}";
    assert_eq!(
        extract_identifier_at(src, 3).as_deref(),
        Some("open_commit_tab")
    );
    assert_eq!(
        extract_identifier_at(src, 18).as_deref(),
        Some("open_commit_tab")
    );
    assert_eq!(extract_identifier_at(src, 31), None);
}

#[test]
fn lsp_view_initial_state_and_auto_diagnostics() {
    let mut view = LspView::new(ThemePreset::Moonstone);
    assert!(!view.is_problems_open());
    assert!(!view.has_active_overlay());
    assert!(!view.is_blocking_auto_hover());
    assert_eq!(view.diagnostic_counts(), (0, 0));

    view.info_popup = Some(LspInfoPopup {
        title: "问题详情".to_owned(),
        package: None,
        signature_lang: None,
        signature_code: None,
        diagnostics: vec![DiagnosticItem {
            line: 10,
            column: 4,
            end_line: 10,
            end_column: 12,
            severity: DiagnosticSeverity::Error,
            message: "undefined: foo".to_owned(),
            source: Some("gopls".to_owned()),
        }],
        doc_blocks: Vec::new(),
        links: Vec::new(),
        fallback_body: None,
        anchor: None,
        symbol: None,
        auto_triggered: true,
    });
    assert!(view.has_active_overlay());
    assert_eq!(view.auto_triggered_diagnostics().len(), 1);
}
