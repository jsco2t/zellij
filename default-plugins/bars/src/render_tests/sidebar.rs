use super::{fixtures::Scene, harness::Bar};

#[test]
fn sidebar_inbox_distinguishes_working_panes_from_running_sessions() {
    let _host = crate::test_host::bind();
    use zellij_tile::prelude::*;
    let items: Vec<_> = [
        AttentionStatus::Working,
        AttentionStatus::NeedsYou,
        AttentionStatus::Done,
    ]
    .into_iter()
    .enumerate()
    .map(|(id, status)| AttentionItem {
        pane_id: PaneId::Terminal(id as u32),
        tab_id: 0,
        tab_name: "work".into(),
        pane_title: format!("pane-{id}"),
        attention: PaneAttention {
            status,
            ..Default::default()
        },
    })
    .collect();
    let mut counts = AttentionCounts::default();
    for item in &items {
        counts.add(&item.attention);
    }
    let mut sessions = vec![(
        "alpha".into(),
        SessionAttention {
            items,
            counts,
            ..Default::default()
        },
    )];
    sessions.extend((1..5).map(|id| (format!("session-{id}"), SessionAttention::default())));
    let mut sidebar = Bar::new(&[("role", "sidebar")], Scene::default());
    sidebar.broadcast(Event::GlobalAttentionUpdate(GlobalAttention::build(
        "alpha", sessions,
    )));
    let expanded = sidebar.text_rows(16, 22);
    assert!(expanded[3].contains("Inbox:") && expanded[3].contains('›'));
    assert!(expanded[4].contains("1 working"), "{expanded:?}");
    assert!(expanded[5].contains("5 running"), "{expanded:?}");
    assert!(expanded[6].contains("1 need input"));
    for width in [3, 4] {
        let compact = sidebar.text_rows(16, width);
        assert!(compact[1].starts_with("i:"), "{compact:?}");
        assert!(compact[2].starts_with("1w"));
        assert!(compact[3].starts_with("5r"));
    }
}

#[test]
fn sidebar_working_count_includes_remote_work_but_running_count_is_local() {
    let _host = crate::test_host::bind();
    use zellij_tile::prelude::*;
    use zellij_utils::remote::RemoteHost;
    let items = [None, Some(MuteScope::Pane)]
        .into_iter()
        .enumerate()
        .map(|(id, muted)| AttentionItem {
            pane_id: PaneId::Terminal(id as u32),
            tab_id: 0,
            tab_name: "remote".into(),
            pane_title: "task".into(),
            attention: PaneAttention {
                status: AttentionStatus::Working,
                muted,
                ..Default::default()
            },
        })
        .collect::<Vec<_>>();
    let mut counts = AttentionCounts::default();
    for item in &items {
        counts.add(&item.attention);
    }
    let global = GlobalAttention::build_with_remote(
        "alpha",
        vec![("alpha".into(), SessionAttention::default())],
        vec![(
            RemoteHost::new("https://remote.invalid", "remote"),
            "remote".into(),
            SessionAttention {
                items,
                counts,
                ..Default::default()
            },
        )],
    );
    let mut sidebar = Bar::new(&[("role", "sidebar")], Scene::default());
    sidebar.broadcast(Event::GlobalAttentionUpdate(global));
    let rows = sidebar.text_rows(16, 22);
    assert!(rows[4].contains("1 working"));
    assert!(rows[5].contains("1 running"));
}

#[test]
fn sidebar_inbox_distinguishes_disabled_tracking_from_zero_work() {
    let _host = crate::test_host::bind();
    use zellij_tile::prelude::*;
    let mut sidebar = Bar::new(&[("role", "sidebar")], Scene::default());
    let mut global =
        GlobalAttention::build("alpha", vec![("alpha".into(), SessionAttention::default())]);
    sidebar.broadcast(Event::GlobalAttentionUpdate(global.clone()));
    assert!(sidebar.text_rows(16, 22)[4].contains("0 working"));
    global.attention_disabled = true;
    sidebar.broadcast(Event::GlobalAttentionUpdate(global));
    let expanded = sidebar.text_rows(16, 22);
    assert!(expanded[4].contains("- working"));
    assert!(expanded[5].contains("1 running"));
    assert!(expanded[6].contains("Attention disabled"));
    let compact = sidebar.text_rows(16, 4);
    assert!(compact[2].starts_with("-w"));
    assert!(compact[3].starts_with("1r"));
}

#[test]
fn sidebar_inbox_distinguishes_large_counts_without_losing_rail_suffixes() {
    let _host = crate::test_host::bind();
    use zellij_tile::prelude::*;
    let mut sidebar = Bar::new(&[("role", "sidebar")], Scene::default());
    let global = GlobalAttention {
        counts: AttentionCounts {
            working: 125,
            ..Default::default()
        },
        sessions: (0..120)
            .map(|id| GlobalSessionAttention {
                name: format!("s-{id}"),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    sidebar.broadcast(Event::GlobalAttentionUpdate(global));
    let expanded = sidebar.text_rows(16, 22);
    assert!(expanded[4].contains("125 working"));
    assert!(expanded[5].contains("120 running"));
    for width in [3, 4] {
        let compact = sidebar.text_rows(16, width);
        assert!(compact[2].starts_with("+w"));
        assert!(compact[3].starts_with("+r"));
    }
}

#[test]
fn sidebar_render_keeps_bracketed_mode_in_compact_width() {
    let _host = crate::test_host::bind();
    let mut bar = Bar::new(&[("role", "sidebar")], Scene::default());
    let rows = bar.text_rows(12, 3);
    assert_eq!(rows[0], "[N]");
    assert_eq!(rows[1], "i: ");
}

#[test]
fn sidebar_expanded_and_compact_modes_match_existing_bar_colors() {
    let _host = crate::test_host::bind();
    use zellij_server::styled_snapshot::plugin_grid;
    use zellij_tile::prelude::*;
    let mut colors = vec![];
    for mode in [InputMode::Normal, InputMode::Locked, InputMode::Pane] {
        let scene = Scene::default().with(|s| s.mode = mode);
        let mut top = Bar::new(
            &[
                ("role", "tab-bar"),
                ("mode_indicator", "true"),
                ("hide_zellij", "true"),
            ],
            scene.clone(),
        );
        let grid = plugin_grid(&top.raw(1, 120), 1, 120, scene.style(), false);
        let expected = grid.as_character_lines()[0][1].styles.foreground;
        colors.push(expected);
        let mut sidebar = Bar::new(&[("role", "sidebar")], scene.clone());
        for width in [3, 4, 22] {
            let grid = plugin_grid(&sidebar.raw(12, width), 12, width, scene.style(), false);
            assert_eq!(
                grid.as_character_lines()[if width > 4 { 1 } else { 0 }]
                    [if width > 4 { 2 } else { 1 }]
                .styles
                .foreground,
                expected,
                "{mode:?}, {width}"
            );
        }
    }
    assert_ne!(colors[0], colors[1]);
    assert_ne!(colors[0], colors[2]);
}

#[test]
fn sidebar_cursor_and_attention_have_distinct_rendered_highlights() {
    let _host = crate::test_host::bind();
    use zellij_server::styled_snapshot::plugin_grid;
    use zellij_tile::prelude::*;
    let scene = Scene::default().with(|s| {
        s.session_name = Some("alpha".into());
        s.tabs = vec![TabInfo {
            name: "editor".into(),
            tab_id: 42,
            active: true,
            ..Default::default()
        }];
    });
    let mut sidebar = Bar::new(&[("role", "sidebar")], scene.clone());
    sidebar.broadcast(Event::SessionUpdate(
        vec![SessionInfo {
            name: "alpha".into(),
            tabs: scene.tabs.clone(),
            panes: PaneManifest {
                panes: [(
                    0,
                    vec![PaneInfo {
                        id: 7,
                        title: "shell".into(),
                        is_focused: true,
                        attention: PaneAttention {
                            status: AttentionStatus::NeedsYou,
                            ..Default::default()
                        },
                        ..Default::default()
                    }],
                )]
                .into_iter()
                .collect(),
            },
            ..Default::default()
        }],
        vec![],
    ));
    let grid = plugin_grid(&sidebar.raw(12, 22), 12, 22, scene.style(), false);
    let lines = grid.as_character_lines();
    assert_ne!(
        lines[3][1].styles.background, lines[8][1].styles.background,
        "Inbox cursor must differ from active session"
    );
    assert_ne!(
        lines[10][5].styles.foreground, lines[8][1].styles.foreground,
        "blocked pane must differ from active session"
    );
    let text = sidebar.text_rows(12, 22);
    assert!(text[8].contains("* alpha"));
    assert!(text[9].contains("* editor"));
    assert!(text[10].contains("*! shell"));
}

#[test]
fn sidebar_round2_frame_and_pinned_inbox() {
    let _host = crate::test_host::bind();
    let mut sidebar = Bar::new(&[("role", "sidebar")], Scene::default());
    let text = sidebar.text_rows(12, 22);
    assert_eq!(text[0], "┌────────────────────┐");
    assert!(text[1].contains("NORMAL") && text[1].contains('‹'));
    assert!(text[3].contains("Inbox:") && text[3].contains('›'));
    assert!(text[4].contains("working") && text[5].contains("running"));
    assert!(text[7].contains("Sessions"));
    sidebar.send(zellij_tile::prelude::Event::Key("End".parse().unwrap()));
    let text = sidebar.text_rows(12, 22);
    assert!(text[3].contains("Inbox"));
    assert_eq!(sidebar.text_rows(12, 4)[0], "[N]│");
}

#[test]
fn sidebar_round2_counts_modal_items_and_input_urgency() {
    let _host = crate::test_host::bind();
    use zellij_tile::prelude::*;
    let mut sidebar = Bar::new(&[("role", "sidebar")], Scene::default());
    let mut global = GlobalAttention {
        items: [
            AttentionStatus::NeedsYou,
            AttentionStatus::Failed,
            AttentionStatus::Done,
            AttentionStatus::Working,
            AttentionStatus::Quiet,
            AttentionStatus::NewOutput,
            AttentionStatus::Idle,
        ]
        .into_iter()
        .enumerate()
        .map(|(id, status)| GlobalAttentionItem {
            session: "alpha".into(),
            is_current: true,
            host: None,
            item: AttentionItem {
                pane_id: PaneId::Terminal(id as u32),
                tab_id: 0,
                tab_name: "editor".into(),
                pane_title: "shell".into(),
                attention: PaneAttention {
                    status,
                    ..Default::default()
                },
            },
        })
        .collect(),
        ..GlobalAttention::default()
    };

    for item in &global.items {
        global.counts.add(&item.item.attention);
    }
    global.sessions.push(GlobalSessionAttention {
        name: "alpha".into(),
        is_current: true,
        ..Default::default()
    });
    sidebar.broadcast(Event::GlobalAttentionUpdate(global));
    let text = sidebar.text_rows(12, 22);
    assert!(text[4].contains("1 working"), "{:?}", text);
    assert!(text[5].contains("1 running"));
    assert!(text[6].contains("! 1 need input"));
}
#[test]
fn sidebar_round2_header_spans_width_with_distinct_background() {
    let _host = crate::test_host::bind();
    use zellij_server::styled_snapshot::plugin_grid;
    let scene = Scene::default();
    let mut sidebar = Bar::new(&[("role", "sidebar")], scene.clone());
    let grid = plugin_grid(&sidebar.raw(12, 22), 12, 22, scene.style(), false);
    let lines = grid.as_character_lines();
    assert!(sidebar.text_rows(12, 22)[1].contains("NORMAL"));
    assert_eq!(
        lines[1][2].styles.background,
        lines[1][18].styles.background
    );
    assert_ne!(lines[1][2].styles.background, lines[8][2].styles.background);
}

#[test]
fn sidebar_round2_all_modes_fit_the_full_header_and_compact_rail() {
    let _host = crate::test_host::bind();
    use zellij_tile::prelude::*;
    for mode in [
        InputMode::Normal,
        InputMode::Locked,
        InputMode::Pane,
        InputMode::Tab,
        InputMode::Resize,
        InputMode::Scroll,
        InputMode::EnterSearch,
        InputMode::Search,
        InputMode::RenameTab,
        InputMode::RenamePane,
        InputMode::Session,
        InputMode::Move,
        InputMode::Prompt,
        InputMode::Tmux,
        InputMode::RenameSession,
    ] {
        let mut sidebar = Bar::new(
            &[("role", "sidebar")],
            Scene::default().with(|s| s.mode = mode),
        );
        let expanded = sidebar.text_rows(12, 22);
        assert!(expanded[1].starts_with('│') && expanded[1].ends_with("‹│"));
        let compact = sidebar.text_rows(12, 4);
        assert!(compact[0].starts_with('[') && compact[0].ends_with("]│"));
    }
}

#[test]
fn sidebar_frame_uses_one_output_write() {
    let _host = crate::test_host::bind();
    let mut sidebar = Bar::new(&[("role", "sidebar")], Scene::default());
    crate::output::take_emissions();
    sidebar.raw(60, 22);
    assert_eq!(crate::output::take_emissions(), 1);
}
