use super::*;
use gpui::AppContext;

struct TableView(gpui::Entity<DataTable>);
impl Render for TableView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().flex().flex_col().child(self.0.clone())
    }
}

#[gpui::test]
fn scrollbar_drags_to_both_ends_and_releases_outside_table(cx: &mut gpui::TestAppContext) {
    let table = cx.new(|cx| {
        DataTable::new(
            cx,
            [TableColumn::new("域名", 180.).flexible()],
            (0..10_000).map(|index| {
                TableRow::new(format!("row-{index}"), [TableCell::text(index.to_string())])
            }),
        )
        .document()
        .compact()
        .max_height(200.)
        .add_row("添加")
    });
    let (_, window) = cx.add_window_view(|_, _| TableView(table.clone()));
    let rail = window.debug_bounds("table-scrollbar").unwrap();
    let add = window.debug_bounds("table-add-row").unwrap();
    let header = window.debug_bounds("table-header").unwrap();
    for (start, end, expected) in [
        (rail.top() + px(4.), rail.bottom() + px(80.), true),
        (rail.bottom() - px(4.), rail.top() - px(80.), false),
    ] {
        window.simulate_mouse_move(
            gpui::point(rail.center().x, start),
            None,
            gpui::Modifiers::default(),
        );
        window.simulate_event(gpui::MouseDownEvent {
            position: gpui::point(rail.center().x, start),
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        });
        table.read_with(window, |table, _| {
            assert!(table.row_list.is_scrollbar_dragging())
        });
        let target = gpui::point(rail.right() + px(100.), end);
        window.simulate_event(gpui::MouseMoveEvent {
            position: target,
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        });
        window.simulate_event(gpui::MouseUpEvent {
            position: target,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        });
        table.read_with(window, |table, _| {
            assert!(!table.row_list.is_scrollbar_dragging());
            if expected {
                assert!(table.row_list.logical_scroll_top().item_ix > 9_990);
            } else {
                assert_eq!(table.row_list.logical_scroll_top().item_ix, 0);
            }
        });
        assert_eq!(window.debug_bounds("table-add-row").unwrap(), add);
        assert_eq!(window.debug_bounds("table-header").unwrap(), header);
    }
}

#[gpui::test]
fn search_filters_before_sorting_and_paging_and_restores_all_rows(
    cx: &mut gpui::TestAppContext,
) {
    let table = cx.new(|cx| {
        DataTable::new(
            cx,
            [TableColumn::new("域名", 180.).sortable()],
            ["a.test", "other", "B.TEST", "中文.test", "last"]
                .into_iter()
                .enumerate()
                .map(|(index, text)| TableRow::new(index.to_string(), [TableCell::text(text)])),
        )
        .page_size(2)
        .max_height(200.)
    });
    let (_, window) = cx.add_window_view(|_, _| TableView(table.clone()));
    table.update(window, |table, cx| {
        table.set_search_query("  TeSt  ", cx);
        assert_eq!(table.order().as_ref(), &[0, 2, 3]);
        assert_eq!(table.page_count(), 2);
        table.change_page(1, cx);
    });
    table.read_with(window, |table, _| {
        assert_eq!(table.page_cache.as_deref().unwrap().as_slice(), &[3])
    });
    table.update(window, |table, cx| {
        table.sort_column(0, cx);
        assert_eq!(table.order().as_ref(), &[2, 0, 3]);
        table.set_search_query("中文", cx);
        assert_eq!(table.order().as_ref(), &[3]);
        table.set_search_query("missing", cx);
        assert_eq!(table.matching_row_count(), 0);
        assert_eq!(table.page_count(), 1);
        assert_eq!(table.page, 0);
    });
    assert!(window.debug_bounds("table-empty-state").is_some());
    table.update(window, |table, cx| {
        table.set_search_query("", cx);
        assert_eq!(table.matching_row_count(), 5);
        assert_eq!(table.rows.len(), 5);
    });
}

#[gpui::test]
fn virtual_rows_bound_render_work_and_preserve_offscreen_editing(
    cx: &mut gpui::TestAppContext,
) {
    let calls = Rc::new(std::cell::Cell::new(0usize));
    let entry = cx.new(|cx| super::super::TextEntry::new(cx, "域名", "original"));
    let table = cx.new(|cx| {
        DataTable::new(
            cx,
            [TableColumn::new("域名", 180.).flexible()],
            (0..10_000).map(|index| {
                let calls = calls.clone();
                let entry = entry.clone();
                TableRow::new(
                    format!("row-{index}"),
                    [TableCell::custom(move || {
                        calls.set(calls.get() + 1);
                        // Different heights must remain supported by the virtual list.
                        let cell = div().h(px(if index % 7 == 0 { 64. } else { 32. }));
                        if index == 0 {
                            cell.child(entry.clone())
                        } else {
                            cell.child(index.to_string())
                        }
                    })],
                )
            }),
        )
        .document()
        .compact()
        .max_height(420.)
        .add_row("添加行")
    });
    let (_, window) = cx.add_window_view(|_, _| TableView(table.clone()));
    assert!(
        calls.get() < 100,
        "initial render built {} cells",
        calls.get()
    );
    let viewport = window.debug_bounds("table-body-scroll").unwrap();
    let header = window.debug_bounds("table-header").unwrap();
    window.update(|window, cx| window.focus(&entry.read(cx).focus_handle(cx), cx));
    calls.set(0);
    window.simulate_event(gpui::ScrollWheelEvent {
        position: viewport.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-1_000_000.))),
        ..Default::default()
    });
    assert!(calls.get() < 100, "scroll built {} cells", calls.get());
    assert_eq!(window.debug_bounds("table-header").unwrap(), header);
    let add = window.debug_bounds("table-add-row").unwrap();
    assert!(
        add.top() >= viewport.bottom()
            && add.bottom() <= window.debug_bounds("data-table").unwrap().bottom()
    );
    window.update(|window, cx| assert!(entry.read(cx).focus_handle(cx).is_focused(window)));
    window.simulate_input(" edited");
    assert_eq!(
        entry.read_with(window, |entry, _| entry.value().to_owned()),
        "original edited"
    );
    window.simulate_resize(gpui::size(px(800.), px(600.)));
    table.update(window, |table, cx| {
        assert!(table.row_list.logical_scroll_top().item_ix > 9_900);
        table.row_list.scroll_to(gpui::ListOffset::default());
        cx.notify();
    });
    window.run_until_parked();
    assert_eq!(
        entry.read_with(window, |entry, _| entry.value().to_owned()),
        "original edited"
    );
}

#[gpui::test]
fn virtual_sort_paging_keyboard_and_row_removal_keep_correct_rows(
    cx: &mut gpui::TestAppContext,
) {
    let table = cx.new(|cx| {
        DataTable::new(
            cx,
            [TableColumn::new("数值", 180.).sortable()],
            (0..200).map(|index| {
                TableRow::new(
                    format!("row-{index}"),
                    [TableCell::text(index.to_string()).sort_number(index as f64)],
                )
            }),
        )
        .page_size(50)
        .max_height(200.)
    });
    let (_, window) = cx.add_window_view(|_, _| TableView(table.clone()));
    table.update(window, |table, cx| {
        table.change_page(1, cx);
        table.keyboard("down", cx);
    });
    table.update(window, |table, cx| {
        assert_eq!(table.anchor.as_deref(), Some("row-50"));
        assert_eq!(table.list_row_ids[0], "row-50");
        let old = table.order();
        assert!(Rc::ptr_eq(&old, &table.order()));
        table.sort_column(0, cx);
        table.sort_column(0, cx);
    });
    table.update(window, |table, cx| {
        assert_eq!(table.page, 0);
        assert_eq!(table.list_row_ids[0], "row-199");
        table.row_list.scroll_to(gpui::ListOffset {
            item_ix: 20,
            offset_in_item: px(0.),
        });
        cx.notify();
    });
    let (anchor, top) = table.read_with(window, |table, _| {
        let top = table.row_list.logical_scroll_top().item_ix;
        (table.list_row_ids[top].clone(), top)
    });
    assert!(top > 0);
    table.update(window, |table, cx| {
        let rows = table
            .rows
            .iter()
            .filter(|row| row.id.as_ref() != "row-199")
            .cloned()
            .collect::<Vec<_>>();
        table.set_rows(rows, cx);
    });
    table.read_with(window, |table, _| {
        assert_eq!(
            table.list_row_ids[table.row_list.logical_scroll_top().item_ix],
            anchor
        );
    });
}

#[gpui::test]
fn max_height_scrolls_rows_with_fixed_header_and_footer(cx: &mut gpui::TestAppContext) {
    struct View(gpui::Entity<DataTable>);
    impl Render for View {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().flex().flex_col().child(self.0.clone())
        }
    }
    for document in [false, true] {
        for compact in [false, true] {
            let table = cx.new(|cx| {
                let table = DataTable::new(
                    cx,
                    [TableColumn::new("名称", 180.).flexible()],
                    (0..100).map(|index| {
                        TableRow::new(
                            format!("row-{index}"),
                            [TableCell::text(index.to_string())],
                        )
                    }),
                )
                .page_size(100)
                .add_row("添加行")
                .max_height(200.);
                let table = if document { table.document() } else { table };
                if compact { table.compact() } else { table }
            });
            let (_, window) = cx.add_window_view(|_, _| View(table.clone()));
            let bounds = window.debug_bounds("data-table").unwrap();
            let header = window.debug_bounds("table-header").unwrap();
            let viewport = window.debug_bounds("table-body-scroll").unwrap();
            let footer = window.debug_bounds("table-footer");
            assert_eq!(bounds.size.height, px(200.));
            assert!(viewport.size.height > px(0.));
            assert!(viewport.bottom() <= bounds.bottom());
            assert_eq!(header.bottom(), viewport.top());
            assert_eq!(footer.is_none(), document);
            window.simulate_event(gpui::ScrollWheelEvent {
                position: viewport.center(),
                delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-10000.))),
                ..Default::default()
            });
            table.update(window, |table, _| {
                assert!(
                    table.row_list.scroll_px_offset_for_scrollbar().y < px(-1000.),
                    "offset={:?} viewport={:?} list={:?} max={:?}",
                    table.row_list.scroll_px_offset_for_scrollbar(),
                    viewport,
                    table.row_list.viewport_bounds(),
                    table.row_list.max_offset_for_scrollbar()
                );
            });
            assert_eq!(window.debug_bounds("table-header").unwrap(), header);
            assert_eq!(window.debug_bounds("table-footer"), footer);
            let add = window.debug_bounds("table-add-row").unwrap();
            assert!(
                add.top() >= viewport.bottom()
                    && add.bottom() <= window.debug_bounds("data-table").unwrap().bottom()
            );
            table.update(window, |table, cx| {
                table.set_rows([TableRow::new("one", [TableCell::text("一行")])], cx);
            });
            assert!(window.debug_bounds("data-table").unwrap().size.height < px(200.));
            table.update(window, |table, _| {
                assert_eq!(table.row_list.max_offset_for_scrollbar().y, px(0.));
            });
        }
    }
}

#[gpui::test]
fn empty_state_row_matches_data_height_and_keeps_add_action(cx: &mut gpui::TestAppContext) {
    for compact in [false, true] {
        let (table, window) = cx.add_window_view(|_, cx| {
            let table = DataTable::new(cx, [TableColumn::new("名称", 180.).flexible()], [])
                .empty_row("暂无 Cookie 字段覆盖。")
                .add_row("添加 Cookie 字段覆盖");
            if compact { table.compact() } else { table }
        });
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let received = events.clone();
        let _subscription = window.update(|_, cx| {
            cx.subscribe(&table, move |_, event, _| {
                received.borrow_mut().push(event.clone())
            })
        });
        let empty = window.debug_bounds("table-empty-state").unwrap();
        let add = window.debug_bounds("table-add-row").unwrap();
        assert_eq!(empty.size.height, px(if compact { 34. } else { 53. }));
        assert_eq!(empty.bottom(), add.top());
        assert_eq!(empty.size.width, add.size.width);
        window.simulate_click(empty.center(), gpui::Modifiers::default());
        assert!(
            events.borrow().is_empty(),
            "the empty state must not select a data row"
        );
        window.simulate_click(add.center(), gpui::Modifiers::default());
        assert!(matches!(events.borrow().as_slice(), [TableEvent::AddRow]));
        table.update(window, |table, cx| {
            assert!(table.rows.is_empty() && table.selected.is_empty());
            table.set_rows([TableRow::new("cookie", [TableCell::text("session")])], cx);
        });
        assert!(window.debug_bounds("table-empty-state").is_none());
        table.update(window, |table, cx| table.set_rows([], cx));
        assert!(window.debug_bounds("table-empty-state").is_some());
        table.update(window, |table, cx| table.set_empty_row(None, cx));
        assert_eq!(
            window
                .debug_bounds("table-empty-state")
                .unwrap()
                .size
                .height,
            px(120.)
        );
    }
}

#[test]
fn numeric_values_sort_numerically() {
    assert_eq!(
        TableCell::mono("820M")
            .sort_number(820.)
            .compare(&TableCell::mono("1.8G").sort_number(1800.)),
        Ordering::Less
    );
    assert_eq!(
        TableCell::mono("—").compare(&TableCell::mono("1.8G").sort_number(1800.)),
        Ordering::Greater
    );
}
#[test]
fn page_links_keep_endpoints_and_current_page() {
    assert_eq!(
        page_links(4, 10),
        vec![Some(0), None, Some(3), Some(4), Some(5), None, Some(9)]
    );
    assert_eq!(page_links(0, 1), vec![Some(0)]);
    assert_eq!(page_links(2, 3), vec![Some(0), Some(1), Some(2)]);
}
#[test]
fn duplicate_ids_cannot_alias_selection() {
    let rows = unique_rows([
        TableRow::new("a", []),
        TableRow::new("a", []),
        TableRow::new("b", []),
    ]);
    assert_eq!(rows.len(), 2);
}

#[gpui::test]
fn flex_weight_shares_width_proportionally_and_updates_in_place(cx: &mut gpui::TestAppContext) {
    let table = cx.new(|cx| {
        DataTable::new(
            cx,
            [
                TableColumn::new("序号", 60.),
                TableColumn::new("名称", 100.).flex_weight(1.),
                TableColumn::new("说明", 100.).flex_weight(3.),
            ],
            [TableRow::new(
                "row-0",
                [
                    TableCell::text("1"),
                    TableCell::text("短名称"),
                    TableCell::text("一段比较长的说明文本"),
                ],
            )],
        )
        .document()
    });
    let (_, window) = cx.add_window_view(|_, _| TableView(table.clone()));
    window.simulate_resize(gpui::size(px(800.), px(400.)));
    window.run_until_parked();

    let c0 = window.debug_bounds("table-header-cell-0").unwrap();
    let c1 = window.debug_bounds("table-header-cell-1").unwrap();
    let c2 = window.debug_bounds("table-header-cell-2").unwrap();
    assert_eq!(c0.size.width, px(60.));
    assert!(c2.size.width > c1.size.width * 2.5);

    table.update(window, |table, cx| {
        table.set_column_layouts(&[(60., 0.), (100., 3.), (100., 1.)], cx);
    });
    window.run_until_parked();

    let c0_after = window.debug_bounds("table-header-cell-0").unwrap();
    let c1_after = window.debug_bounds("table-header-cell-1").unwrap();
    let c2_after = window.debug_bounds("table-header-cell-2").unwrap();
    assert_eq!(c0_after.size.width, px(60.));
    assert!(c1_after.size.width > c2_after.size.width * 2.5);
}
