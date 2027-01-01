#[cfg(target_os = "macos")]
mod apple_preview;
mod background_tasks;
mod task_slot;
pub use task_slot::TaskSlot;
mod badge;
mod blueprint;
pub use blueprint::{
    BlueprintData, BlueprintEdge, BlueprintEvent, BlueprintGraph, BlueprintNode,
    BlueprintNodeTemplate, BlueprintPin, NodeExecutionState, NodeTone, PinDirection, PinKind,
};
pub use background_tasks::{
    BackgroundTask, BackgroundTaskInbox, BackgroundTaskState, BackgroundTasksMenu,
};
mod before_after_card;
mod button;
mod calc_card;
mod callout;
#[cfg(feature = "temporal")]
mod calendar;
mod chart_card;
mod closable_tabs;
mod code_card;
pub use before_after_card::{BeforeAfterCard, BeforeAfterSpec, parse_before_after};
pub use calc_card::{CalcCard, CalcInput, CalcOutput, CalcSpec, eval_expr, parse_calc};
pub use callout::{CalloutHeader, CalloutKind, parse_callout_marker};
pub use chart_card::{ChartCard, ChartEvent, ChartKind, ChartPoint, ChartSeries, ChartSpec, parse_chart};
pub(crate) use code_card::TokenKind;
mod composer_reference;
mod reference_preview;
pub use composer_reference::ComposerReference;
mod change_navigation;
mod dialog;
mod empty_state;
pub use empty_state::EmptyState;
mod inline_banner;
pub use inline_banner::{BannerTone, InlineBanner};
mod file_fallback;
pub use file_fallback::FileFallback;
mod file_preview;
mod file_tree;
mod git_changes;
mod git_graph;
mod git_history;
mod notification_panel;
mod path_breadcrumb;
pub use change_navigation::{ChangeNavigation, ChangeNavigationEvent, ChangeRow, ChangeStatus};
pub use file_preview::{FilePreview, FilePreviewEntry, FilePreviewEvent, TreeGitStatus};
pub use file_tree::{
    DEFAULT_MAX_ENTRIES, FileTreeContextMenuBuilder, FileTreeContextMenuInfo, FileTreeEntry,
    FileTreeFuture, FileTreeLoadPage, FileTreeLoader, FileTreePanel, FileTreePanelConfig,
    FileTreePanelEvent, FileTreeToolbarContent, FileTreeToolbarItem, LocalFileTreeLoader,
};
pub use git_changes::{
    GitChangeEntry, GitChangesCommitAccessoryBuilder, GitChangesContextMenuBuilder,
    GitChangesContextMenuInfo, GitChangesFuture, GitChangesPanel, GitChangesPanelConfig,
    GitChangesPanelEvent, GitChangesService, GitChangesSnapshot, GitChangesToolbarContent,
    GitChangesToolbarItem, GitCommitSummary, GitLastCommit, GitOpKind, GitOpState, GitStageTarget,
    GitStashAction, GitStashFileItem, GitStashItem, GitSyncStatus, LocalGitChangesService,
    build_change_rows,
};
pub use notification_panel::{
    NotificationActionItem, NotificationEmptyActionBuilder, NotificationItem, NotificationLevel,
    NotificationPanel, NotificationPanelConfig, NotificationPanelEvent, NotificationToolbarContent,
    NotificationToolbarItem,
};
pub use path_breadcrumb::{PathBreadcrumb, PathBreadcrumbEvent};
pub use git_graph::{
    GitBranchFiles, GitCommit, GitCommitDetails, GitCommitFile, GitComparison, GitGraph,
    GitGraphData, GitGraphEvent,
};
pub use git_history::{
    DEFAULT_HISTORY_PAGE_SIZE, GitHistoryFuture, GitHistoryLoadResult, GitHistoryLoader,
    GitHistoryPanel, GitHistoryPanelConfig, GitHistoryPanelEvent, GitHistoryQuery,
    GitHistoryToolbarContent, GitHistoryToolbarItem, LocalGitHistoryLoader,
};
mod code_format;
mod compare_card;
mod dropdown;
mod file_tree_card;
mod form_card;
mod funnel_card;
mod heatmap_card;
mod http_card;
mod icon;
mod inputs;
mod json_folding;
mod kanban_card;
mod kv_card;
mod layout;
mod island_layout;
pub use island_layout::{
    ActionDispatcher, ActivatePanel, CloseCommandPalette, CloseOverlay, ClosePanel,
    CloseTopOverlay, CommandHandler, DatabaseService, DbQueryResult, DbRow, DbValue, DrawerEdge,
    HttpMethod, IconSidebarGroup, IconSidebarItem, ISLAND_LAYOUT_KEY_CONTEXT,
    IslandAnimationConfig, IslandLayout, IslandLayoutConfig, IslandLayoutEvent,
    IslandLayoutSnapshot, IslandRegistrar, IslandViewContext, IslandViewContributor,
    KeyValueService, LayoutCommand, MainBottomPanel, MainCenterPanel, MainLeftPanel,
    MainRightPanel, NetworkFetch, NetworkResponse, NetworkService, OpenCommandPalette,
    OpenOverlay, OverlayKind, OverlayPanel, OverlayPlacement, PanelDescriptor, PanelEasing,
    PanelSlot, ResetLayoutSizes, ResizePanelSlot, RunCommand, SelectSidebarItem, ServiceError,
    ServiceFuture, ServiceRegistry, SetAnimationsEnabled, SetPanelSlotVisible, Shortcut,
    SlotContent, StatusBarAlign, StatusBarItem, ToggleCommandPalette, ToggleOverlay,
    TogglePanelSlot, TopBarAlign, TopBarItem,
};
mod log_card;
mod math;
mod metric_grid;
mod plugin_card;
mod review_card;
mod schema_card;
mod selection_expand;
mod steps_card;
mod tabs_card;
mod timeline_card;
pub use compare_card::{CompareCard, CompareEvent, CompareOption, CompareSpec, parse_compare};
pub use file_tree_card::{
    FileTreeCard, FileTreeEvent, FileTreeNode, FileTreeSpec, FileTreeStatus, parse_file_tree,
};
pub use form_card::{FormCard, FormEvent, FormField as FormCardField, FormFieldKind, FormSpec, parse_form};
pub use funnel_card::{FunnelCard, FunnelSpec, FunnelStage, parse_funnel};
pub use heatmap_card::{HeatmapCard, HeatmapSpec, parse_heatmap};
pub use http_card::{HttpCard, HttpEvent, HttpSpec, parse_http};
pub use kanban_card::{KanbanCard, KanbanColumn, KanbanItem, KanbanSpec, parse_kanban};
pub use kv_card::{KvCard, KvEntry, KvSpec, KvTone, parse_kv};
pub use log_card::{LogCard, LogEvent, LogLevel, LogLine, LogSpec, parse_logs};
pub use math::{MathNode, format_math_inline, parse_math, render_math_ast, render_math_block};
pub use metric_grid::{MetricEvent, MetricGrid, MetricItem, MetricTrend, parse_metrics};
pub use review_card::{
    ReviewCard, ReviewDecision, ReviewEvent, ReviewItem, ReviewSeverity, ReviewSpec, parse_review,
};
pub use schema_card::{SchemaCard, SchemaField, SchemaSpec, parse_schema};
pub use steps_card::{StepItem, StepStatus, StepsCard, StepsEvent, StepsSpec, parse_steps};
pub use tabs_card::{TabPanel, TabsCard, TabsSpec, parse_tabs};
pub use timeline_card::{
    TimelineCard, TimelineItem, TimelineSpec, TimelineStatus, TimelineViewMode, parse_timeline,
};
#[cfg(feature = "temporal")]
pub use calendar::{Calendar, CalendarEvent};
mod pagination;
pub use pagination::PaginationBar;
mod resizable_divider;
pub use resizable_divider::{DividerAxis, ResizableDivider};
#[cfg(feature = "html")]
mod html_reader;
mod image_lightbox;
#[cfg(feature = "mermaid")]
mod mermaid;
mod popover;
mod project_selector;
#[cfg(feature = "markdown")]
mod rich_text;
#[cfg(feature = "html")]
pub use html_reader::HtmlReader;
pub use image_lightbox::{ImageLightbox, ImageLightboxEvent, image_format_ext};
mod scroll_fade;
mod scrollbar;
mod search_highlight;
mod select;
mod separator;
mod web_link_icons;
pub use scroll_fade::ScrollFade;
pub use scrollbar::{Scrollbar, ScrollbarState};
pub use web_link_icons::{WebLinkIconResolver, set_web_link_icon_resolver};
mod progress_bar;
pub use progress_bar::IndeterminateProgressBar;
mod skeleton;
pub use skeleton::Skeleton;
mod shimmer_text;
mod side_tabs;
mod tabs;
mod text_completion;
mod text_entry;
mod text_reference;
mod theme_selector;
mod tooltip;
mod tree_list;
mod tree_list_item;
mod wallpaper;

pub use badge::{
    BadgeTone, ContentBadge, ContentType, CountBadge, CountBadgeKind, OverlayBadge,
    OverlayBadgeKind, ReadStatus, StatusBadge, TagBadge, TagBadgeKind, ToneBadge,
};
pub use button::{Button, ButtonKind, ButtonShadow, ButtonSize};
pub use closable_tabs::{ClosableTab, ClosableTabs, ClosableTabsVariant};
pub use dialog::{ConfirmDialog, Dialog, DialogDismiss, FormDialog};
pub use dropdown::{DropdownGroup, DropdownItem, GroupedDropdown};
pub use icon::{DisclosureChevron, GlintAssets, Icon, IconButton, IconSvg};
pub use inputs::{
    Checkbox, InputField, RadioOption, SearchInput, SegmentOption, SegmentedControl, Slider,
    Stepper, Switch, TokenInput, checkbox_control, checkbox_control_themed,
};
pub use layout::{AppLayout, ShellRenderer, WorkspaceSlots, WorkspaceStatusBar, island_corners, window_drag_region};
#[cfg(feature = "mermaid")]
pub use mermaid::{MermaidDiagram, MermaidEvent, MermaidSvg, render_mermaid};
pub use plugin_card::{
    plugin_card_details, plugin_details_back, plugin_group, plugin_meta_item, plugin_row,
    plugin_section_title, plugin_setting_card, plugin_settings_section, plugin_summary,
};
pub use popover::{ConfirmPopover, Popover};
pub use project_selector::{ProjectOption, ProjectSelector};
pub use select::{Select, SelectEvent, SelectOption};
pub use separator::Separator;
pub use shimmer_text::ShimmerText;
pub use side_tabs::{SideTab, SideTabs};
pub use tabs::{TabOption, Tabs, TabsKind};
pub use text_completion::TextCompletion;
pub use text_entry::{TextEntry, bind_text_entry_keys};
pub use text_reference::TextReferenceResolver;
pub use theme_selector::{ThemeSelector, ThemeSelectorEvent};
pub use tooltip::Tooltip;
pub use tree_list::{TreeList, TreeListNode, TreeListRow};
pub use tree_list_item::{TreeDrop, TreeDropPlacement, TreeListItem};
pub use wallpaper::wallpaper;

pub use code_card::{
    ClickSelectionMode, CodeCard, CodeCardEvent, CodeColors, CodeDiagnostic, EditorContextAction,
    CodeDiagnosticSeverity, CodeSelection, EditorFeatureSettings, SymbolAction,
    bind_code_card_keys, extend_click_selection, highlight_code_snippet, line_click_selection,
    line_word_range_at, text_click_selection,
};

mod table;
pub use table::{DataTable, TableAction, TableCell, TableColumn, TableEvent, TableRow};

#[cfg(feature = "markdown")]
mod document;
#[cfg(feature = "markdown")]
mod document_markdown;
#[cfg(feature = "markdown")]
pub use document::{
    DocumentBlock, DocumentBlockKind, DocumentCardAction, DocumentContentWidth, DocumentEditor,
    DocumentEvent, DocumentTocStyle, bind_document_editor_keys,
};

mod toast;
pub use toast::{
    Toast, ToastAction, ToastDismissReason, ToastEvent, ToastHost, ToastId, ToastKind,
    ToastPosition,
};
mod notice_toast;
pub use notice_toast::{NoticeToast, NoticeTone};
mod inline_confirm;
pub use inline_confirm::InlineConfirm;
mod collapsible;
pub use collapsible::CollapsibleSection;
#[cfg(feature = "temporal")]
mod date_picker;
#[cfg(feature = "temporal")]
pub use date_picker::{Date, DatePicker, DatePickerEvent};

mod avatar;
pub use avatar::{Avatar, AvatarGroup, AvatarShape};

#[cfg(feature = "temporal")]
mod time_picker;
#[cfg(feature = "temporal")]
pub use time_picker::{Time, TimePicker, TimePickerEvent};
#[cfg(feature = "temporal")]
mod range_picker;
#[cfg(feature = "temporal")]
pub use range_picker::{
    DateRange, DateRangePicker, DateRangePickerEvent, DateTime, DateTimeRange, DateTimeRangePicker,
    DateTimeRangePickerEvent, RangePicker, RangePickerEvent, TemporalValue, TimeRange,
    TimeRangePicker, TimeRangePickerEvent, ValueRange,
};

#[cfg(feature = "temporal")]
mod datetime_picker;
#[cfg(feature = "temporal")]
pub use datetime_picker::{DateTimePicker, DateTimePickerEvent};

mod command_palette;
pub use command_palette::{CommandItem, CommandPalette, CommandPaletteEvent};

mod select_field;
pub use select_field::{SelectField, SelectFieldEvent, SelectFieldValue};

mod composer;
mod todo_list;
pub use composer::{
    Composer, ComposerChip, ComposerContextEntry, ComposerContextSection, ComposerContextState,
    ComposerContextUsage, ComposerEvent, ComposerSubmission, bind_composer_keys,
};
pub use todo_list::{TodoList, TodoListItem, TodoListStatus};
mod prompt_editor;
pub use prompt_editor::{
    Newline as PromptEditorNewline, PastedImage, PromptEditor, PromptEditorEvent,
    bind_prompt_editor_keys,
};

mod group_list;
pub use group_list::{GroupList, GroupListEvent, GroupListGroup, GroupListHeader, GroupListItem};

mod operation_panel;
pub use operation_panel::{OperationPanel, StatusTone};
mod rounded_card;
pub use rounded_card::{RoundedCard, rounded_corners_mask};
mod collapse_panel;
pub use collapse_panel::{CollapsePanel, CollapsePanelContent, CollapsePanelEvent};

#[cfg(feature = "diff")]
mod diff_card;
#[cfg(feature = "diff")]
pub use diff_card::{
    DiffAnnotationSeverity, DiffCard, DiffCardEvent, DiffColors, DiffHunkAction, DiffLine,
    DiffLineAnnotation, DiffLineKind, DiffStyle, LARGE_DIFF_LINE_THRESHOLD, PreparedDiff,
    diff_lines,
};

#[cfg(feature = "diff")]
mod diff_view;
#[cfg(feature = "diff")]
pub use diff_view::{
    DiffViewContent, DiffViewFuture, DiffViewLoader, DiffViewPanel, DiffViewPanelConfig,
    DiffViewPanelEvent, DiffViewPeer, DiffViewToolbarContent, DiffViewToolbarItem,
};

#[cfg(feature = "diff")]
mod commit_detail;
#[cfg(feature = "diff")]
pub use commit_detail::{
    AUTO_EXPAND_FILE_LIMIT, CommitDetailFuture, CommitDetailLoader, CommitDetailPanel,
    CommitDetailPanelConfig, CommitDetailPanelEvent, CommitDetailToolbarContent,
    CommitDetailToolbarItem, CommitFileDiff, LocalCommitDetailLoader, parse_unified_diff_lines,
};

mod conflict_merge;
pub use conflict_merge::{
    ConflictChoice, ConflictHunk, ConflictKind, ConflictMergePanel, ConflictMergePanelConfig,
    ConflictMergePanelEvent, ConflictMergeToolbarContent, ConflictMergeToolbarItem,
    has_conflict_markers, parse_conflict_hunks, resolve_all_hunks, resolve_hunk_in_text,
};

mod scroll_chain;
pub use scroll_chain::ChainScroll;

#[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
mod webview;
#[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
pub use webview::{WebView, wry};

#[cfg(feature = "plugins")]
mod plugin_page;
#[cfg(feature = "plugins")]
pub use plugin_page::{PluginPage, PluginPageEvent};

mod menu;
pub use menu::{
    ContextMenu, DropdownMenu, MenuItem, TabContextAction, TabContextMenu, context_menu_surface,
    context_menu_surface_with_preferences, menu_check_item, menu_separator, menu_submenu_panel,
    menu_submenu_trigger,
};
mod popup_menu;
pub use popup_menu::{PopupMenuAction, PopupMenuEntry, open_context_popup};

mod image_masonry;
pub use image_masonry::{ImageMasonry, ImageMasonryEvent, ImageMasonryItem};

#[cfg(all(feature = "video", any(target_os = "macos", target_os = "windows")))]
mod video_player;
#[cfg(all(feature = "video", any(target_os = "macos", target_os = "windows")))]
pub use video_player::{VideoPlayer, VideoPlayerEvent, VideoSource, VideoState};

mod image_item;
pub use image_item::ImageItem;
mod image_stream;
pub use image_stream::{ImageStream, ImageStreamEvent, StreamWindow};

mod image_viewer;
pub use image_viewer::ImageViewer;

mod thumbnail_list;
pub use thumbnail_list::{ThumbnailItem, ThumbnailList, ThumbnailListEvent};

mod navigation_rail;
pub use navigation_rail::{NavigationGroup, NavigationItem, NavigationRail};

mod form;
pub use form::{
    FieldRow, Form, FormActions, FormField, FormSection, FormSubmit, SectionBlock, SettingRow,
};

mod side_drawer;
pub use side_drawer::{SideDrawer, SideDrawerPlacement};

mod surface;
pub use surface::{
    IslandSurface, OverlaySurface, ThemeSurfaceExt, glass_control_shadows, glass_island_shadows,
};

mod settings_registry;
pub use settings_registry::{
    SettingsContributor, SettingsGroupHeader, SettingsRegistry, SettingsSectionItem,
    settings_card, settings_page_container,
};

mod settings_ui;
pub use settings_ui::{
    SettingsCard, SettingsChoiceCard, SettingsDisclosureRow, SettingsEmptyCard, SettingsFooter,
    SettingsFormRow, SettingsNotice, SettingsPage, SettingsPageHeader, SettingsRow,
    SettingsSection,
};

#[cfg(feature = "terminal")]
mod terminal;
#[cfg(feature = "terminal")]
pub use terminal::{
    TERMINAL_KEY_CONTEXT, TerminalClear, TerminalColors, TerminalContextMenuBuilder,
    TerminalContextMenuInfo, TerminalCopy, TerminalCopyOrInterrupt, TerminalKeyInterceptor,
    TerminalLaunchConfig, TerminalLaunchResolver, TerminalLineContext, TerminalOutputLink,
    TerminalOverlayRenderer, TerminalPanel, TerminalPanelConfig, TerminalPanelEvent, TerminalPaste,
    TerminalShellConfig, TerminalStatus, TerminalTabLimitChecker, TerminalToolbarContent,
    TerminalToolbarItem, TerminalView, TerminalViewCustomizer, TerminalViewEvent,
    bind_terminal_keys, task_completion_script, terminal_output_color,
};
