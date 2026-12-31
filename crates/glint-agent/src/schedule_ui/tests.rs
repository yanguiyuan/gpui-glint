use super::*;

#[gpui::test]
fn save_uses_current_session_and_edit_preserves_original_binding(cx: &mut gpui::TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sessions.json");
    let host = cx.new(|cx| AgentWorkspace::with_path(path.clone(), cx));
    let provider = Uuid::new_v4();
    let view = host.update(cx, |host, _| {
        host.history.active_mut().project = Some(dir.path().to_owned());
        host.catalog.active = Some(provider);
        host.catalog.active_model = "first".into();
        assert!(host.schedule.scheduler_task.is_some());
        host.schedule.view.clone()
    });
    view.update(cx, |view, cx| {
        view.new_schedule(cx);
        view.editor
            .title
            .update(cx, |e, cx| e.set_value("任务", cx));
        view.editor
            .prompt
            .update(cx, |e, cx| e.set_value("提示词", cx));
        view.editor.date.update(cx, |e, cx| {
            e.set_selected(Some(Local::now().date_naive().succ_opt().unwrap()), cx)
        });
        view.editor.repeat = 1;
        view.editor.wake_mode = 1;
        cx.emit(ScheduleEvent::SaveRequested);
    });
    let id = host.update(cx, |host, _| {
        host.catalog.active_model = "second".into();
        host.history.active_mut().project = None;
        let store = host.schedule.schedules.lock().unwrap();
        assert_eq!(store.tasks.len(), 1);
        store.tasks[0].id
    });
    view.update(cx, |view, cx| {
        assert!(!view.editor.open);
        view.edit_schedule(id, cx);
        assert_eq!(view.editor.repeat, 1);
        assert_eq!(view.editor.wake_mode, 1);
        view.editor
            .title
            .update(cx, |entry, cx| entry.set_value("改名", cx));
        cx.emit(ScheduleEvent::SaveRequested);
    });
    // The projection belongs to the view. Release unrelated workspace workers
    // before advancing the deterministic GPUI test scheduler.
    drop(host);
    cx.update(|_| ());
    cx.run_until_parked();
    view.update(cx, |view, cx| {
        assert!(!view.calendar_refresh.is_loading());
        assert_eq!(view.tasks.len(), 1);
        let task = &view.tasks[0];
        assert_eq!(task.title, "改名");
        assert_eq!(task.project.as_deref(), Some(dir.path()));
        assert_eq!(task.provider_id, Some(provider));
        assert_eq!(task.model, "first");
        assert_eq!(view.selected_date(cx), task.run_at.date_naive());
        view.remove_schedule(id, cx);
    });
    cx.run_until_parked();
    view.update(cx, |view, _| assert!(view.tasks.is_empty()));
    assert!(database::load_schedules(&path).unwrap().unwrap().is_empty());
}

#[gpui::test]
fn validation_and_date_selection_stay_in_view(cx: &mut gpui::TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(Mutex::new(
        schedules::ScheduleStore::open(dir.path().join("schedules.json")).unwrap(),
    ));
    let view = cx.new(|cx| ScheduleView::new(dir.path().join("sessions.json"), store.clone(), cx));
    let sidebar = cx.new(|cx| ScheduleSidebar::new(view.clone(), cx));
    let calendar = view.update(cx, |view, cx| {
        view.new_schedule(cx);
        view.editor
            .time
            .update(cx, |time, cx| time.set_value("25:99", cx));
        view.save_schedule(
            ScheduleDefaults {
                partner_id: None,
                project: None,
                provider_id: None,
                model: String::new(),
            },
            cx,
        );
        assert!(view.editor.open);
        assert_eq!(view.editor.notice.as_deref(), Some("时间格式应为 HH:MM"));
        assert!(store.lock().unwrap().tasks.is_empty());
        view.calendar.clone()
    });
    let tomorrow = Local::now().date_naive().succ_opt().unwrap();
    calendar.update(cx, |calendar, cx| {
        calendar.set_selected(tomorrow, cx);
        cx.emit(CalendarEvent::DateSelected(tomorrow));
    });
    sidebar.update(cx, |sidebar, cx| {
        let view = sidebar.view.read(cx);
        assert!(!view.editor.open);
        assert_eq!(view.selected_date(cx), tomorrow);
    });
}
