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

## Build & Verification (Windows)

- Load the MSVC toolchain before running Cargo:
  ```powershell
  . .\packaging\windows\msvc.ps1; cargo check -p glint-workbench
  ```
- Keep changes warning-free (`cargo check -p glint-workbench` and relevant crate tests such as `cargo test -p glint-web --features webview`).
