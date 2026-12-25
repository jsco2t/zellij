use crate::compact_bar::tooltip::TooltipRenderer;
use crate::keybinds::KeybindStore;
use std::collections::{BTreeMap, BTreeSet};
use zellij_tile::graphemes::{clusters, display_width};
use zellij_tile::prelude::*;

#[derive(Default)]
pub struct ModeHints {
    slots: BTreeSet<SlotId>,
    mode_infos: BTreeMap<ClientId, ModeInfo>,
    rename_hints: BTreeMap<ClientId, BTreeMap<usize, StyledText>>,
    requested_sizes: BTreeMap<SlotId, (usize, usize)>,
}

pub fn mode_label(mode: InputMode) -> String {
    format!("{:?}", mode).to_uppercase()
}

fn renaming(mode: InputMode) -> bool {
    matches!(
        mode,
        InputMode::RenameTab | InputMode::RenamePane | InputMode::RenameSession
    )
}

fn wrap_rename_cue(text: &str, columns: usize) -> Vec<String> {
    let columns = columns.max(1);
    let mut lines = vec![];
    let mut line = String::new();
    let mut used = 0;
    for (cluster, width) in clusters(text) {
        if used + width > columns && !line.is_empty() {
            lines.push(std::mem::take(&mut line));
            used = 0;
        }
        if width > columns {
            line.push('?');
            used += 1;
        } else {
            line.push_str(cluster);
            used += width;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

fn content_size(mode_info: &ModeInfo) -> (usize, usize) {
    let (rows, cols) = TooltipRenderer::new(mode_info).calculate_dimensions(mode_info.mode);
    let rows = if mode_info.mode == InputMode::Normal {
        rows
    } else {
        rows.saturating_sub(2)
    };
    (cols, rows.max(1))
}

pub fn wanted_size(mode_info: &ModeInfo) -> (usize, usize) {
    let (content_cols, content_rows) = content_size(mode_info);
    let title_cols = display_width(&mode_label(mode_info.mode)) + 4;
    (content_cols.max(title_cols) + 4, content_rows + 2)
}

fn render_frame(title: &str, rows: usize, cols: usize) {
    if rows < 2 || cols < 2 {
        return;
    }
    let inner = cols - 2;
    let title_room = inner.saturating_sub(4);
    let title: String = title.chars().take(title_room).collect();
    let title_width = display_width(&title);
    let top = if title_width > 0 {
        format!(
            "╭─ {} {}╮",
            title,
            "─".repeat(inner.saturating_sub(title_width + 3))
        )
    } else {
        format!("╭{}╮", "─".repeat(inner))
    };
    let title_length = title.chars().count();
    crate::output::emit(&serialize_text_with_coordinates(
        &Text::from(top).color_range(2, 3..3 + title_length),
        0,
        0,
        Some(cols),
        None,
    ));
    for row in 1..rows - 1 {
        crate::output::emit(&serialize_text_with_coordinates(
            &Text::from("│"),
            0,
            row,
            Some(1),
            None,
        ));
        crate::output::emit(&serialize_text_with_coordinates(
            &Text::from("│"),
            cols - 1,
            row,
            Some(1),
            None,
        ));
    }
    crate::output::emit(&serialize_text_with_coordinates(
        &Text::from(format!("╰{}╯", "─".repeat(inner))),
        0,
        rows - 1,
        Some(cols),
        None,
    ));
}

impl ModeHints {
    pub fn has_slots(&self) -> bool {
        !self.slots.is_empty()
    }

    pub fn slot_added(&mut self, slot: &Slot) {
        self.slots.insert(slot.id);
    }

    pub fn slot_removed(&mut self, slot_id: SlotId) {
        self.slots.remove(&slot_id);
        self.requested_sizes.remove(&slot_id);
    }

    pub fn client_disconnected(&mut self, client_id: ClientId) {
        self.mode_infos.remove(&client_id);
        self.rename_hints.remove(&client_id);
    }

    fn all_slots(&self) -> RenderResponse {
        if self.slots.is_empty() {
            RenderResponse::Nothing
        } else {
            RenderResponse::Slots(self.slots.iter().copied().collect())
        }
    }

    pub fn update(&mut self, event: &Event, context: EventContext) -> RenderResponse {
        match event {
            Event::ModeUpdate(mode_info) => {
                let Some(client_id) = context.client_id else {
                    return RenderResponse::Nothing;
                };
                if !renaming(mode_info.mode) {
                    self.rename_hints.remove(&client_id);
                }
                let mut mode_info = mode_info.clone();
                mode_info.keybinds = vec![];
                if self.mode_infos.get(&client_id) == Some(&mode_info) {
                    return RenderResponse::Nothing;
                }
                self.mode_infos.insert(client_id, mode_info);
                self.all_slots()
            },
            Event::HintText(hints) => {
                let Some(client) = context.client_id else {
                    return RenderResponse::Nothing;
                };
                if self.rename_hints.get(&client) == Some(hints) {
                    return RenderResponse::Nothing;
                }
                self.rename_hints.insert(client, hints.clone());
                self.all_slots()
            },
            Event::InitialKeybinds(_) => self.all_slots(),
            _ => RenderResponse::Nothing,
        }
    }

    pub fn render(
        &mut self,
        rows: usize,
        cols: usize,
        slot_id: SlotId,
        client_id: ClientId,
        keybinds: &mut KeybindStore,
    ) {
        let Some(mode_info) = self.mode_infos.get_mut(&client_id) else {
            return;
        };
        let lent = keybinds.swap(client_id, &mut mode_info.keybinds);
        let cue = if renaming(mode_info.mode) {
            Some(
                self.rename_hints
                    .get(&client_id)
                    .and_then(|hints| hints.values().next())
                    .map(|hint| hint.text.as_str())
                    .unwrap_or("Enter name..."),
            )
        } else {
            None
        };
        let wanted = if let Some(cue) = cue {
            let width = display_width(cue).clamp(24, 56);
            let actual_width = cols
                .saturating_sub(if cols > 4 { 4 } else { 2 })
                .max(1)
                .min(width);
            (
                width + 4,
                wrap_rename_cue(cue, actual_width).len().clamp(1, 20) + 2,
            )
        } else {
            wanted_size(mode_info)
        };
        if (cols, rows) != wanted && self.requested_sizes.get(&slot_id) != Some(&wanted) {
            self.requested_sizes.insert(slot_id, wanted);
            set_popup_size(wanted.0, wanted.1);
        }
        if let Some(cue) = cue {
            if rows > 2 && cols > 2 {
                let padding = if cols > 4 { 2 } else { 1 };
                let width = cols - 2 * padding;
                let lines = wrap_rename_cue(cue, width);
                let capacity = rows - 2;
                let visible: Vec<_> = if lines.len() > capacity && capacity > 1 {
                    // Both the target and the current draft can wrap. Reserve
                    // space for each end without parsing the hint's identity.
                    let head = capacity.div_ceil(2);
                    let tail = capacity - head;
                    lines[..head]
                        .iter()
                        .chain(lines[lines.len() - tail..].iter())
                        .collect()
                } else {
                    lines[lines.len().saturating_sub(capacity)..]
                        .iter()
                        .collect()
                };
                for (line, text) in visible.into_iter().enumerate() {
                    crate::output::emit(&serialize_text_with_coordinates(
                        &Text::from(text.clone()),
                        padding,
                        line + 1,
                        Some(width),
                        None,
                    ));
                }
            }
        } else if rows > 2 && cols > 4 {
            let content_rows = if mode_info.mode == InputMode::Normal {
                rows - 2
            } else {
                rows - 1
            };
            TooltipRenderer::new(mode_info)
                .at(
                    2,
                    if mode_info.mode == InputMode::Normal {
                        1
                    } else {
                        0
                    },
                )
                .render(content_rows, cols - 4, None);
        }
        render_frame(&mode_label(mode_info.mode), rows, cols);
        if lent {
            keybinds.swap(client_id, &mut mode_info.keybinds);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode_info_with_keys(mode: InputMode) -> ModeInfo {
        ModeInfo {
            mode,
            base_mode: Some(InputMode::Normal),
            keybinds: vec![(
                InputMode::Pane,
                vec![(
                    KeyWithModifier::new(BareKey::Char('x')),
                    vec![actions::Action::CloseFocus],
                )],
            )],
            ..Default::default()
        }
    }

    #[test]
    fn global_rename_hint_text_repaints_with_the_editable_draft() {
        let mut hints = ModeHints::default();
        hints.slot_added(&Slot {
            id: 10,
            kind: SlotKind::Pane,
            configuration: BTreeMap::new(),
        });
        let context = EventContext {
            client_id: Some(1),
            slot_id: Some(10),
        };
        hints.update(
            &Event::ModeUpdate(mode_info_with_keys(InputMode::RenamePane)),
            context,
        );
        let response = hints.update(
            &Event::HintText(BTreeMap::from([(
                0,
                StyledText::plain("Rename pane terminal_7: Enter name..."),
            )])),
            context,
        );
        assert_ne!(
            response,
            RenderResponse::Nothing,
            "updated draft must repaint the rename cue"
        );
    }

    #[test]
    fn global_rename_narrow_render_keeps_unicode_draft_and_client_lifecycle() {
        let _host = crate::test_host::bind();
        let mut hints = ModeHints::default();
        hints.slot_added(&Slot {
            id: 10,
            kind: SlotKind::Pane,
            configuration: BTreeMap::new(),
        });
        let context = EventContext {
            client_id: Some(1),
            slot_id: Some(10),
        };
        let peer = EventContext {
            client_id: Some(2),
            slot_id: Some(10),
        };
        hints.update(
            &Event::ModeUpdate(mode_info_with_keys(InputMode::RenameSession)),
            context,
        );
        hints.update(
            &Event::ModeUpdate(mode_info_with_keys(InputMode::Normal)),
            peer,
        );
        let text = "Rename session long-original-target-name: 現在の名前末尾";
        hints.update(
            &Event::HintText(BTreeMap::from([(0, StyledText::plain(text))])),
            context,
        );
        hints.update(&Event::InputReceived, context);
        hints.update(&Event::Timer(6.0), context);
        crate::output::take_captured();
        hints.render(3, 20, 10, 1, &mut KeybindStore::default());
        let height = hints.requested_sizes[&10].1;
        assert!(
            height > 3,
            "narrow geometry needs more rows than preferred width"
        );
        crate::output::take_captured();
        hints.render(height, 20, 10, 1, &mut KeybindStore::default());
        let raw = crate::output::take_captured();
        let grid =
            zellij_server::styled_snapshot::plugin_grid(&raw, height, 20, Style::default(), false);
        let rendered = format!("{grid:?}");
        assert!(
            rendered.contains('末') && rendered.contains('尾'),
            "draft tail must stay visible: {rendered}"
        );
        let huge = format!("Rename pane terminal_7: {}末尾", "界".repeat(600));
        hints.update(
            &Event::HintText(BTreeMap::from([(0, StyledText::plain(&huge))])),
            context,
        );
        crate::output::take_captured();
        hints.render(22, 20, 10, 1, &mut KeybindStore::default());
        let raw = crate::output::take_captured();
        let grid =
            zellij_server::styled_snapshot::plugin_grid(&raw, 22, 20, Style::default(), false);
        let rendered = format!("{grid:?}");
        assert!(
            rendered.contains("Rename"),
            "overflow must retain target heading"
        );
        assert!(
            rendered.contains("inal_7"),
            "overflow must retain wrapped target identity: {rendered}"
        );
        assert!(
            rendered.contains('末') && rendered.contains('尾'),
            "overflow must retain edited tail"
        );
        assert_eq!(
            hints.rename_hints[&1][&0].text, huge,
            "render window must not mutate draft"
        );
        assert!(
            hints.rename_hints.contains_key(&1),
            "ordinary input and timer must not expire rename cues"
        );
        assert!(!hints.rename_hints.contains_key(&2));
        hints.update(
            &Event::ModeUpdate(mode_info_with_keys(InputMode::Normal)),
            context,
        );
        assert!(!hints.rename_hints.contains_key(&1));
        hints.update(
            &Event::HintText(BTreeMap::from([(0, StyledText::plain("temporary"))])),
            context,
        );
        hints.client_disconnected(1);
        assert!(!hints.rename_hints.contains_key(&1));
    }

    #[test]
    fn the_hints_are_wide_enough_for_the_mode_name_and_the_keys() {
        let mode_info = mode_info_with_keys(InputMode::Pane);
        let (cols, rows) = wanted_size(&mode_info);
        assert!(cols >= display_width("PANE") + 8);
        assert!(rows >= 3);
    }

    #[test]
    fn a_mode_without_keys_still_gets_room_for_its_name() {
        let mode_info = ModeInfo {
            mode: InputMode::RenameTab,
            ..Default::default()
        };
        let (cols, rows) = wanted_size(&mode_info);
        assert!(cols >= display_width("RENAMETAB") + 8);
        assert!(rows >= 3);
    }
}
