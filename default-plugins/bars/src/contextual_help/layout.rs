use super::model::{key_label, sanitize_label, HelpEntry, MAX_LABEL_CHARS};
use zellij_tile::graphemes::{clusters, display_width, prefix_within};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HelpRegion {
    pub start: usize,
    pub end: usize,
    pub entry: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DisplayRow {
    pub text: String,
    pub regions: Vec<HelpRegion>,
}

/// A safe prefix for titles/footers, measured in terminal cells, not UTF-8 bytes.
pub fn fit_cells(text: &str, cols: usize) -> String {
    if cols == 0 {
        return String::new();
    }
    let safe = sanitize_label(text, cols.saturating_mul(8));
    prefix_within(&safe, cols).0.to_owned()
}

fn wrap_cells(text: &str, cols: usize) -> Vec<String> {
    let mut rows = Vec::new();
    let mut current = String::new();
    let mut used = 0;
    for (cluster, width) in clusters(text) {
        if width > cols {
            // A wide glyph physically cannot fit a one-cell viewport. Preserve its
            // identity as an ASCII codepoint sequence instead of dropping the key.
            let codepoints = cluster
                .chars()
                .map(|c| format!("U+{:04X}", c as u32))
                .collect::<Vec<_>>()
                .join("+");
            for character in codepoints.chars() {
                if used == cols {
                    rows.push(std::mem::take(&mut current));
                    used = 0;
                }
                current.push(character);
                used += 1;
            }
            continue;
        }
        if used + width > cols {
            rows.push(std::mem::take(&mut current));
            used = 0;
        }
        current.push_str(cluster);
        used += width;
    }
    if !current.is_empty() {
        rows.push(current);
    }
    rows
}

fn entry_rows(entry: &HelpEntry, index: usize, cols: usize) -> Vec<DisplayRow> {
    let keys = entry
        .keys
        .iter()
        .map(key_label)
        .collect::<Vec<_>>()
        .join(" / ");
    let text = format!(
        "{}  {}",
        keys,
        sanitize_label(&entry.label, MAX_LABEL_CHARS)
    );
    wrap_cells(&text, cols)
        .into_iter()
        .map(|text| {
            let width = display_width(&text);
            let regions = if width == 0 {
                vec![]
            } else {
                vec![HelpRegion {
                    start: 0,
                    end: width,
                    entry: index,
                }]
            };
            DisplayRow { text, regions }
        })
        .collect()
}

fn column(entries: &[HelpEntry], cols: usize) -> Vec<DisplayRow> {
    let mut rows = Vec::new();
    let mut category = None;
    for (index, entry) in entries.iter().enumerate() {
        if category != Some(entry.category) {
            category = Some(entry.category);
            rows.push(DisplayRow {
                text: fit_cells(entry.category.label(), cols),
                regions: vec![],
            });
        }
        rows.extend(entry_rows(entry, index, cols));
    }
    rows
}

/// Full scrollable content. The controller selects visible rows and displays overflow.
/// Wide layouts pair consecutive entries, keeping the highest priorities at the top.
pub fn layout(entries: &[HelpEntry], cols: usize) -> Vec<DisplayRow> {
    if entries.is_empty() || cols == 0 {
        return Vec::new();
    }
    if cols < 100 || entries.len() < 4 {
        return column(entries, cols);
    }
    let gap = 3;
    let left_cols = (cols - gap) / 2;
    let right_cols = cols - gap - left_cols;
    let mut rows = Vec::new();
    let mut start = 0;
    while start < entries.len() {
        let category = entries[start].category;
        let end = start
            + entries[start..]
                .iter()
                .take_while(|e| e.category == category)
                .count();
        rows.push(DisplayRow {
            text: fit_cells(category.label(), cols),
            regions: vec![],
        });
        for pair_start in (start..end).step_by(2) {
            let left = entry_rows(&entries[pair_start], pair_start, left_cols);
            let right = if pair_start + 1 < end {
                entry_rows(&entries[pair_start + 1], pair_start + 1, right_cols)
            } else {
                vec![]
            };
            for index in 0..left.len().max(right.len()) {
                let mut row = left.get(index).cloned().unwrap_or(DisplayRow {
                    text: String::new(),
                    regions: vec![],
                });
                if let Some(other) = right.get(index) {
                    row.text
                        .push_str(&" ".repeat(left_cols + gap - display_width(&row.text)));
                    row.text.push_str(&other.text);
                    row.regions.extend(other.regions.iter().map(|r| HelpRegion {
                        start: r.start + left_cols + gap,
                        end: r.end + left_cols + gap,
                        entry: r.entry,
                    }));
                }
                rows.push(row);
            }
        }
        start = end;
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::super::model::{discover, Category};
    use super::*;
    use zellij_tile::graphemes::display_width;
    use zellij_tile::prelude::actions::Action;
    use zellij_tile::prelude::*;
    fn entries() -> Vec<HelpEntry> {
        (0..30)
            .map(|i| HelpEntry {
                keys: vec![KeyWithModifier::new(BareKey::Char(
                    char::from_u32(0x4e00 + i).unwrap(),
                ))],
                actions: vec![Action::NoOp],
                label: format!("Command {i}: extended readable description 界e\u{301}"),
                category: Category::Miscellaneous,
            })
            .collect()
    }
    #[test]
    fn phone_and_desktop_layouts_keep_all_entries_and_click_targets() {
        let entries = entries();
        for cols in [160, 80, 40, 20, 8, 2, 1] {
            let rows = layout(&entries, cols);
            assert!(!rows.is_empty(), "width {cols}");
            assert!(
                rows.iter().all(|r| display_width(&r.text) <= cols),
                "width {cols}"
            );
            for entry in 0..entries.len() {
                assert!(
                    rows.iter()
                        .any(|r| r.regions.iter().any(|region| region.entry == entry)),
                    "entry {entry}, width {cols}"
                );
            }
            for row in &rows {
                for region in &row.regions {
                    assert!(region.start < region.end && region.end <= cols);
                }
            }
        }
    }
    #[test]
    fn wrapped_rows_preserve_every_alias_and_description() {
        let entries = vec![HelpEntry {
            keys: vec![
                KeyWithModifier::new(BareKey::F(20)),
                KeyWithModifier::new(BareKey::F(21)),
            ],
            actions: vec![Action::NoOp],
            label: "Distinct complete description".to_owned(),
            category: Category::Miscellaneous,
        }];
        let rows = layout(&entries, 8);
        let text = rows
            .iter()
            .filter(|r| !r.regions.is_empty())
            .map(|r| r.text.as_str())
            .collect::<String>();
        assert!(text.contains("F20"));
        assert!(text.contains("F21"));
        assert!(text.contains("Distinct complete description"));
    }
    #[test]
    fn wide_layout_uses_less_vertical_space_and_empty_layout_is_empty() {
        let entries = entries();
        assert!(layout(&entries, 140).len() < layout(&entries, 40).len());
        assert!(layout(&[], 80).is_empty());
        assert!(layout(&entries, 0).is_empty());
    }
    #[test]
    fn wide_top_rows_prioritize_the_first_entries() {
        let rows = layout(&entries(), 140);
        let first = rows.iter().find(|r| !r.regions.is_empty()).unwrap();
        assert_eq!(
            first.regions.iter().map(|r| r.entry).collect::<Vec<_>>(),
            vec![0, 1]
        );
    }

    #[test]
    fn frame_clipping_uses_grapheme_width_and_strips_controls() {
        assert_eq!(fit_cells("界e\u{301}z", 3), "界e\u{301}");
        assert_eq!(fit_cells("界", 1), "");
        assert!(fit_cells("\x1b[2J\u{202e}abc", 8)
            .chars()
            .all(|c| !c.is_control() && c != '\u{202e}'));
    }

    #[test]
    fn layout_never_emits_terminal_controls_from_hostile_key_text() {
        let entries = discover(&[(
            KeyWithModifier::new(BareKey::Char('\x1b')),
            vec![Action::Quit],
        )]);
        let rows = layout(&entries, 40);
        assert!(!rows.is_empty());
        assert!(rows.iter().all(|r| r.text.chars().all(|c| !c.is_control())));
    }
}
