use std::collections::BTreeMap;
use zellij_tile::prelude::*;

#[derive(Debug, Default)]
pub struct BrowserModel {
    pub sessions: Vec<SessionInfo>,
    pub suggestions: Vec<SessionSuggestion>,
    pub previews: BTreeMap<String, Vec<SessionPreviewTab>>,
}

impl BrowserModel {
    pub fn set_suggestions(&mut self, suggestions: Vec<SessionSuggestion>) {
        self.suggestions = suggestions.into_iter().filter(|s| s.is_running).collect();
    }

    pub fn set_preview(&mut self, preview: &SessionPreview) -> bool {
        if preview.error.is_some() {
            return false;
        }
        let changed = self
            .previews
            .get(&preview.session_name)
            .map(|old| !same_preview_structure(old, &preview.tabs))
            .unwrap_or(false);
        self.previews
            .insert(preview.session_name.clone(), preview.tabs.clone());
        changed
    }
    pub fn replace_sessions(&mut self, mut sessions: Vec<SessionInfo>) {
        // Disk-backed scans can omit this process when metadata persistence is
        // disabled. They must not erase live focus history from SessionUpdate.
        if !sessions.iter().any(|s| s.is_current_session) {
            if let Some(current) = self.sessions.iter().find(|s| s.is_current_session) {
                if let Some(scanned) = sessions.iter_mut().find(|s| s.name == current.name) {
                    scanned.is_current_session = true;
                    if scanned.tabs.is_empty() {
                        scanned.tabs = current.tabs.clone();
                    }
                    if scanned.panes.panes.is_empty() {
                        scanned.panes = current.panes.clone();
                    }
                    if scanned.pane_history.is_empty() {
                        scanned.pane_history = current.pane_history.clone();
                    }
                    if scanned.plugins.is_empty() {
                        scanned.plugins = current.plugins.clone();
                    }
                } else {
                    sessions.push(current.clone());
                }
            }
        }
        self.sessions = sessions;
    }
    pub fn sessions_for(
        &self,
        current: Option<&str>,
        tabs: Option<&[TabInfo]>,
        panes: Option<&PaneManifest>,
        inventory: Option<&GlobalAttention>,
    ) -> Vec<SessionInfo> {
        let mut sessions = self.sessions.clone();
        let inventory = inventory.filter(|g| !g.sessions.is_empty());
        if let Some(global) = inventory {
            sessions.retain(|s| {
                s.is_current_session
                    || global
                        .sessions
                        .iter()
                        .any(|entry| entry.host.is_none() && entry.name == s.name)
            });
            for entry in global.sessions.iter().filter(|s| s.host.is_none()) {
                if !sessions.iter().any(|s| s.name == entry.name) {
                    sessions.push(SessionInfo {
                        name: entry.name.clone(),
                        is_current_session: entry.is_current,
                        ..Default::default()
                    });
                }
            }
        }
        for summary in self.suggestions.iter().filter(|s| {
            s.is_running
                && inventory
                    .map(|g| {
                        g.sessions
                            .iter()
                            .any(|entry| entry.host.is_none() && entry.name == s.name)
                    })
                    .unwrap_or(true)
        }) {
            if let Some(session) = sessions.iter_mut().find(|s| s.name == summary.name) {
                if session.tabs.is_empty() {
                    let data = summary_session(summary);
                    session.tabs = data.tabs;
                    session.panes = data.panes;
                }
            } else {
                sessions.push(summary_session(summary));
            }
        }
        for (name, tabs) in &self.previews {
            if !self
                .sessions
                .iter()
                .any(|s| s.name == *name && !s.tabs.is_empty())
            {
                if let Some(session) = sessions.iter_mut().find(|s| s.name == *name) {
                    let preview = summary_session(&SessionSuggestion {
                        name: name.clone(),
                        tabs: tabs.clone(),
                        ..Default::default()
                    });
                    session.tabs = preview.tabs;
                    session.panes = preview.panes;
                }
            }
        }
        {
            let current = current.or_else(|| {
                inventory
                    .map(|g| g.current_session.as_str())
                    .filter(|n| !n.is_empty())
            });
            if let Some(name) = current {
                if !sessions.iter().any(|s| s.name == name) {
                    sessions.push(SessionInfo {
                        name: name.into(),
                        ..Default::default()
                    });
                }
            }
            for session in &mut sessions {
                // Session names may be absent during initialization.
                // SessionUpdate still identifies the local session authoritatively.
                if let Some(name) = current {
                    session.is_current_session = session.name == name;
                }
                if session.is_current_session {
                    if let Some(tabs) = tabs {
                        session.tabs = tabs.to_vec();
                    }
                    if let Some(panes) = panes {
                        session.panes = panes.clone();
                    }
                }
            }
        }
        sessions.sort_by(|a, b| a.name.cmp(&b.name));
        sessions
    }
}
pub fn same_preview_structure(left: &[SessionPreviewTab], right: &[SessionPreviewTab]) -> bool {
    left.len() == right.len()
        && left.iter().zip(right).all(|(a, b)| {
            a.name == b.name
                && a.panes
                    .iter()
                    .map(|p| (p.id, p.is_plugin))
                    .eq(b.panes.iter().map(|p| (p.id, p.is_plugin)))
        })
}
pub fn summary_session(summary: &SessionSuggestion) -> SessionInfo {
    let tabs = summary
        .tabs
        .iter()
        .enumerate()
        .map(|(position, tab)| TabInfo {
            name: tab.name.clone(),
            active: tab.active,
            position,
            tab_id: position,
            ..Default::default()
        })
        .collect();
    let panes = summary
        .tabs
        .iter()
        .enumerate()
        .map(|(position, tab)| {
            (
                position,
                tab.panes
                    .iter()
                    .map(|pane| PaneInfo {
                        id: pane.id,
                        is_plugin: pane.is_plugin,
                        title: pane.title.clone(),
                        is_focused: pane.focused,
                        ..Default::default()
                    })
                    .collect(),
            )
        })
        .collect();
    SessionInfo {
        name: summary.name.clone(),
        tabs,
        panes: PaneManifest { panes },
        connected_clients: summary.connected_clients,
        ..Default::default()
    }
}
pub fn pane_id(pane: &PaneInfo) -> PaneId {
    if pane.is_plugin {
        PaneId::Plugin(pane.id)
    } else {
        PaneId::Terminal(pane.id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActivationTarget {
    pub tab_position: usize,
    pub pane_id: Option<PaneId>,
}

/// Resolve content identity only. Switching, closing, and popup policy are view effects.
pub fn resolve_activation(
    session: &SessionInfo,
    tab_id: Option<usize>,
    preferred: Option<PaneId>,
    allowed: impl Fn(&PaneInfo) -> bool,
) -> Option<ActivationTarget> {
    let tab = tab_id
        .and_then(|id| session.tabs.iter().find(|t| t.tab_id == id))
        .or_else(|| session.tabs.iter().find(|t| t.active))
        .or_else(|| session.tabs.first())?;
    let candidates: Vec<_> = session
        .panes
        .panes
        .get(&tab.position)
        .into_iter()
        .flatten()
        .filter(|p| allowed(p))
        .map(|p| (pane_id(p), p.is_focused))
        .collect();
    Some(resolve_pane_target(tab.position, &candidates, preferred))
}

pub fn resolve_pane_target(
    tab_position: usize,
    candidates: &[(PaneId, bool)],
    preferred: Option<PaneId>,
) -> ActivationTarget {
    ActivationTarget {
        tab_position,
        pane_id: preferred
            .filter(|p| candidates.iter().any(|(id, _)| id == p))
            .or_else(|| {
                candidates
                    .iter()
                    .find(|(_, focused)| *focused)
                    .or_else(|| candidates.first())
                    .map(|(id, _)| *id)
            }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn current_client_overlay_and_preview_fallback_preserve_identity() {
        let mut model = BrowserModel::default();
        model.replace_sessions(vec![SessionInfo {
            name: "work".into(),
            is_current_session: true,
            ..Default::default()
        }]);
        model.set_suggestions(vec![SessionSuggestion {
            name: "peer".into(),
            is_running: true,
            tabs: vec![SessionPreviewTab {
                name: "remote".into(),
                panes: vec![SessionPreviewPane {
                    id: 9,
                    title: "agent".into(),
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        }]);
        let tabs = vec![TabInfo {
            tab_id: 42,
            position: 3,
            active: true,
            ..Default::default()
        }];
        let panes = PaneManifest {
            panes: [(
                3,
                vec![PaneInfo {
                    id: 7,
                    is_plugin: true,
                    is_focused: true,
                    ..Default::default()
                }],
            )]
            .into_iter()
            .collect(),
        };
        let sessions = model.sessions_for(Some("work"), Some(&tabs), Some(&panes), None);
        let work = sessions.iter().find(|s| s.name == "work").unwrap();
        assert_eq!(
            resolve_activation(work, Some(42), None, |_| true),
            Some(ActivationTarget {
                tab_position: 3,
                pane_id: Some(PaneId::Plugin(7))
            })
        );
        let peer = sessions.iter().find(|s| s.name == "peer").unwrap();
        assert_eq!(peer.panes.panes[&0][0].id, 9);
        assert_eq!(peer.panes.panes[&0][0].title, "agent");
    }
    #[test]
    fn snapshots_without_current_session_do_not_erase_live_history() {
        let mut model = BrowserModel::default();
        model.replace_sessions(vec![SessionInfo {
            name: "work".into(),
            is_current_session: true,
            tabs: vec![TabInfo {
                tab_id: 42,
                ..Default::default()
            }],
            ..Default::default()
        }]);
        model.replace_sessions(vec![]);
        assert_eq!(model.sessions[0].tabs[0].tab_id, 42);
        assert!(model.sessions[0].is_current_session);
    }
}

#[cfg(test)]
mod reconciliation_tests {
    use super::*;
    #[test]
    fn failed_preview_preserves_the_last_successful_identity() {
        let mut model = BrowserModel::default();
        let tabs = vec![SessionPreviewTab {
            name: "dev".into(),
            panes: vec![SessionPreviewPane {
                id: 7,
                ..Default::default()
            }],
            ..Default::default()
        }];
        model.set_preview(&SessionPreview {
            session_name: "peer".into(),
            tabs: tabs.clone(),
            ..Default::default()
        });
        assert!(!model.set_preview(&SessionPreview {
            session_name: "peer".into(),
            error: Some("gone".into()),
            ..Default::default()
        }));
        assert_eq!(model.previews["peer"], tabs);
    }
    #[test]
    fn authoritative_inventory_drops_deleted_peer_but_keeps_current_session() {
        let mut model = BrowserModel::default();
        model.replace_sessions(vec![
            SessionInfo {
                name: "here".into(),
                is_current_session: true,
                ..Default::default()
            },
            SessionInfo {
                name: "gone".into(),
                ..Default::default()
            },
        ]);
        let inventory = GlobalAttention::build("here", vec![("here".into(), Default::default())]);
        assert_eq!(
            model
                .sessions_for(Some("here"), None, None, Some(&inventory))
                .iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>(),
            vec!["here"]
        );
    }
    #[test]
    fn activation_keeps_terminal_and_plugin_with_equal_numeric_id_distinct() {
        let candidates = vec![(PaneId::Terminal(7), true), (PaneId::Plugin(7), false)];
        assert_eq!(
            resolve_pane_target(2, &candidates, Some(PaneId::Plugin(7))),
            ActivationTarget {
                tab_position: 2,
                pane_id: Some(PaneId::Plugin(7))
            }
        );
        assert_eq!(
            resolve_pane_target(2, &candidates, Some(PaneId::Terminal(9))).pane_id,
            Some(PaneId::Terminal(7))
        );
    }
}
