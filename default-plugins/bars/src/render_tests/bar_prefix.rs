use super::fixtures::{tabs, Scene, Theme, ALL_MODES};
use super::harness::{Bar, Report};
use crate::painting::visible_text;
use insta::assert_snapshot;
use zellij_tile::graphemes::display_width;
use zellij_tile::prelude::*;

fn scene(mode: InputMode, simplified_ui: bool) -> Scene {
    Scene::default().with(|s| {
        s.mode = mode;
        s.simplified_ui = simplified_ui;
        s.hide_session_name = true;
        s.tabs = tabs(&["work", "logs", "shell"], 0);
    })
}

fn bar(role: &str, scene: Scene, show_mode: bool) -> Bar {
    Bar::new(
        &[
            ("role", role),
            ("hide_zellij", "true"),
            ("mode_indicator", if show_mode { "true" } else { "false" }),
        ],
        scene,
    )
}

#[test]
fn responsive_prefix_shrinks_and_can_be_disabled() {
    let _host = crate::test_host::bind();
    for role in ["tab-bar", "compact-bar"] {
        let mut bar = bar(role, scene(InputMode::Normal, true), true);
        for (cols, expected) in [(120, " NORMAL "), (28, " NORM "), (16, "N")] {
            let text = visible_text(&bar.raw(1, cols));
            assert!(text.starts_with(expected), "{role}, {cols}: {text:?}");
            assert!(!text.contains("Tessera"));
            assert!(text.contains("work"));
        }
        let mut bar = self::bar(role, scene(InputMode::Normal, true), false);
        let text = visible_text(&bar.raw(1, 120));
        assert!(!text.contains("Tessera") && !text.contains("NORMAL"));
        assert!(text.trim_start().starts_with("work"));
    }
}

#[test]
fn responsive_prefix_survives_extremely_narrow_bars() {
    let _host = crate::test_host::bind();
    for role in ["tab-bar", "compact-bar"] {
        for simplified_ui in [false, true] {
            let mut bar = bar(role, scene(InputMode::Normal, simplified_ui), true);
            for cols in 0..20 {
                let text = visible_text(&bar.raw(1, cols));
                assert!(display_width(&text) <= cols, "{role}, {cols}: {text:?}");
                if cols > 0 {
                    assert!(text.starts_with('N'), "{role}, {cols}: {text:?}");
                }
            }
        }
    }
}

#[test]
fn responsive_prefix_keeps_modes_and_attention_with_long_unicode_tabs() {
    let _host = crate::test_host::bind();
    for role in ["tab-bar", "compact-bar"] {
        for simplified_ui in [false, true] {
            for mode in ALL_MODES {
                let scene = scene(mode, simplified_ui).with(|s| {
                    s.tabs = tabs(&[&"日本e\u{301}".repeat(20), "logs", "shell"], 0);
                    s.active_tab_mut().attention.status = AttentionStatus::NeedsYou;
                });
                let mut bar = bar(role, scene, true);
                bar.broadcast(Event::SessionCountsUpdate(SessionCounts {
                    running: 3,
                    resumable_matching: 0,
                }));
                bar.broadcast(Event::GlobalAttentionUpdate(GlobalAttention {
                    counts: AttentionCounts {
                        needs_you: 1,
                        ..Default::default()
                    },
                    ..Default::default()
                }));
                for cols in [120, 80, 40, 28, 20] {
                    let raw = bar.raw(1, cols);
                    let text = visible_text(&raw);
                    assert!(
                        display_width(&text) <= cols,
                        "{role}, {mode:?}, {cols}: {text:?}"
                    );
                    assert!(
                        text.trim_start().chars().next().unwrap().is_ascii(),
                        "mode disappeared: {text:?}"
                    );
                    let columns = bar.column_map();
                    assert!(
                        !columns.contains("session indicator None"),
                        "{role}, {mode:?}, {cols}: {columns}"
                    );
                    assert!(
                        text.contains(if simplified_ui { "!" } else { "●" }),
                        "attention disappeared: {text:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn responsive_prefix_colors_and_click_regions() {
    let _host = crate::test_host::bind();
    let mut report = Report::new();
    for role in ["tab-bar", "compact-bar"] {
        for theme in [Theme::Rgb, Theme::EightBit] {
            for mode in [
                InputMode::Normal,
                InputMode::Locked,
                InputMode::Tmux,
                InputMode::Resize,
            ] {
                let scene = scene(mode, true).with(|s| s.theme = theme);
                let mut bar = bar(role, scene, true);
                for cols in [80, 28, 16] {
                    report.add(
                        &format!("{role}, {theme:?}, {mode:?}, {cols}"),
                        bar.screen_and_columns(1, cols),
                    );
                }
            }
        }
    }
    assert_snapshot!(report.finish());
}

#[test]
fn responsive_prefix_tracks_mode_events_and_slot_configuration() {
    let _host = crate::test_host::bind();
    let scene = scene(InputMode::Normal, true);
    for role in ["tab-bar", "compact-bar"] {
        let mut bar = bar(role, scene.clone(), true);
        bar.add_slot(
            2,
            &[
                ("role", role),
                ("hide_zellij", "false"),
                ("mode_indicator", "false"),
            ],
        );
        let mut mode_info = scene.mode_info();
        mode_info.mode = InputMode::Tmux;
        bar.send(Event::ModeUpdate(mode_info));
        let text = visible_text(&bar.raw(1, 80));
        assert!(text.starts_with(" TMUX "), "{text:?}");
        assert!(!text.contains("Tessera"));
        let column = bar.column_of(1, 80, "logs");
        let columns = bar.column_map();
        let targets = columns
            .lines()
            .find(|line| line.starts_with("click targets"))
            .unwrap();
        let target_map = targets.split('│').nth(1).unwrap();
        assert_eq!(target_map.chars().nth(column), Some('1'));
    }
}
