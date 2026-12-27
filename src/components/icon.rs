use crate::theme::ThemePreset;
use std::{
    borrow::Cow,
    hash::{Hash, Hasher},
    time::{Duration, Instant},
};

use gpui::{
    AnyElement, App, AssetSource, Bounds, Element, ElementId, GlobalElementId, InspectorElementId,
    InteractiveElement, IntoElement, LayoutId, ParentElement, Pixels, SharedString,
    StatefulInteractiveElement, Styled, Transformation, Window, div, px, radians, rgb, svg,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Calendar,
    Search,
    Settings,
    Plus,
    Pencil,
    Trash,
    Copy,
    Save,
    Upload,
    Download,
    Refresh,
    Shuffle,
    Play,
    More,
    Database,
    Table,
    Globe,
    Workflow,
    GitBranch,
    GitConflict,
    Pulse,
    Key,
    Box,
    Folders,
    Folder,
    FolderOpen,
    Compass,
    Clock,
    User,
    Users,
    MessageCircle,
    Radio,
    Sort,
    Filter,
    Close,
    ArrowLeft,
    ArrowRight,
    ArrowUp,
    ArrowDown,
    ChevronUp,
    ChevronDown,
    ChevronLeft,
    ChevronRight,
    Pause,
    Video,
    ImageGroup,
    File,
    Text,
    Link,
    ApiDoc,
    Script,
    Puzzle,
    Code,
    Markdown,
    Rust,
    Go,
    JavaScript,
    TypeScript,
    Python,
    Java,
    C,
    Cpp,
    Html,
    Css,
    Json,
    Shell,
    Sql,
    Yaml,
    Toml,
    Docker,
    Makefile,
    Tag,
    Star,
    Sparkles,
    Check,
    CheckCircle,
    HalfCircle,
    Seal,
    List,
    External,
    Eye,
    Sidebar,
    Expand,
    Collapse,
    Shield,
    Spinner,
    Grip,
    /// Magic wand: generates content from context (e.g. commit messages).
    Wand,
    /// Paper plane: sending requests or messages.
    Send,
    /// Pushpin: keeping floating overlays open.
    Pin,
    /// Notification bell.
    Bell,
    /// Clipboard with a checkmark: requirements, specs, or task tracking.
    ClipboardCheck,
    /// Layered task queue with a background progress clock: background tasks trigger.
    BackgroundTasks,
}

fn ascii_lower_stack<'a, const N: usize>(input: &str, buf: &'a mut [u8; N]) -> Option<&'a str> {
    let bytes = input.as_bytes();
    if bytes.len() > N || !bytes.is_ascii() {
        return None;
    }
    for (dst, &src) in buf.iter_mut().zip(bytes) {
        *dst = src.to_ascii_lowercase();
    }
    std::str::from_utf8(&buf[..bytes.len()]).ok()
}

fn starts_with_ignore_ascii_case(haystack: &str, prefix: &str) -> bool {
    haystack.len() >= prefix.len()
        && haystack.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

fn ends_with_ignore_ascii_case(haystack: &str, suffix: &str) -> bool {
    haystack.len() >= suffix.len()
        && haystack.as_bytes()[haystack.len() - suffix.len()..]
            .eq_ignore_ascii_case(suffix.as_bytes())
}

macro_rules! define_icon_assets {
    ($($pat:pat => $slug:literal),+ $(,)?) => {
        impl Icon {
            pub(super) const fn name(self) -> &'static str {
                match self {
                    $($pat => $slug,)+
                }
            }

            pub(super) const fn asset_path(self) -> &'static str {
                match self {
                    $($pat => concat!("glint-ui/icons/", $slug, ".svg"),)+
                }
            }
        }
    };
}

define_icon_assets! {
    Self::Calendar => "calendar",
    Self::Search => "search",
    Self::Settings => "settings",
    Self::Plus => "plus",
    Self::Pencil => "pencil",
    Self::Trash => "trash",
    Self::Copy => "copy",
    Self::Save => "save",
    Self::Upload => "upload",
    Self::Download => "download",
    Self::Refresh => "refresh",
    Self::Shuffle => "shuffle",
    Self::Play => "play",
    Self::More => "more",
    Self::Database => "database",
    Self::Table => "table",
    Self::Globe => "globe",
    Self::Workflow => "workflow",
    Self::GitBranch => "git-branch",
    Self::GitConflict => "git-conflict",
    Self::Pulse => "pulse",
    Self::Key => "key",
    Self::Box => "box",
    Self::Folders => "folders",
    Self::Folder => "folder",
    Self::FolderOpen => "folder-open",
    Self::Compass => "compass",
    Self::Clock => "clock",
    Self::User => "user",
    Self::Users => "users",
    Self::MessageCircle => "message-circle",
    Self::Radio => "radio",
    Self::Sort => "sort",
    Self::Filter => "filter",
    Self::Close => "close",
    Self::ArrowLeft => "arrow-left",
    Self::ArrowRight => "arrow-right",
    Self::ArrowUp | Self::ArrowDown => "arrow-up",
    Self::ChevronUp => "chevron-up",
    Self::ChevronDown => "chevron-down",
    Self::ChevronLeft => "chevron-left",
    Self::ChevronRight => "chevron-right",
    Self::Pause => "pause",
    Self::Video => "video",
    Self::ImageGroup => "imagegroup",
    Self::File => "file",
    Self::Text => "text",
    Self::Link => "link",
    Self::ApiDoc => "apidoc",
    Self::Script => "script",
    Self::Puzzle => "puzzle",
    Self::Code => "code",
    Self::Markdown => "markdown",
    Self::Rust => "rust",
    Self::Go => "go",
    Self::JavaScript => "javascript",
    Self::TypeScript => "typescript",
    Self::Python => "python",
    Self::Java => "java",
    Self::C => "c",
    Self::Cpp => "cpp",
    Self::Html => "html",
    Self::Css => "css",
    Self::Json => "json",
    Self::Shell => "shell",
    Self::Sql => "sql",
    Self::Yaml => "yaml",
    Self::Toml => "toml",
    Self::Docker => "docker",
    Self::Makefile => "makefile",
    Self::Tag => "tag",
    Self::Star => "star",
    Self::Sparkles => "sparkles",
    Self::Check => "check",
    Self::CheckCircle => "check-circle",
    Self::HalfCircle => "half-circle",
    Self::Seal => "seal",
    Self::List => "list",
    Self::External => "external",
    Self::Eye => "eye",
    Self::Sidebar => "sidebar",
    Self::Expand => "expand",
    Self::Collapse => "collapse",
    Self::Shield => "shield",
    Self::Spinner => "spinner",
    Self::Grip => "grip",
    Self::Wand => "wand",
    Self::Send => "send",
    Self::Pin => "pin",
    Self::Bell => "bell",
    Self::ClipboardCheck => "clipboard-check",
    Self::BackgroundTasks => "background-tasks",
}

impl Icon {
    /// Resolve a Markdown fence language, falling back to the generic code icon.
    pub fn for_language(language: &str) -> Self {
        let mut buf = [0u8; 32];
        let Some(lower) = ascii_lower_stack(language.trim(), &mut buf) else {
            return Self::Code;
        };
        match lower {
            "md" | "markdown" | "mdown" | "mkd" => Self::Markdown,
            "rs" | "rust" => Self::Rust,
            "go" | "golang" => Self::Go,
            "js" | "javascript" | "jsx" | "mjs" | "cjs" => Self::JavaScript,
            "ts" | "typescript" | "tsx" | "mts" | "cts" => Self::TypeScript,
            "py" | "python" | "python3" => Self::Python,
            "java" => Self::Java,
            "c" | "h" => Self::C,
            "cpp" | "c++" | "cc" | "cxx" | "hpp" => Self::Cpp,
            "html" | "htm" => Self::Html,
            "css" | "scss" | "sass" | "less" => Self::Css,
            "json" | "jsonc" | "json5" => Self::Json,
            "sh" | "shell" | "bash" | "zsh" | "fish" => Self::Shell,
            "sql" | "mysql" | "postgresql" | "sqlite" => Self::Sql,
            "yaml" | "yml" => Self::Yaml,
            "toml" => Self::Toml,
            "dockerfile" | "docker" | "containerfile" => Self::Docker,
            "make" | "makefile" | "mk" | "gnumake" => Self::Makefile,
            _ => Self::Code,
        }
    }

    /// Resolve a file name to its language icon, retaining a text icon for unknown types.
    pub fn for_file_name(name: &str) -> Self {
        let file = std::path::Path::new(name)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(name);
        if file.eq_ignore_ascii_case(".gitignore") {
            return Self::GitBranch;
        }
        if file.eq_ignore_ascii_case("dockerfile")
            || file.eq_ignore_ascii_case("containerfile")
            || starts_with_ignore_ascii_case(file, "dockerfile.")
            || ends_with_ignore_ascii_case(file, ".dockerfile")
            || ends_with_ignore_ascii_case(file, ".dockerignore")
        {
            return Self::Docker;
        }
        if file.eq_ignore_ascii_case("makefile")
            || file.eq_ignore_ascii_case("gnumakefile")
            || starts_with_ignore_ascii_case(file, "makefile.")
        {
            return Self::Makefile;
        }
        let extension = std::path::Path::new(name)
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or_default();
        if extension.eq_ignore_ascii_case("png") {
            return Self::ImageGroup;
        }
        match Self::for_language(extension) {
            Self::Code => Self::Text,
            icon => icon,
        }
    }

    /// Resolve an iconic brand color (RGB hex) for a file name based on its extension.
    pub fn color_for_file_name(name: &str) -> Option<u32> {
        let file = std::path::Path::new(name)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(name);
        if file.eq_ignore_ascii_case("dockerfile")
            || file.eq_ignore_ascii_case("containerfile")
            || starts_with_ignore_ascii_case(file, "dockerfile.")
            || ends_with_ignore_ascii_case(file, ".dockerfile")
        {
            return Some(0x2496ed);
        }
        if file.eq_ignore_ascii_case(".gitignore") {
            return Some(0xf05032);
        }
        let extension = std::path::Path::new(name)
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default();
        let mut buf = [0u8; 32];
        let ext = ascii_lower_stack(extension, &mut buf)?;
        match ext {
            "rs" => Some(0xde5b27),
            "ts" | "tsx" | "mts" | "cts" => Some(0x3178c6),
            "js" | "jsx" | "mjs" | "cjs" => Some(0xf7df1e),
            "py" | "pyw" => Some(0x3776ab),
            "go" => Some(0x00add8),
            "html" | "htm" => Some(0xe34f26),
            "css" | "scss" | "sass" | "less" => Some(0x1572b6),
            "json" => Some(0xcb171e),
            "md" | "markdown" => Some(0x083fa1),
            "yaml" | "yml" => Some(0xcb171e),
            "sh" | "bash" | "zsh" => Some(0x4eaa25),
            "c" | "cpp" | "cc" | "cxx" | "h" | "hpp" => Some(0x00599c),
            "rb" => Some(0xcc342d),
            "java" => Some(0xb07219),
            "kt" | "kts" => Some(0x7f52ff),
            "swift" => Some(0xf05138),
            "zig" => Some(0xec915c),
            "toml" => Some(0x9c4221),
            "sql" => Some(0xe38c00),
            _ => None,
        }
    }

    pub fn render(self, size: f32) -> IconSvg {
        let mut icon = svg()
            .path(SharedString::new_static(self.asset_path()))
            .size(px(size));
        if self == Self::ArrowDown {
            icon = icon.with_transformation(Transformation::rotate(radians(std::f32::consts::PI)));
        }
        IconSvg(icon)
    }

    /// A right-pointing chevron that rotates down when its panel expands.
    /// Place it under a stable element ID for the trigger.
    pub fn disclosure(size: f32, expanded: bool) -> DisclosureChevron {
        DisclosureChevron {
            icon: Some(Self::ChevronRight.render(size).flex_shrink_0()),
            expanded,
        }
    }
}

pub struct DisclosureChevron {
    icon: Option<IconSvg>,
    expanded: bool,
}

struct ChevronTransition {
    from: f32,
    target: f32,
    started: Instant,
}

impl ChevronTransition {
    const DURATION: Duration = Duration::from_millis(150);

    fn angle(&self, now: Instant) -> f32 {
        let elapsed = now.duration_since(self.started).as_secs_f32();
        let progress = (elapsed / Self::DURATION.as_secs_f32()).min(1.);
        self.from + (self.target - self.from) * gpui::ease_in_out(progress)
    }
}

impl Styled for DisclosureChevron {
    fn style(&mut self) -> &mut gpui::StyleRefinement {
        self.icon.as_mut().unwrap().style()
    }
}

impl IntoElement for DisclosureChevron {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for DisclosureChevron {
    type RequestLayoutState = AnyElement;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some("disclosure-chevron".into())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, AnyElement) {
        let target = if self.expanded {
            std::f32::consts::FRAC_PI_2
        } else {
            0.
        };
        let now = cx.background_executor().now();
        let reduce_motion = cx.reduce_motion();
        let angle = window.with_element_state(
            id.unwrap(),
            |previous: Option<ChevronTransition>, window| {
                let transition = match previous.filter(|_| !reduce_motion) {
                    Some(previous) if previous.target == target => previous,
                    previous => ChevronTransition {
                        from: previous.map_or(target, |previous| previous.angle(now)),
                        target,
                        started: now,
                    },
                };
                if transition.from != target
                    && now.duration_since(transition.started) < ChevronTransition::DURATION
                {
                    window.request_animation_frame();
                }
                (transition.angle(now), transition)
            },
        );
        let mut icon = self
            .icon
            .take()
            .unwrap()
            .with_transformation(Transformation::rotate(radians(angle)))
            .into_any_element();
        (icon.request_layout(window, cx), icon)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        icon: &mut AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) {
        icon.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        icon: &mut AnyElement,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        icon.paint(window, cx);
    }
}

impl IntoElement for Icon {
    type Element = IconSvg;

    fn into_element(self) -> Self::Element {
        self.render(16.)
    }
}

/// SVG icon which inherits the surrounding text color unless explicitly styled.
/// GPUI's raw Svg requires its own color to paint; resolve inheritance at paint
/// time so parent hover, selection and theme changes also affect the icon.
pub struct IconSvg(gpui::Svg);

impl IntoElement for IconSvg {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Styled for IconSvg {
    fn style(&mut self) -> &mut gpui::StyleRefinement {
        self.0.style()
    }
}

impl InteractiveElement for IconSvg {
    fn interactivity(&mut self) -> &mut gpui::Interactivity {
        self.0.interactivity()
    }
}

impl IconSvg {
    fn inherit_color(&mut self, color: gpui::Hsla) -> gpui::TextStyleRefinement {
        let explicit = self.0.style().text.clone();
        let text = &mut self.0.style().text;
        if text.color.is_none() {
            text.color = Some(color);
        }
        explicit
    }

    /// Applies the same transformation supported by a raw GPUI SVG.
    pub fn with_transformation(mut self, transformation: gpui::Transformation) -> Self {
        self.0 = self.0.with_transformation(transformation);
        self
    }
}

impl gpui::Element for IconSvg {
    type RequestLayoutState = <gpui::Svg as gpui::Element>::RequestLayoutState;
    type PrepaintState = <gpui::Svg as gpui::Element>::PrepaintState;

    fn id(&self) -> Option<gpui::ElementId> {
        gpui::Element::id(&self.0)
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.0.source_location()
    }
    fn request_layout(
        &mut self,
        id: Option<&gpui::GlobalElementId>,
        inspector: Option<&gpui::InspectorElementId>,
        window: &mut gpui::Window,
        cx: &mut gpui::App,
    ) -> (gpui::LayoutId, Self::RequestLayoutState) {
        self.0.request_layout(id, inspector, window, cx)
    }
    fn prepaint(
        &mut self,
        id: Option<&gpui::GlobalElementId>,
        inspector: Option<&gpui::InspectorElementId>,
        bounds: gpui::Bounds<gpui::Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut gpui::Window,
        cx: &mut gpui::App,
    ) -> Self::PrepaintState {
        self.0.prepaint(id, inspector, bounds, state, window, cx)
    }
    fn paint(
        &mut self,
        id: Option<&gpui::GlobalElementId>,
        inspector: Option<&gpui::InspectorElementId>,
        bounds: gpui::Bounds<gpui::Pixels>,
        layout: &mut Self::RequestLayoutState,
        state: &mut Self::PrepaintState,
        window: &mut gpui::Window,
        cx: &mut gpui::App,
    ) {
        let explicit = self.inherit_color(window.text_style().color);
        self.0
            .paint(id, inspector, bounds, layout, state, window, cx);
        // Keep inheritance live if GPUI reuses this element on another frame.
        self.0.style().text = explicit;
    }
}

pub struct IconButton {
    id: Option<ElementId>,
    theme: ThemePreset,
    icon: Icon,
    label: SharedString,
    plain: bool,
}

impl IconButton {
    /// Override the GPUI element ID to prevent click-target collisions when
    /// multiple buttons in a list share the same accessible label.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Render only the icon, without a background or border, including on hover.
    pub fn plain(mut self) -> Self {
        self.plain = true;
        self
    }

    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = theme;
        self
    }

    pub fn new(icon: Icon, label: impl Into<SharedString>) -> Self {
        Self {
            id: None,
            theme: ThemePreset::default(),
            icon,
            label: label.into(),
            plain: false,
        }
    }

    pub fn render(self) -> gpui::Stateful<gpui::Div> {
        let theme = self.theme;
        let plain = self.plain;
        let p = theme.palette();
        let element_id = self.id.unwrap_or_else(|| {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            self.label.hash(&mut hasher);
            ElementId::from(("glass-icon-button", hasher.finish()))
        });
        let liquid = theme.is_liquid_glass();
        let button = div()
            .id(element_id)
            .size(px(30.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(if liquid { 999. } else { 7. }))
            .text_color(rgb(if plain {
                p.text_muted
            } else {
                theme.tokens().text_secondary
            }))
            .cursor_pointer()
            .hover(move |style| {
                let p = theme.palette();
                if plain {
                    let hover_bg = if theme.is_dark() {
                        gpui::rgba(0xffffff14)
                    } else if liquid {
                        gpui::rgba(0xffffffa8)
                    } else {
                        rgb(p.surface_subtle).into()
                    };
                    style.text_color(rgb(p.text)).bg(hover_bg)
                } else {
                    style
                        .text_color(rgb(theme.tokens().accent_hover))
                        .bg(rgb(theme.tokens().surface_hover))
                }
            })
            .active(move |style| style.opacity(0.82))
            .child(self.icon.render(16.));
        if plain {
            button
        } else if liquid {
            button
                .border_1()
                .border_color(gpui::rgba(theme.glass_line()))
                .bg(gpui::rgba(if theme.is_dark() {
                    0xffffff16
                } else {
                    0xffffffbf
                }))
                .shadow_xs()
        } else {
            button
                .border_1()
                .border_color(rgb(theme.tokens().border_strong))
                .bg(rgb(theme.tokens().surface))
        }
    }
}

impl IntoElement for IconButton {
    type Element = gpui::Stateful<gpui::Div>;

    fn into_element(self) -> Self::Element {
        self.render()
    }
}

/// Embedded 24×24, 1.8px stroke icon assets for consumers' GPUI asset source.
#[derive(Clone, Default)]
pub struct GlintAssets;

impl AssetSource for GlintAssets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        let Some(name) = path
            .strip_prefix("glint-ui/icons/")
            .and_then(|p| p.strip_suffix(".svg"))
        else {
            return Ok(None);
        };
        let svg = icon_svg(name);
        Ok(svg.map(|s| Cow::Owned(s.into_bytes())))
    }

    fn list(&self, _path: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

fn icon_svg(name: &str) -> Option<String> {
    let (body, _fill) = match name {
        "sparkles" => (
            "<path d='m12 3 2.4 6.6L21 12l-6.6 2.4L12 21l-2.4-6.6L3 12l6.6-2.4L12 3Z'/><path d='m20 2 .6 1.4L22 4l-1.4.6L20 6l-.6-1.4L18 4l1.4-.6L20 2Z'/>",
            "none",
        ),
        "box" => (
            "<path d='m12 3 9 4.5v9L12 21l-9-4.5v-9L12 3Z'/><path d='m3 7.5 9 4.5 9-4.5M12 12v9M7.5 5.25l9 4.5'/>",
            "none",
        ),
        "folder" => (
            "<path d='M3 7V5.5A1.5 1.5 0 0 1 4.5 4H9l2.5 3H19.5A1.5 1.5 0 0 1 21 8.5v10A1.5 1.5 0 0 1 19.5 20h-15A1.5 1.5 0 0 1 3 18.5V7Z'/><path d='M3 9h18'/>",
            "none",
        ),
        "folder-open" => (
            "<path d='M3 17V5.5A1.5 1.5 0 0 1 4.5 4H9l2.5 3H19.5A1.5 1.5 0 0 1 21 8.5V10'/><path d='M5.5 10h15a1.5 1.5 0 0 1 1.4 2L19.5 19a1.5 1.5 0 0 1-1.4 1H4.5a1.5 1.5 0 0 1-1.4-2l2.4-7a1.5 1.5 0 0 1 1.4-1Z'/>",
            "none",
        ),
        "expand" => ("<path d='M14 5h5v5M10 19H5v-5'/>", "none"),
        "collapse" => ("<path d='M19 14h-5v5M5 10h5V5'/>", "none"),
        "sidebar" => (
            "<rect x='3' y='3' width='18' height='18' rx='4'/><path d='M9 3v18'/>",
            "none",
        ),
        "shield" => (
            "<path d='M12 3.2 19.5 6v5.4c0 4.6-3.1 7.9-7.5 9.4-4.4-1.5-7.5-4.8-7.5-9.4V6L12 3.2Z'/><path d='m8.8 12 2.2 2.2 4.2-4.4'/>",
            "none",
        ),
        "grip" => (
            "<circle cx='9' cy='6' r='1.4'/><circle cx='15' cy='6' r='1.4'/><circle cx='9' cy='12' r='1.4'/><circle cx='15' cy='12' r='1.4'/><circle cx='9' cy='18' r='1.4'/><circle cx='15' cy='18' r='1.4'/>",
            "none",
        ),
        "spinner" => ("<path d='M12 3a9 9 0 1 1-9 9'/>", "none"),
        // Wand: diagonal shaft with three sparks at the tip.
        "wand" => (
            "<path d='M4.5 19.5 15 9'/><path d='m14 5.5.9 2.1 2.1.9-2.1.9-.9 2.1-.9-2.1-2.1-.9 2.1-.9.9-2.1Z'/><path d='M19.5 11.5v3M18 13h3M9.5 3.5v2M8.5 4.5h2'/>",
            "none",
        ),
        "send" => ("<path d='M21 3 10 14M21 3l-6.5 18-4.5-7-7-4.5Z'/>", "none"),
        "pin" => (
            "<path d='M9 4h6M10 4v5l-2 3v1h8v-1l-2-3V4M12 13v7'/>",
            "none",
        ),
        "bell" => (
            "<path d='M6 8a6 6 0 0 1 12 0c0 7 3 9 3 9H3s3-2 3-9'/><path d='M10.3 21a1.94 1.94 0 0 0 3.4 0'/>",
            "none",
        ),
        "clipboard-check" => (
            "<rect x='8.5' y='2.5' width='7' height='3.5' rx='1.2'/><path d='M8.5 4.5H6a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-13a2 2 0 0 0-2-2h-2.5'/><path d='m9 13.2 2.2 2.2 4.3-4.4'/>",
            "none",
        ),
        "background-tasks" => (
            "<path d='M3.5 6.5h13M3.5 11.5h8.5M3.5 16.5h6.5'/><circle cx='16.8' cy='15.8' r='4.2'/><path d='M16.8 13.8v2.1l1.4 1'/>",
            "none",
        ),
        "calendar" => (
            "<rect x='3' y='5' width='18' height='16' rx='2'/><path d='M7 3v4M17 3v4M3 11h18M7 15h2M13 15h2'/>",
            "none",
        ),
        "search" => (
            "<circle cx='11' cy='11' r='6.5'/><path d='m20 20-4-4'/>",
            "none",
        ),
        "settings" => (
            "<path d='M9.81 5.25 L10.58 3.01 L13.42 3.01 L14.19 5.25 L15.22 5.67 L17.35 4.64 L19.36 6.65 L18.33 8.78 L18.75 9.81 L20.99 10.58 L20.99 13.42 L18.75 14.19 L18.33 15.22 L19.36 17.35 L17.35 19.36 L15.22 18.33 L14.19 18.75 L13.42 20.99 L10.58 20.99 L9.81 18.75 L8.78 18.33 L6.65 19.36 L4.64 17.35 L5.67 15.22 L5.25 14.19 L3.01 13.42 L3.01 10.58 L5.25 9.81 L5.67 8.78 L4.64 6.65 L6.65 4.64 L8.78 5.67Z'/><circle cx='12' cy='12' r='3.1'/>",
            "none",
        ),
        "plus" => ("<path d='M12 5v14M5 12h14'/>", "none"),
        "pencil" => (
            "<path d='M17 3.5a2.6 2.6 0 0 1 3.7 3.7L8 20l-4.5 1L4.5 16.5z'/>",
            "none",
        ),
        "trash" => (
            "<path d='M3 6h18M8 6V4.5A1.5 1.5 0 0 1 9.5 3h5A1.5 1.5 0 0 1 16 4.5V6M5 6v13a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V6M9 10v7M15 10v7'/>",
            "none",
        ),
        "save" => (
            "<path d='M5 3h12l4 4v12a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2Z'/><path d='M7 3v6h9V3M7 21v-8h10v8'/>",
            "none",
        ),
        "copy" => (
            "<rect x='9' y='9' width='11' height='11' rx='2'/><path d='M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1'/>",
            "none",
        ),
        "upload" => (
            "<path d='M12 15V3.5m0 0L7.5 8M12 3.5 16.5 8M4 17v2.5A1.5 1.5 0 0 0 5.5 21h13a1.5 1.5 0 0 0 1.5-1.5V17'/>",
            "none",
        ),
        "download" => (
            "<path d='M12 3.5V15m0 0 4.5-4.5M12 15 7.5 10.5M4 17v2.5A1.5 1.5 0 0 0 5.5 21h13a1.5 1.5 0 0 0 1.5-1.5V17'/>",
            "none",
        ),
        "refresh" => (
            "<path d='M20 12a8 8 0 1 1-2.3-5.6L20 8.5M20 3.5v5h-5'/>",
            "none",
        ),
        "shuffle" => (
            "<path d='M3 7h3.5L17 17h4m0 0-2.5-2.5M21 17l-2.5 2.5M3 17h3.5l2.8-2.9M14.6 9.6 17 7h4m0 0-2.5-2.5M21 7l-2.5 2.5'/>",
            "none",
        ),
        "play" => (
            "<path fill='currentColor' stroke='none' d='M7.5 4.8v14.4L19.5 12z'/>",
            "currentColor",
        ),
        "more" => (
            "<circle cx='5' cy='12' r='1.5' fill='currentColor'/><circle cx='12' cy='12' r='1.5' fill='currentColor'/><circle cx='19' cy='12' r='1.5' fill='currentColor'/>",
            "none",
        ),
        "globe" => (
            "<circle cx='12' cy='12' r='8.5'/><path d='M3.5 12h17M12 3.5c2.6 2.3 3.9 5.1 3.9 8.5s-1.3 6.2-3.9 8.5c-2.6-2.3-3.9-5.1-3.9-8.5s1.3-6.2 3.9-8.5z'/>",
            "none",
        ),
        "clock" => (
            "<circle cx='12' cy='12' r='8.5'/><path d='M12 7.5V12l3 2'/>",
            "none",
        ),
        "radio" => (
            "<circle cx='12' cy='12' r='2'/><path d='M7.76 7.76a6 6 0 0 0 0 8.48m8.48-8.48a6 6 0 0 1 0 8.48M4.93 4.93a10 10 0 0 0 0 14.14m14.14-14.14a10 10 0 0 1 0 14.14'/>",
            "none",
        ),
        "message-circle" => (
            "<path d='M21 11.5a8.4 8.4 0 0 1-.9 3.8 8.5 8.5 0 0 1-7.6 4.7 8.4 8.4 0 0 1-3.8-.9L3 21l1.9-5.7a8.4 8.4 0 0 1-.9-3.8 8.5 8.5 0 0 1 4.7-7.6 8.4 8.4 0 0 1 3.8-.9h.5a8.5 8.5 0 0 1 8 8v.5Z'/><path d='M8.5 11.5h7'/>",
            "none",
        ),
        "users" => (
            "<circle cx='9' cy='8' r='3.5'/><path d='M2.5 20v-1a6.5 6.5 0 0 1 13 0v1M16 4.6a3.5 3.5 0 0 1 0 6.8M18 14a5.5 5.5 0 0 1 3.5 5.1v.9'/>",
            "none",
        ),
        "user" => (
            "<circle cx='12' cy='8' r='3.6'/><path d='M4.8 20a7.2 7.2 0 0 1 14.4 0'/>",
            "none",
        ),
        "close" => ("<path d='M6 6l12 12M18 6 6 18'/>", "none"),
        "arrow-left" => ("<path d='M20 12H4m0 0 6-6m-6 6 6 6'/>", "none"),
        "arrow-right" => ("<path d='M4 12h16m0 0-6-6m6 6-6 6'/>", "none"),
        "arrow-up" => ("<path d='M12 20V4m0 0-6 6m6-6 6 6'/>", "none"),
        "chevron-up" => ("<path d='m6 14.5 6-6 6 6'/>", "none"),
        "chevron-down" => ("<path d='m6 9.5 6 6 6-6'/>", "none"),
        "chevron-left" => ("<path d='m14.5 6-6 6 6 6'/>", "none"),
        "chevron-right" => ("<path d='m9.5 6 6 6-6 6'/>", "none"),
        "pause" => ("<path d='M8.5 5.5v13M15.5 5.5v13'/>", "none"),
        "video" => (
            "<rect x='3' y='6' width='13' height='12' rx='2.5'/><path d='M9.5 9.5v5l4.3-2.5zM19.5 9.5l2-1v7l-2-1'/>",
            "none",
        ),
        "imagegroup" => (
            "<rect x='4' y='4' width='7' height='7' rx='1.5'/><rect x='13' y='4' width='7' height='7' rx='1.5'/><rect x='4' y='13' width='7' height='7' rx='1.5'/><rect x='13' y='13' width='7' height='7' rx='1.5'/>",
            "none",
        ),
        "file" => (
            "<path stroke-width='0.85' d='M5 2h10l5 5v13a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V4a2 2 0 0 1 1-2ZM15 2v4a1 1 0 0 0 1 1h4'/>",
            "none",
        ),
        "text" => ("<path d='M4 6h16M4 10.5h16M4 15h10M4 19.5h13'/>", "none"),
        "link" => (
            "<path d='M9.8 14.2l4.4-4.4M11.5 7.3l1.7-1.7a3.7 3.7 0 0 1 5.2 5.2l-1.7 1.7M12.5 16.7l-1.7 1.7a3.7 3.7 0 0 1-5.2-5.2l1.7-1.7'/>",
            "none",
        ),
        "tag" => (
            "<path d='M3.5 11V5A1.5 1.5 0 0 1 5 3.5h6L20.5 13a1.5 1.5 0 0 1 0 2.1l-5.4 5.4a1.5 1.5 0 0 1-2.1 0z'/><circle cx='8' cy='8' r='1.3'/>",
            "none",
        ),
        "star" => (
            "<path d='m12 4 2.4 5 5.6.7-4.1 3.8 1.1 5.5-5-2.8-5 2.8 1.1-5.5L4 9.7l5.6-.7z'/>",
            "none",
        ),
        "list" => (
            "<path d='M8.5 6H21M8.5 12H21M8.5 18H17M4 5v2M4 11v2M4 17v2'/>",
            "none",
        ),
        "external" => (
            "<path d='M13.5 5H19v5.5M19 5l-8 8M19 14v4.5a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 5 18.5v-11A1.5 1.5 0 0 1 6.5 6H11'/>",
            "none",
        ),
        "eye" => (
            "<path d='M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12z'/><circle cx='12' cy='12' r='2.8'/>",
            "none",
        ),
        "check" => ("<path d='M20 6 9 17l-5-5'/>", "none"),
        "check-circle" => (
            "<circle cx='12' cy='12' r='8.5'/><path d='m8.3 12.2 2.5 2.5 4.9-5.2'/>",
            "none",
        ),
        "half-circle" => (
            "<circle cx='12' cy='12' r='8.5'/><path fill='currentColor' stroke='none' d='M12 3.5a8.5 8.5 0 0 1 0 17z'/>",
            "currentColor",
        ),
        "seal" => (
            "<rect x='4.5' y='4.5' width='15' height='15' rx='3'/><rect x='9' y='9' width='6' height='6' rx='1'/>",
            "none",
        ),
        "database" => (
            "<ellipse cx='12' cy='5.5' rx='8' ry='3'/><path d='M4 5.5v13c0 1.7 3.6 3 8 3s8-1.3 8-3v-13M4 12c0 1.7 3.6 3 8 3s8-1.3 8-3'/>",
            "none",
        ),
        "table" => (
            "<rect x='3.5' y='4.5' width='17' height='15' rx='2'/><path d='M3.5 9.5h17M3.5 14.5h17M9.5 9.5v10'/>",
            "none",
        ),
        "git-branch" => (
            "<circle cx='6' cy='5' r='2.5'/><circle cx='6' cy='19' r='2.5'/><circle cx='18' cy='5' r='2.5'/><path d='M6 7.5v9M18 7.5v2a7 7 0 0 1-7 7H6'/>",
            "none",
        ),
        "git-conflict" => (
            "<circle cx='6' cy='5' r='2.5'/><circle cx='18' cy='5' r='2.5'/><circle cx='6' cy='19' r='2.5'/><circle cx='18' cy='19' r='2.5'/><path d='M6 7.5v2.5l12 4.5v2M18 7.5v2.5L6 14.5v2'/>",
            "none",
        ),
        "workflow" => (
            "<circle cx='5.5' cy='5.5' r='2.2'/><circle cx='18.5' cy='5.5' r='2.2'/><circle cx='12' cy='18.5' r='2.2'/><path d='M7.7 5.5h8.6M12 7.7v8.6'/>",
            "none",
        ),
        "pulse" => ("<path d='M2.5 12h4.2L9 6l4 12 2.3-6h6.2'/>", "none"),
        "key" => (
            "<circle cx='8' cy='14.5' r='4'/><path d='M11 11.5 20 3m-4.5 4.5L18 10m-4 0 2.5 2.5'/>",
            "none",
        ),
        "folders" => (
            "<path d='M3 6.5A1.5 1.5 0 0 1 4.5 5h4.6l1.9 2H19a1.5 1.5 0 0 1 1.5 1.5V10M3 8.5A1.5 1.5 0 0 1 4.5 7h6.4l1.9 2.3H19.5a1.5 1.5 0 0 1 1.5 1.5v7.7a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 19.5z'/>",
            "none",
        ),
        "compass" => (
            "<circle cx='12' cy='12' r='8.5'/><path d='m14.8 9.2-1.8 4.6-4.6 1.8 1.8-4.6z'/>",
            "none",
        ),
        "sort" => (
            "<path d='M7 4v14m0 0-3-3m3 3 3-3M17 20V6m0 0-3 3m3-3 3 3'/>",
            "none",
        ),
        "filter" => (
            "<path d='M4 7h8m6 0h2M4 17h2m4 0h10'/><circle cx='15' cy='7' r='2'/><circle cx='8' cy='17' r='2'/>",
            "none",
        ),
        "apidoc" => (
            "<path d='M8.5 4C6.7 4 6.2 5 6.2 6.5v2.2c0 1-.6 1.9-2.2 2.3 1.6.4 2.2 1.3 2.2 2.3v2.2C6.2 19 6.7 20 8.5 20M15.5 4c1.8 0 2.3 1 2.3 2.5v2.2c0 1 .6 1.9 2.2 2.3-1.6.4-2.2 1.3-2.2 2.3v2.2c0 1.5-.5 2.5-2.3 2.5'/>",
            "none",
        ),
        "markdown" => (
            "<rect x='2.5' y='4.5' width='19' height='15' rx='2.5'/><path d='M6 15V9l2.75 3L11.5 9v6m5-6v6m-2-2 2 2 2-2'/>",
            "none",
        ),
        "rust" => (
            "<path d='m10 2 4 0 1 3 3-1 2 3-2 2 3 2v3l-3 1 1 3-3 2-2-2-2 3h-3l-1-3-3 1-2-3 2-2-3-2v-3l3-1-1-3 3-2 2 2z'/><path d='M9 16V8h4a2 2 0 0 1 0 4H9m3 0 3 4'/>",
            "none",
        ),
        "go" => (
            "<path d='M3 7H1m2 5H0m3 5H1m11-8a4 4 0 1 0 0 6v-3H9'/><ellipse cx='18' cy='12' rx='3.5' ry='5'/>",
            "none",
        ),
        "javascript" => (
            "<rect x='3' y='3' width='18' height='18' rx='2'/><path d='M10 8v7a2 2 0 0 1-4 0m12-6c-3-2-5 1-2 3s1 5-2 3'/>",
            "none",
        ),
        "typescript" => (
            "<rect x='3' y='3' width='18' height='18' rx='2'/><path d='M5 8h7m-3.5 0v9M18 9c-3-2-5 1-2 3s1 5-2 3'/>",
            "none",
        ),
        "python" => (
            "<path d='M12 12H7a3 3 0 0 1-3-3V7a3 3 0 0 1 3-3h7a3 3 0 0 1 3 3v5H9a2 2 0 0 0-2 2v3a3 3 0 0 0 3 3h7a3 3 0 0 0 3-3v-2a3 3 0 0 0-3-3M7 7H4a2 2 0 0 0-2 2v5a2 2 0 0 0 2 2h3'/><path d='M10 7h.01M14 17h.01'/>",
            "none",
        ),
        "java" => (
            "<path d='M5 11h12v5a4 4 0 0 1-4 4H9a4 4 0 0 1-4-4zm12 1h2a2 2 0 0 1 0 4h-2M3 22h17M9 8c-4-3 4-3 0-6m5 6c-4-3 4-3 0-6'/>",
            "none",
        ),
        "c" => (
            "<path d='m12 2 9 5v10l-9 5-9-5V7zM16 8a5 5 0 1 0 0 8'/>",
            "none",
        ),
        "cpp" => (
            "<path d='m12 2 9 5v10l-9 5-9-5V7zM11 8a4 4 0 1 0 0 8m3-6v4m-2-2h4m3-2v4m-2-2h4'/>",
            "none",
        ),
        "html" => (
            "<path d='M4 3h16l-2 17-6 2-6-2zm4 5h8l-.5 4h-7l.5 4 3 1 3-1 .5-4'/>",
            "none",
        ),
        "css" => (
            "<path d='M4 3h16l-2 17-6 2-6-2zm4 5h8l-.5 4h-6m6 0-.5 4-3 1-3-1'/>",
            "none",
        ),
        "json" => (
            "<path d='M8 3H6a2 2 0 0 0-2 2v4a3 3 0 0 1-2 3 3 3 0 0 1 2 3v4a2 2 0 0 0 2 2h2m8-18h2a2 2 0 0 1 2 2v4a3 3 0 0 0 2 3 3 3 0 0 0-2 3v4a2 2 0 0 1-2 2h-2'/><circle cx='12' cy='9' r='.8'/><circle cx='12' cy='15' r='.8'/>",
            "none",
        ),
        "shell" => (
            "<rect x='2' y='4' width='20' height='16' rx='2'/><path d='m6 9 4 3-4 3m7 1h5'/>",
            "none",
        ),
        "sql" => (
            "<ellipse cx='12' cy='5' rx='8' ry='3'/><path d='M4 5v14c0 4 16 4 16 0V5M4 11c0 4 16 4 16 0M4 17c0 4 16 4 16 0'/>",
            "none",
        ),
        "makefile" => (
            "<path d='M5 3h10l5 5v13H5zm10 0v5h5M8 18v-7l4 4 4-4v7'/>",
            "none",
        ),
        "docker" => (
            "<path d='M3 12h15c2 0 3-1 3-3l-3 1M3 12c0 6 4 9 9 8 4-1 6-4 6-8M5 8h4v4H5zm4 0h4v4H9zm4 0h4v4h-4zM9 4h4v4H9z'/>",
            "none",
        ),
        "toml" => (
            "<path d='M5 3h10l5 5v13H5zm10 0v5h5M8 11h8m-4 0v7M8 15H7v4h2m7-4h1v4h-2'/>",
            "none",
        ),
        "yaml" => (
            "<path d='M5 3h10l5 5v13H5zm10 0v5h5M8 12l3 3 3-3m-3 3v4m5-7h1m-1 5h1'/>",
            "none",
        ),
        "code" => ("<path d='m8 8-4 4 4 4m8-8 4 4-4 4m-3-13-2 18'/>", "none"),
        "puzzle" => (
            "<path d='M9 4H4v5c4-1 4 7 0 6v5h5c-1-4 7-4 6 0h5v-5c4 1 4-7 0-6V4h-5c1-4-7-4-6 0Z'/>",
            "none",
        ),
        "script" => (
            "<rect x='3' y='4.5' width='18' height='15' rx='2'/><path d='m7.5 9.5 2.8 2.5-2.8 2.5M12.5 15h4'/>",
            "none",
        ),
        _ => return None,
    };
    Some(format!(
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24'><g fill='none' stroke='currentColor' stroke-width='1.8' stroke-linecap='round' stroke-linejoin='round'>{body}</g></svg>"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct ChevronPreview(bool);

    impl gpui::Render for ChevronPreview {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            div().id("trigger").child(Icon::disclosure(12., self.0))
        }
    }

    #[gpui::test]
    fn disclosure_animates_on_state_changes(cx: &mut gpui::TestAppContext) {
        let window = cx.open_window(gpui::size(px(100.), px(100.)), |_, _| ChevronPreview(false));
        let next_frame = |cx: &mut gpui::TestAppContext| {
            let count = window
                .update(cx, |_, window, cx| window.simulate_next_frame(cx))
                .unwrap();
            cx.run_until_parked();
            count
        };
        let toggle = |cx: &mut gpui::TestAppContext| {
            window
                .update(cx, |view, _, cx| {
                    view.0 = !view.0;
                    cx.notify();
                })
                .unwrap();
            cx.run_until_parked();
        };
        cx.run_until_parked();
        assert_eq!(next_frame(cx), 0);

        toggle(cx);
        cx.executor().advance_clock(ChevronTransition::DURATION);
        assert_eq!(next_frame(cx), 1);
        assert_eq!(next_frame(cx), 0);

        toggle(cx);
        cx.executor().advance_clock(ChevronTransition::DURATION);
        assert_eq!(next_frame(cx), 1);
        assert_eq!(next_frame(cx), 0);

        cx.update(|cx| cx.set_reduce_motion(true));
        toggle(cx);
        assert_eq!(next_frame(cx), 0);
    }

    #[cfg(feature = "mermaid")]
    #[test]
    fn settings_gear_has_a_continuous_outline_at_toolbar_sizes() {
        let svg = GlintAssets
            .load("glint-ui/icons/settings.svg")
            .unwrap()
            .unwrap();
        let tree = resvg::usvg::Tree::from_data(&svg, &Default::default()).unwrap();
        for size in [16, 24, 32] {
            let mut pixels = resvg::tiny_skia::Pixmap::new(size, size).unwrap();
            resvg::render(
                &tree,
                resvg::tiny_skia::Transform::from_scale(size as f32 / 24., size as f32 / 24.),
                &mut pixels.as_mut(),
            );
            let mut painted: Vec<bool> = pixels
                .pixels()
                .iter()
                .map(|pixel| pixel.alpha() > 32)
                .collect();
            let mut components = 0;
            for start in 0..painted.len() {
                if !painted[start] {
                    continue;
                }
                components += 1;
                painted[start] = false;
                let mut pending = vec![start];
                while let Some(index) = pending.pop() {
                    let (x, y) = (index as i32 % size as i32, index as i32 / size as i32);
                    for dy in -1..=1 {
                        for dx in -1..=1 {
                            let (nx, ny) = (x + dx, y + dy);
                            if nx < 0 || ny < 0 || nx >= size as i32 || ny >= size as i32 {
                                continue;
                            }
                            let next = (ny * size as i32 + nx) as usize;
                            if painted[next] {
                                painted[next] = false;
                                pending.push(next);
                            }
                        }
                    }
                }
            }
            // The perimeter and bore can touch through antialiasing at 16px,
            // but the gear must never break into detached sun-like rays.
            assert!(
                (1..=2).contains(&components),
                "settings silhouette at {size}px"
            );
            let center = (size / 2 * size + size / 2) as usize;
            assert!(
                pixels.pixels()[center].alpha() < 32,
                "gear bore at {size}px"
            );
        }
    }

    #[cfg(feature = "mermaid")]
    #[test]
    fn channel_broadcast_icon_is_distinct_from_conversation_icon() {
        let render = |icon: Icon| {
            let svg = GlintAssets
                .load(&format!("glint-ui/icons/{}.svg", icon.name()))
                .unwrap()
                .unwrap();
            let tree = resvg::usvg::Tree::from_data(&svg, &Default::default()).unwrap();
            let mut pixels = resvg::tiny_skia::Pixmap::new(24, 24).unwrap();
            resvg::render(&tree, Default::default(), &mut pixels.as_mut());
            assert!(pixels.pixels().iter().any(|pixel| pixel.alpha() > 0));
            pixels.data().to_vec()
        };
        assert_ne!(render(Icon::Radio), render(Icon::MessageCircle));
    }
    #[cfg(feature = "mermaid")]
    #[test]
    fn save_icon_loads_and_renders() {
        let svg = GlintAssets
            .load(&format!("glint-ui/icons/{}.svg", Icon::Save.name()))
            .unwrap()
            .expect("embedded save icon");
        let tree = resvg::usvg::Tree::from_data(&svg, &Default::default()).unwrap();
        let mut pixels = resvg::tiny_skia::Pixmap::new(24, 24).unwrap();
        resvg::render(&tree, Default::default(), &mut pixels.as_mut());
        assert!(pixels.pixels().iter().any(|pixel| pixel.alpha() > 0));
    }

    #[cfg(feature = "mermaid")]
    #[test]
    fn open_and_closed_folder_icons_have_distinct_renderable_silhouettes() {
        let render = |icon: Icon| {
            let asset = GlintAssets
                .load(&format!("glint-ui/icons/{}.svg", icon.name()))
                .unwrap()
                .unwrap();
            let tree = resvg::usvg::Tree::from_data(&asset, &Default::default()).unwrap();
            let mut pixmap = resvg::tiny_skia::Pixmap::new(24, 24).unwrap();
            resvg::render(&tree, Default::default(), &mut pixmap.as_mut());
            assert!(pixmap.pixels().iter().any(|pixel| pixel.alpha() > 0));
            pixmap.data().to_vec()
        };
        assert_ne!(render(Icon::Folder), render(Icon::FolderOpen));
    }

    #[cfg(feature = "mermaid")]
    #[test]
    fn git_conflict_icon_renders_and_differs_from_the_branch_icon() {
        let render = |icon: Icon| {
            let asset = GlintAssets
                .load(&format!("glint-ui/icons/{}.svg", icon.name()))
                .unwrap()
                .unwrap();
            let tree = resvg::usvg::Tree::from_data(&asset, &Default::default()).unwrap();
            let mut pixmap = resvg::tiny_skia::Pixmap::new(24, 24).unwrap();
            resvg::render(&tree, Default::default(), &mut pixmap.as_mut());
            assert!(pixmap.pixels().iter().any(|pixel| pixel.alpha() > 0));
            pixmap.data().to_vec()
        };
        assert_ne!(render(Icon::GitConflict), render(Icon::GitBranch));
    }

    #[test]
    fn file_names_resolve_language_icons_and_keep_unknown_files_generic() {
        for (name, expected) in [
            ("main.rs", Icon::Rust),
            ("README.MD", Icon::Markdown),
            ("app.tsx", Icon::TypeScript),
            ("package.json", Icon::Json),
            ("config.yml", Icon::Yaml),
            ("Cargo.toml", Icon::Toml),
            ("Dockerfile", Icon::Docker),
            ("Makefile", Icon::Makefile),
            ("GNUmakefile", Icon::Makefile),
            ("Makefile.am", Icon::Makefile),
            ("rules.mk", Icon::Makefile),
            ("Dockerfile.dev", Icon::Docker),
            ("build.Dockerfile", Icon::Docker),
            ("/project/Containerfile", Icon::Docker),
            ("config.TOML", Icon::Toml),
            ("script.sh", Icon::Shell),
            ("notes.txt", Icon::Text),
            ("LICENSE", Icon::Text),
            (".gitignore", Icon::GitBranch),
            (".dockerignore", Icon::Docker),
            ("build.Dockerfile.dockerignore", Icon::Docker),
            ("archive.unknown", Icon::Text),
        ] {
            assert_eq!(Icon::for_file_name(name), expected, "{name}");
        }
    }

    #[cfg(feature = "mermaid")]
    #[test]
    fn language_aliases_load_renderable_embedded_icons() {
        let assets = GlintAssets;
        for (language, name) in [
            (" MD ", "markdown"),
            ("rs", "rust"),
            ("Golang", "go"),
            ("jsx", "javascript"),
            ("tsx", "typescript"),
            ("py", "python"),
            ("java", "java"),
            ("h", "c"),
            ("c++", "cpp"),
            ("htm", "html"),
            ("scss", "css"),
            ("jsonc", "json"),
            ("bash", "shell"),
            ("postgresql", "sql"),
            ("yml", "yaml"),
            ("TOML", "toml"),
            ("dockerfile", "docker"),
            ("make", "makefile"),
            ("", "code"),
            ("unknown-language", "code"),
        ] {
            let icon = Icon::for_language(language);
            assert_eq!(icon.name(), name, "{language}");
            let svg = assets
                .load(&format!("glint-ui/icons/{name}.svg"))
                .unwrap()
                .expect("embedded language icon");
            let tree = resvg::usvg::Tree::from_data(&svg, &Default::default()).unwrap();
            let mut pixels = resvg::tiny_skia::Pixmap::new(24, 24).unwrap();
            resvg::render(&tree, Default::default(), &mut pixels.as_mut());
            assert!(
                pixels.pixels().iter().any(|pixel| pixel.alpha() > 0),
                "empty language icon: {name}"
            );
        }
    }

    #[test]
    fn icon_color_follows_parent_and_preserves_explicit_overrides() {
        let mut icon = Icon::Search.render(20.);
        for theme in ThemePreset::ALL {
            let color: gpui::Hsla = gpui::rgb_to_hsla(rgb(theme.palette().text));
            let previous = icon.inherit_color(color);
            assert_eq!(icon.style().text.color, Some(color));
            icon.style().text = previous;
        }
        // A parent hover color must be resolved anew on the next paint.
        let hover: gpui::Hsla = gpui::rgb_to_hsla(rgb(0x0a84ff));
        let previous = icon.inherit_color(hover);
        assert_eq!(icon.style().text.color, Some(hover));
        icon.style().text = previous;

        let explicit: gpui::Hsla = gpui::rgb_to_hsla(rgb(0xff9500));
        let mut icon = Icon::Star.render(20.).text_color(explicit);
        icon.inherit_color(hover);
        assert_eq!(icon.style().text.color, Some(explicit));
    }

    #[cfg(feature = "mermaid")]
    #[test]
    fn symmetric_navigation_arrow_and_chevron_icons_render() {
        let assets = GlintAssets;
        for (icon, name) in [
            (Icon::ArrowLeft, "arrow-left"),
            (Icon::ArrowRight, "arrow-right"),
            (Icon::ChevronLeft, "chevron-left"),
            (Icon::ChevronRight, "chevron-right"),
        ] {
            assert_eq!(icon.name(), name);
            let svg = assets
                .load(&format!("glint-ui/icons/{name}.svg"))
                .unwrap()
                .expect("embedded nav icon");
            let tree = resvg::usvg::Tree::from_data(&svg, &Default::default()).unwrap();
            let mut pixels = resvg::tiny_skia::Pixmap::new(24, 24).unwrap();
            resvg::render(&tree, Default::default(), &mut pixels.as_mut());
            assert!(
                pixels.pixels().iter().any(|pixel| pixel.alpha() > 0),
                "empty nav icon: {name}"
            );
        }
    }

    #[test]
    fn static_asset_paths_and_case_insensitive_unicode_lookups() {
        for icon in [
            Icon::ArrowUp,
            Icon::ArrowDown,
            Icon::Search,
            Icon::Settings,
            Icon::Docker,
            Icon::Rust,
        ] {
            assert_eq!(icon.asset_path(), format!("glint-ui/icons/{}.svg", icon.name()));
        }
        assert_eq!(Icon::for_language("  TypeScript "), Icon::TypeScript);
        assert_eq!(Icon::for_language("RUST"), Icon::Rust);
        assert_eq!(Icon::for_language("中文"), Icon::Code);
        assert_eq!(Icon::for_file_name("文档/Dockerfile.prod"), Icon::Docker);
        assert_eq!(Icon::for_file_name("源码/主程序.RS"), Icon::Rust);
        assert_eq!(Icon::for_file_name(".GitIgnore"), Icon::GitBranch);
        assert_eq!(Icon::for_file_name("notes/测试.MD"), Icon::Markdown);
        assert_eq!(Icon::for_file_name("项目/服务.DOCKERFILE"), Icon::Docker);
        assert_eq!(Icon::color_for_file_name("源码/主程序.RS"), Some(0xde5b27));
        assert_eq!(Icon::color_for_file_name("文档/Dockerfile.prod"), Some(0x2496ed));
        assert_eq!(Icon::color_for_file_name(".GitIgnore"), Some(0xf05032));
        assert_eq!(Icon::color_for_file_name("notes/测试.MD"), Some(0x083fa1));
    }
}
