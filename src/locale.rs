//! Localization presets and built-in UI copy tables for Glint components.

/// Built-in UI copy locale for Glint components.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GlintLocale {
    #[default]
    ZhCn,
    EnUs,
}

/// Static UI copy strings used by Glint controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiLabels {
    pub select_search_placeholder: &'static str,
    pub select_placeholder: &'static str,
    pub select_empty: &'static str,
    pub palette_search_placeholder: &'static str,
    pub palette_all_category: &'static str,
    pub palette_empty: &'static str,
    pub palette_hint_select: &'static str,
    pub palette_hint_execute: &'static str,
    pub palette_hint_close: &'static str,
    pub palette_hint_clear: &'static str,
    pub pagination_prev: &'static str,
    pub pagination_next: &'static str,
    pub calendar_today: &'static str,
    pub calendar_weekdays: [&'static str; 7],
}

const ZH_CN: UiLabels = UiLabels {
    select_search_placeholder: "搜索选项…",
    select_placeholder: "请选择",
    select_empty: "没有匹配的选项",
    palette_search_placeholder: "搜索命令…",
    palette_all_category: "全部",
    palette_empty: "没有匹配的结果",
    palette_hint_select: "选择",
    palette_hint_execute: "执行",
    palette_hint_close: "关闭",
    palette_hint_clear: "清空",
    pagination_prev: "‹ 上一页",
    pagination_next: "下一页 ›",
    calendar_today: "今天",
    calendar_weekdays: ["一", "二", "三", "四", "五", "六", "日"],
};

const EN_US: UiLabels = UiLabels {
    select_search_placeholder: "Search options…",
    select_placeholder: "Select…",
    select_empty: "No matching options",
    palette_search_placeholder: "Search commands…",
    palette_all_category: "All",
    palette_empty: "No matching results",
    palette_hint_select: "Select",
    palette_hint_execute: "Run",
    palette_hint_close: "Close",
    palette_hint_clear: "Clear",
    pagination_prev: "‹ Prev",
    pagination_next: "Next ›",
    calendar_today: "Today",
    calendar_weekdays: ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"],
};

impl GlintLocale {
    /// Returns the static UI copy table for this locale.
    pub const fn labels(self) -> &'static UiLabels {
        match self {
            Self::ZhCn => &ZH_CN,
            Self::EnUs => &EN_US,
        }
    }

    /// Formats the pagination footer summary string.
    pub fn pagination_summary(
        self,
        page: usize,
        total_items: Option<u64>,
        total_pages: Option<usize>,
        current_count: usize,
    ) -> String {
        match (self, total_items, total_pages) {
            (Self::ZhCn, Some(total), Some(pages)) => {
                format!("共 {total} 条 · 第 {page} / {pages} 页")
            }
            (Self::ZhCn, _, _) => format!("第 {page} 页 · 本页 {current_count} 条"),
            (Self::EnUs, Some(total), Some(pages)) => {
                format!("{total} total · Page {page} / {pages}")
            }
            (Self::EnUs, _, _) => format!("Page {page} · {current_count} items"),
        }
    }

    /// Formats a page-size button label.
    pub fn pagination_page_size(self, size: usize) -> String {
        match self {
            Self::ZhCn => format!("{size}/页"),
            Self::EnUs => format!("{size}/page"),
        }
    }

    /// Formats the calendar month/year header.
    pub fn calendar_month_year(self, year: i32, month: u32) -> String {
        match self {
            Self::ZhCn => format!("{year} 年 {month} 月"),
            Self::EnUs => {
                let month_name = match month {
                    1 => "Jan",
                    2 => "Feb",
                    3 => "Mar",
                    4 => "Apr",
                    5 => "May",
                    6 => "Jun",
                    7 => "Jul",
                    8 => "Aug",
                    9 => "Sep",
                    10 => "Oct",
                    11 => "Nov",
                    12 => "Dec",
                    _ => "",
                };
                format!("{month_name} {year}")
            }
        }
    }

    /// Formats the overflow task count indicator inside a calendar cell.
    pub fn calendar_more_tasks(self, remaining: usize, has_shown: bool) -> String {
        match self {
            Self::ZhCn if has_shown => format!("另 {remaining} 项任务"),
            Self::ZhCn => format!("{remaining} 项任务"),
            Self::EnUs if has_shown => format!("+{remaining} more"),
            Self::EnUs => format!("{remaining} tasks"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_locale_preserves_zh_cn_copy() {
        assert_eq!(GlintLocale::default(), GlintLocale::ZhCn);
        let labels = GlintLocale::default().labels();
        assert_eq!(labels.select_placeholder, "请选择");
        assert_eq!(labels.palette_all_category, "全部");
        assert_eq!(labels.pagination_prev, "‹ 上一页");
        assert_eq!(labels.calendar_today, "今天");
        assert_eq!(
            GlintLocale::ZhCn.pagination_summary(2, Some(50), Some(5), 10),
            "共 50 条 · 第 2 / 5 页"
        );
        assert_eq!(
            GlintLocale::ZhCn.calendar_month_year(2026, 4),
            "2026 年 4 月"
        );
        assert_eq!(
            GlintLocale::ZhCn.calendar_more_tasks(3, true),
            "另 3 项任务"
        );
    }

    #[test]
    fn en_us_locale_provides_english_copy_and_formatters() {
        let labels = GlintLocale::EnUs.labels();
        assert_eq!(labels.select_placeholder, "Select…");
        assert_eq!(labels.palette_all_category, "All");
        assert_eq!(labels.pagination_next, "Next ›");
        assert_eq!(labels.calendar_weekdays[0], "Mon");
        assert_eq!(
            GlintLocale::EnUs.pagination_summary(2, Some(50), Some(5), 10),
            "50 total · Page 2 / 5"
        );
        assert_eq!(
            GlintLocale::EnUs.pagination_summary(1, None, None, 12),
            "Page 1 · 12 items"
        );
        assert_eq!(GlintLocale::EnUs.pagination_page_size(50), "50/page");
        assert_eq!(GlintLocale::EnUs.calendar_month_year(2026, 4), "Apr 2026");
        assert_eq!(GlintLocale::EnUs.calendar_more_tasks(2, false), "2 tasks");
        assert_eq!(GlintLocale::EnUs.calendar_more_tasks(2, true), "+2 more");
    }
}
