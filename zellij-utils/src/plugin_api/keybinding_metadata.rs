//! Complete, same-revision keybinding metadata. Layout constraint maps use
//! typed entry vectors because JSON object keys cannot hold parameterized enums.
//! This adapter is local to contextual help; ordinary action serialization is unchanged.
use crate::data::{InputMode, KeyWithModifier, KeybindsVec};
use crate::input::actions::Action;
use crate::input::layout::{
    FloatingPaneLayout, LayoutConstraint, SwapFloatingLayout, SwapTiledLayout, TiledPaneLayout,
};
use serde::{Deserialize, Serialize};

type Alternatives<T> = Option<Vec<(Vec<(LayoutConstraint, T)>, Option<String>)>>;

#[derive(Default, Serialize, Deserialize)]
struct SwapLayouts {
    tiled: Alternatives<TiledPaneLayout>,
    floating: Alternatives<Vec<FloatingPaneLayout>>,
}

impl SwapLayouts {
    fn take(
        tiled: &mut Option<Vec<SwapTiledLayout>>,
        floating: &mut Option<Vec<SwapFloatingLayout>>,
    ) -> Self {
        Self {
            tiled: tiled.take().map(|layouts| {
                layouts
                    .into_iter()
                    .map(|(entries, name)| (entries.into_iter().collect(), name))
                    .collect()
            }),
            floating: floating.take().map(|layouts| {
                layouts
                    .into_iter()
                    .map(|(entries, name)| (entries.into_iter().collect(), name))
                    .collect()
            }),
        }
    }
    fn restore(
        self,
        tiled: &mut Option<Vec<SwapTiledLayout>>,
        floating: &mut Option<Vec<SwapFloatingLayout>>,
    ) {
        *tiled = self.tiled.map(|layouts| {
            layouts
                .into_iter()
                .map(|(entries, name)| (entries.into_iter().collect(), name))
                .collect()
        });
        *floating = self.floating.map(|layouts| {
            layouts
                .into_iter()
                .map(|(entries, name)| (entries.into_iter().collect(), name))
                .collect()
        });
    }
}

#[derive(Serialize, Deserialize)]
struct ActionWire {
    action: Action,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    swaps: Vec<SwapLayouts>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    inner: Option<Box<ActionWire>>,
}

impl ActionWire {
    fn from_action(mut action: Action) -> Self {
        let mut swaps = vec![];
        let mut inner = None;
        match &mut action {
            Action::NewTab {
                swap_tiled_layouts,
                swap_floating_layouts,
                ..
            } => swaps.push(SwapLayouts::take(swap_tiled_layouts, swap_floating_layouts)),
            Action::OverrideLayout { tabs, .. } => {
                for tab in tabs {
                    swaps.push(SwapLayouts::take(
                        &mut tab.swap_tiled_layouts,
                        &mut tab.swap_floating_layouts,
                    ));
                }
            },
            Action::SkipConfirm { action } => {
                inner = Some(Box::new(Self::from_action(std::mem::replace(
                    action.as_mut(),
                    Action::NoOp,
                ))));
            },
            _ => {},
        }
        Self {
            action,
            swaps,
            inner,
        }
    }

    fn into_action(mut self) -> Result<Action, &'static str> {
        match &mut self.action {
            Action::NewTab {
                swap_tiled_layouts,
                swap_floating_layouts,
                ..
            } => {
                if self.swaps.len() != 1 || self.inner.is_some() {
                    return Err("Invalid contextual layout metadata");
                }
                self.swaps
                    .pop()
                    .ok_or("Missing contextual layout metadata")?
                    .restore(swap_tiled_layouts, swap_floating_layouts);
            },
            Action::OverrideLayout { tabs, .. } => {
                if self.swaps.len() != tabs.len() || self.inner.is_some() {
                    return Err("Invalid contextual layout metadata");
                }
                for (tab, swaps) in tabs.iter_mut().zip(self.swaps) {
                    swaps.restore(&mut tab.swap_tiled_layouts, &mut tab.swap_floating_layouts);
                }
            },
            Action::SkipConfirm { action } => {
                if !self.swaps.is_empty() || !matches!(action.as_ref(), Action::NoOp) {
                    return Err("Invalid contextual action metadata");
                }
                **action = self
                    .inner
                    .ok_or("Missing contextual action metadata")?
                    .into_action()?;
            },
            _ if !self.swaps.is_empty() || self.inner.is_some() => {
                return Err("Invalid contextual action metadata")
            },
            _ => {},
        }
        Ok(self.action)
    }
}

type ModeWire = (InputMode, Vec<(KeyWithModifier, Vec<ActionWire>)>);

pub(crate) fn encode(keybinds: KeybindsVec) -> Option<Vec<u8>> {
    let wire: Vec<ModeWire> = keybinds
        .into_iter()
        .map(|(mode, bindings)| {
            (
                mode,
                bindings
                    .into_iter()
                    .map(|(key, actions)| {
                        (
                            key,
                            actions.into_iter().map(ActionWire::from_action).collect(),
                        )
                    })
                    .collect(),
            )
        })
        .collect();
    serde_json::to_vec(&wire).ok()
}

pub(crate) fn decode(bytes: &[u8]) -> Option<KeybindsVec> {
    let wire: Vec<ModeWire> = serde_json::from_slice(bytes).ok()?;
    wire.into_iter()
        .map(|(mode, bindings)| {
            Some((
                mode,
                bindings
                    .into_iter()
                    .map(|(key, actions)| {
                        Some((
                            key,
                            actions
                                .into_iter()
                                .map(ActionWire::into_action)
                                .collect::<Result<Vec<_>, _>>()
                                .ok()?,
                        ))
                    })
                    .collect::<Option<Vec<_>>>()?,
            ))
        })
        .collect()
}

pub(crate) mod actions {
    use super::*;
    pub fn serialize<S: serde::Serializer>(
        actions: &[Action],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        actions
            .iter()
            .cloned()
            .map(ActionWire::from_action)
            .collect::<Vec<_>>()
            .serialize(serializer)
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<Action>, D::Error> {
        Vec::<ActionWire>::deserialize(deserializer)?
            .into_iter()
            .map(ActionWire::into_action)
            .collect::<Result<_, _>>()
            .map_err(serde::de::Error::custom)
    }
}
