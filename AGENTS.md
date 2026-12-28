# gpui-glint Engineering Guidelines

## GPUI Rendering & Layout Conventions

1. **Rounded Corners & Border Clipping (`overflow_hidden()` is Rectangular)**
   - GPUI (`gpui-ce`) clips `overflow_hidden()` to an axis-aligned rectangle rather than `border_radius`. Opaque square children (headers, hover rows, `CodeCard`, `DataTable`) painted inside a `.rounded().border_1()` container will bleed over the four curved corners and create notched/jagged borders.
   - **Rule**: Prefer `gpui_glint::components::RoundedCard` (or append `rounded_corners_mask(radius, outer_bg, border_rgba)` as the last child of a `relative()` container; for full-page JetBrains Islands panes, use `island_corners(theme)`).
   - When authoring a lightweight rounded container without `RoundedCard`, never paint an unrounded `.bg(...)` on first/last children — let the parent background show through or match the inner radius (`radius - 1px`).

2. **`ResizableDivider` Axis Semantics**
   - `ResizableDivider::horizontal(id)` renders a vertical hairline (`w(5px).h_full()`, `ResizeLeftRight`) for **left–right** split panes inside a horizontal `flex()` row.
   - `ResizableDivider::vertical(id)` renders a horizontal hairline (`h(5px).w_full()`, `ResizeUpDown`) for **top–bottom** split panes inside a `flex_col()`. Never place `ResizableDivider::vertical` inside a horizontal `flex()` row (its `w_full().flex_shrink_0()` collapses sibling `flex_1()` panes to `0px`).

3. **Paths & Cross-Platform Display**
   - Always format user-facing filesystem paths via `gpui_glint::paths::{display_path, display_full_path, display_relative_path}` so Windows verbatim prefixes (`\\?\`, `\\?\UNC\`, `//?/`) are stripped consistently without mutating remote URIs or stored I/O targets.

4. **WebView2 & Plugins (`glint-web`)**
   - Native WebView2 child HWNDs render above GPUI DOM layers on Windows. Floating menus over WebViews should use independent `gpui::WindowKind::PopUp` windows or hide the WebView via `has_overlay()`.
   - Injected `web.tweak` JS scripts on sites with Trusted Types CSP (e.g. Gemini) must avoid `innerHTML` and use `createElement` / `createElementNS` / `textContent`.

## GPUI View & Module Architecture

Full specification: `docs/architecture.md`. Follow the four-layer unidirectional architecture (**L1 Shell/Coordinator → L2 Feature View → L3 Domain/Service → L4 Foundation/UI Kit**) and layer-evident naming:

1. **Layer-Evident Naming Rules**
   - **L1 Shell/Coordinator**: `workbench.rs`, `shell_ui.rs`, `hosting.rs`, `theme_ui.rs`, `commands.rs` (`*Workbench`, `HostShell`, `HostStatus`, `Page`). Thin routing, persistence, and cross-module coordination only.
   - **L2 Feature View**: `<feature>_ui/` or `<feature>_ui.rs` (**must end with `_ui`**). Export `<Feature>View`, `<Feature>Sidebar`, `<Feature>Dialog`, `<Feature>Panel`, `<Feature>Event` (never new `State` + `impl Workbench`); keep form drafts private as `pub(super) *Input`. Submodule roles: `mod.rs`, `views.rs` / `<area>_view.rs`, `dialog.rs`, `ops.rs` / `listener.rs`, `tests.rs`. Method prefixes: `set_*`/`reset_*`/`select_*` (push down), `has_unsaved_*`/`*_drafts`/`*_busy`/`running_*` (queries), `stop_*`/`cancel_*` (lifecycle), `render_*` (internal rendering).
   - **L3 Domain/Service**: `<domain>.rs`, `<domain>_service/`, `storage.rs` (**never `_ui`**). Pure Rust only — **zero `use gpui`** and no `View`/`Dialog`/`Input` types.
   - **L4 Foundation/UI Kit (`gpui-glint`)**: `src/components/<widget>.rs`, `src/theme/`, `src/paths.rs`. Generic widget names only — **zero business prefixes** (`Proxy*`, `OAuth*`, `Env*`, `Mcp*`, `Request*`).

2. **Independent `Entity<T> + Render + EventEmitter` over `impl Workbench` Splitting**
   - Do not treat physical file splitting of `impl Workbench` methods as architectural decoupling. New pages, sidebars, and self-contained dialogs must be standalone GPUI entities mounted via `.child(self.feature.clone())`.
   - Reference implementations: `crates/glint-api/src/proxy_ui/` (`ProxyView` + `ProxySidebar` + `ProxyEvent`), `crates/glint-api/src/mcp_history_ui/` (`McpHistoryView` + `McpHistorySidebar` + `McpHistoryEvent`), and `crates/glint-api/src/curl_ui.rs` (`CurlImportDialog` + `CurlImportEvent`).

3. **Unidirectional Data Flow, Re-Entrant Borrow Safety & Lifecycle**
   - **Never** read or update the parent host (`Workbench`) from inside a child `Entity`'s `Render::render` (causes GPUI re-entrant borrow panics). Push state down via explicit setters (`set_theme`, `reset_profiles`, `set_bound_environments`, `set_host_status`) and emit events up via `EventEmitter<*Event>`.
   - **Paired Sidebar & Main View**: Keep all state in `Entity<FeatureView>` and wrap a thin `Entity<FeatureSidebar>` holding `view: Entity<FeatureView>` + `cx.observe(&view, |_, _, cx| cx.notify())`, delegating `Render::render` to `self.view.update(cx, |v, cx| v.render_sidebar(cx))`.
   - Keep cross-module controls in the module that renders them (e.g., per-environment proxy binding selects belong in `environment_ui`), keep app-scoped services (e.g., `mcp_server`) on the host, and explicitly stop child-owned services (e.g., `stop_all_services`) before workspace replacement (`*self = next`).
   - In GPUI tests verifying `EventEmitter` side effects on the host, run `child.update(window, ...)` in a separate call before asserting host state in `host.update(window, ...)`.

## Build & Verification (Windows)

- Load the MSVC toolchain before running Cargo:
  ```powershell
  . .\packaging\windows\msvc.ps1; cargo check -p glint-workbench
  ```
- Keep changes warning-free (`cargo check -p glint-workbench` and relevant crate tests such as `cargo test -p glint-web --features webview`).
