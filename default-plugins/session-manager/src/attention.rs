//! Shared attention presentation. Timers advance frames, never session discovery.
use std::collections::BTreeMap;
use zellij_tile::prelude::*;
pub const FRAME_MS: u64 = 100;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mark {
    pub status: AttentionStatus,
    pub muted: bool,
}
impl Mark {
    pub fn working(self) -> bool {
        !self.muted && self.status == AttentionStatus::Working
    }
    pub fn text(self, now_ms: u64, simplified: bool) -> &'static str {
        if self.working() {
            frame(now_ms, simplified)
        } else {
            self.status.marker(simplified)
        }
    }
}
pub fn frame(now_ms: u64, simplified: bool) -> &'static str {
    const UNICODE: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
    const ASCII: [&str; 4] = ["|", "/", "-", "\\"];
    if simplified {
        ASCII[(now_ms / FRAME_MS) as usize % ASCII.len()]
    } else {
        UNICODE[(now_ms / FRAME_MS) as usize % UNICODE.len()]
    }
}
pub fn style_phase(now_ms: u64) -> bool {
    (now_ms / FRAME_MS).is_multiple_of(2)
}
#[derive(Debug, Default)]
pub struct AttentionIndex {
    panes: BTreeMap<(Option<String>, String, PaneId), Mark>,
    sessions: BTreeMap<(Option<String>, String), Mark>,
    disabled: bool,
}
impl AttentionIndex {
    pub fn update(&mut self, global: &GlobalAttention) {
        self.panes.clear();
        self.sessions.clear();
        self.disabled = global.attention_disabled;
        if self.disabled {
            return;
        }
        for item in &global.items {
            self.panes.insert(
                (
                    item.host_url().map(str::to_owned),
                    item.session.clone(),
                    item.item.pane_id,
                ),
                Mark {
                    status: item.item.attention.effective_status(),
                    muted: item.is_muted(),
                },
            );
        }
        for session in &global.sessions {
            self.sessions.insert(
                (session.host_url().map(str::to_owned), session.name.clone()),
                Mark {
                    status: session.attention.status,
                    muted: false,
                },
            );
        }
    }
    pub fn pane(&self, host: Option<&str>, session: &str, id: &PaneId) -> Mark {
        self.panes
            .get(&(host.map(str::to_owned), session.to_owned(), *id))
            .copied()
            .unwrap_or_default()
    }
    pub fn session(&self, host: Option<&str>, session: &str) -> Mark {
        self.sessions
            .get(&(host.map(str::to_owned), session.to_owned()))
            .copied()
            .unwrap_or_default()
    }
    pub fn tab(
        &self,
        host: Option<&str>,
        session: &str,
        panes: impl IntoIterator<Item = PaneId>,
    ) -> Mark {
        panes
            .into_iter()
            .map(|p| self.pane(host, session, &p))
            .filter(|m| !m.muted)
            .max_by_key(|m| m.status)
            .unwrap_or_default()
    }
    pub fn disabled(&self) -> bool {
        self.disabled
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimerRequest {
    pub ticket: u64,
    pub seconds: f64,
}
#[derive(Debug, Default)]
pub struct AnimationGate {
    next_ticket: u64,
    pending: Option<(u64, u64)>,
}
impl AnimationGate {
    pub fn arm(&mut self, now_ms: u64, active: bool) -> Option<TimerRequest> {
        if !active {
            if self.pending.is_some() {
                self.reset();
            }
            return None;
        }
        if self.pending.is_some() {
            return None;
        }
        let ticket = self.next_ticket;
        self.next_ticket = self.next_ticket.wrapping_add(1);
        self.pending = Some((ticket, now_ms.saturating_add(FRAME_MS)));
        Some(TimerRequest {
            ticket,
            seconds: FRAME_MS as f64 / 1000.0,
        })
    }
    pub fn fired(&mut self, ticket: u64, _now_ms: u64) -> bool {
        let Some((expected, _due)) = self.pending else {
            return false;
        };
        if ticket != expected {
            return false;
        }
        self.pending = None;
        true
    }
    pub fn reset(&mut self) {
        self.pending = None;
        self.next_ticket = self.next_ticket.wrapping_add(1);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn working_frames_advance_without_metadata_and_respect_font_mode() {
        let mark = Mark {
            status: AttentionStatus::Working,
            muted: false,
        };
        assert_ne!(mark.text(0, false), mark.text(100, false));
        assert_ne!(mark.text(100, false), mark.text(200, false));
        assert_ne!(frame(0, true), frame(100, true));
        assert_ne!(style_phase(0), style_phase(100));
        assert_eq!(
            Mark {
                status: AttentionStatus::Done,
                muted: false
            }
            .text(0, false),
            Mark {
                status: AttentionStatus::Done,
                muted: false
            }
            .text(100, false)
        );
    }
    #[test]
    fn one_ticket_survives_late_delivery_and_reset() {
        let mut gate = AnimationGate::default();
        let first = gate.arm(0, true).expect("working marker needs a timer");
        assert_eq!(first.seconds, 0.1);
        assert_eq!(gate.arm(1, true), None);
        gate.reset();
        let second = gate.arm(100, true).unwrap();
        assert_ne!(first.ticket, second.ticket);
        assert!(!gate.fired(first.ticket, 200));
        assert!(gate.fired(second.ticket, 200));
        let third = gate.arm(200, true).unwrap();
        assert_eq!(gate.arm(201, false), None);
        assert!(!gate.fired(third.ticket, 300));
        assert_eq!(gate.arm(301, false), None);
    }
}

/// A complete rendered viewport with only explicitly owned marker spans dynamic.
/// Each range list is recorded in byte order during painting; ranges must be
/// nonoverlapping and on character boundaries. Arbitrary title glyphs are static.
#[derive(Debug, Default)]
pub struct FrameCache {
    pub bytes: String,
    pub markers: Vec<std::ops::Range<usize>>,
    pub emphasis: Vec<std::ops::Range<usize>>,
    pub simplified: bool,
    pub encoding: MarkerEncoding,
}
#[derive(Debug, Default)]
pub enum MarkerEncoding {
    #[default]
    TextProtocol,
    Ansi,
}
impl FrameCache {
    pub fn render(&self, now_ms: u64) -> String {
        let marker = match self.encoding {
            MarkerEncoding::TextProtocol => encoded_frame(now_ms, self.simplified),
            MarkerEncoding::Ansi => frame(now_ms, self.simplified).to_owned(),
        };
        let emphasis = if style_phase(now_ms) {
            "\u{1b}[4m"
        } else {
            "\u{1b}[24m"
        };
        let mut result = String::with_capacity(self.bytes.len());
        let mut offset = 0;
        let mut glyphs = self.markers.iter().peekable();
        let mut styles = self.emphasis.iter().peekable();
        while glyphs.peek().is_some() || styles.peek().is_some() {
            let glyph = match (glyphs.peek(), styles.peek()) {
                (Some(g), Some(s)) => g.start < s.start,
                (Some(_), None) => true,
                _ => false,
            };
            let (range, value) = if glyph {
                (glyphs.next().unwrap(), marker.as_str())
            } else {
                (styles.next().unwrap(), emphasis)
            };
            result.push_str(&self.bytes[offset..range.start]);
            result.push_str(value);
            offset = range.end;
        }
        result.push_str(&self.bytes[offset..]);
        result
    }
    pub fn has_working(&self) -> bool {
        !self.markers.is_empty() || !self.emphasis.is_empty()
    }
}
pub fn encoded_frame(now_ms: u64, simplified: bool) -> String {
    frame(now_ms, simplified)
        .bytes()
        .map(|b| b.to_string())
        .collect::<Vec<_>>()
        .join(",")
}
#[cfg(test)]
mod cache_tests {
    use super::*;
    #[test]
    fn cached_frame_changes_only_its_owned_markers() {
        let initial = encoded_frame(0, false);
        let cache = FrameCache {
            bytes: format!("static:{initial}:agent-title-⠋"),
            markers: std::iter::once(7..7 + initial.len()).collect(),
            emphasis: vec![],
            simplified: false,
            encoding: MarkerEncoding::TextProtocol,
        };
        assert_eq!(
            cache.render(100),
            format!("static:{}:agent-title-⠋", encoded_frame(100, false))
        );
        assert_eq!(cache.bytes, format!("static:{initial}:agent-title-⠋"));
    }
}

#[cfg(test)]
mod lifecycle_tests {
    use super::*;
    #[test]
    fn matching_early_delivery_keeps_the_timer_stream_alive() {
        let mut gate = AnimationGate::default();
        let request = gate.arm(0, true).unwrap();
        assert!(gate.fired(request.ticket, 99));
        assert!(gate.arm(99, true).is_some());
    }
    #[test]
    fn emphasis_and_glyph_patches_preserve_identity_and_patch_order() {
        let mut bytes = "\x1b[24m".to_owned();
        let style = 0..bytes.len();
        bytes.push_str("a10 ");
        let start = bytes.len();
        let marker = encoded_frame(0, true);
        bytes.push_str(&marker);
        let cache = FrameCache {
            bytes,
            markers: std::iter::once(start..start + marker.len()).collect(),
            emphasis: vec![style],
            simplified: true,
            encoding: MarkerEncoding::TextProtocol,
        };
        assert!(cache.has_working());
        assert_eq!(cache.render(0), "\x1b[4ma10 124");
        assert_eq!(cache.render(100), "\x1b[24ma10 47");
    }
    #[test]
    fn attention_index_separates_hosts_and_does_not_spin_muted_or_disabled_items() {
        let item = AttentionItem {
            pane_id: PaneId::Terminal(7),
            tab_id: 0,
            tab_name: "same".into(),
            pane_title: "agent".into(),
            attention: PaneAttention {
                status: AttentionStatus::Working,
                ..Default::default()
            },
        };
        let mut global = GlobalAttention {
            items: vec![
                GlobalAttentionItem {
                    session: "work".into(),
                    is_current: true,
                    item: item.clone(),
                    host: None,
                },
                GlobalAttentionItem {
                    session: "work".into(),
                    is_current: false,
                    item: AttentionItem {
                        attention: PaneAttention {
                            status: AttentionStatus::NeedsYou,
                            ..Default::default()
                        },
                        ..item.clone()
                    },
                    host: Some(zellij_tile::prelude::remote::RemoteHost::new(
                        "https://peer",
                        "peer",
                    )),
                },
            ],
            ..Default::default()
        };
        let mut index = AttentionIndex::default();
        index.update(&global);
        assert!(index.pane(None, "work", &PaneId::Terminal(7)).working());
        assert_eq!(
            index
                .pane(Some("https://peer"), "work", &PaneId::Terminal(7))
                .status,
            AttentionStatus::NeedsYou
        );
        global.items[0].item.attention.muted = Some(MuteScope::Pane);
        index.update(&global);
        assert!(!index.pane(None, "work", &PaneId::Terminal(7)).working());
        global.attention_disabled = true;
        index.update(&global);
        assert!(index.disabled());
        assert_eq!(
            index.pane(Some("https://peer"), "work", &PaneId::Terminal(7)),
            Mark::default()
        );
    }
}

#[cfg(test)]
mod frame_width_tests {
    use super::*;
    #[test]
    fn all_frames_fit_one_display_cell() {
        for simplified in [true, false] {
            for tick in 0..10 {
                assert_eq!(
                    zellij_tile::graphemes::display_width(frame(tick * FRAME_MS, simplified)),
                    1,
                    "frame at tick {tick}, simplified={simplified}"
                );
            }
        }
    }
}
