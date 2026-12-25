use super::PluginInstruction;
use std::path::PathBuf;

use crate::thread_bus::ThreadSenders;
use std::path::Path;
use std::time::Duration;

use notify_debouncer_full::{
    new_debouncer,
    notify::{EventKind, RecommendedWatcher, RecursiveMode},
    DebounceEventResult, Debouncer, RecommendedCache,
};
use zellij_utils::{data::Event, errors::prelude::Result};

const DEBOUNCE_DURATION_MS: u64 = 400;

pub fn watch_filesystem(
    senders: ThreadSenders,
    zellij_cwd: &Path,
) -> Result<Debouncer<RecommendedWatcher, RecommendedCache>> {
    let mut debouncer = new_debouncer(
        Duration::from_millis(DEBOUNCE_DURATION_MS),
        None,
        move |result: DebounceEventResult| match result {
            Ok(events) => {
                let mut create_events = vec![];
                let mut read_events = vec![];
                let mut update_events = vec![];
                let mut delete_events = vec![];
                for event in events {
                    match event.kind {
                        EventKind::Access(_) => read_events.push(event),
                        EventKind::Create(_) => create_events.push(event),
                        EventKind::Modify(_) => update_events.push(event),
                        EventKind::Remove(_) => delete_events.push(event),
                        _ => {},
                    }
                }
                let create_paths: Vec<PathBuf> = create_events
                    .drain(..)
                    .flat_map(|event| event.paths.clone())
                    .collect();
                let read_paths: Vec<PathBuf> = read_events
                    .drain(..)
                    .flat_map(|event| event.paths.clone())
                    .collect();
                let update_paths: Vec<PathBuf> = update_events
                    .drain(..)
                    .flat_map(|event| event.paths.clone())
                    .collect();
                let delete_paths: Vec<PathBuf> = delete_events
                    .drain(..)
                    .flat_map(|event| event.paths.clone())
                    .collect();
                // TODO: at some point we might want to add FileMetadata to these, but right now
                // the API is a bit unstable, so let's not rock the boat too much by adding another
                // expensive syscall
                let mut updates = vec![];
                if !read_paths.is_empty() {
                    updates.push((
                        None,
                        None,
                        Event::FileSystemRead(read_paths.into_iter().map(|p| (p, None)).collect()),
                    ));
                }
                if !create_paths.is_empty() {
                    updates.push((
                        None,
                        None,
                        Event::FileSystemCreate(
                            create_paths.into_iter().map(|p| (p, None)).collect(),
                        ),
                    ));
                }
                if !update_paths.is_empty() {
                    updates.push((
                        None,
                        None,
                        Event::FileSystemUpdate(
                            update_paths.into_iter().map(|p| (p, None)).collect(),
                        ),
                    ));
                }
                if !delete_paths.is_empty() {
                    updates.push((
                        None,
                        None,
                        Event::FileSystemDelete(
                            delete_paths.into_iter().map(|p| (p, None)).collect(),
                        ),
                    ));
                }
                if !updates.is_empty() {
                    let _ = senders.send_to_plugin(PluginInstruction::Update(updates));
                }
            },
            Err(errors) => errors
                .iter()
                .for_each(|error| log::error!("watch error: {error:?}")),
        },
    )?;

    debouncer.watch(zellij_cwd, RecursiveMode::Recursive)?;
    Ok(debouncer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zellij_utils::channels::{self, SenderWithContext};

    #[test]
    fn native_filesystem_events_keep_actual_host_paths() {
        let directory = tempfile::tempdir().unwrap();
        let (sender, receiver) = channels::unbounded();
        let senders = ThreadSenders {
            to_plugin: Some(SenderWithContext::new(sender)),
            should_silently_fail: true,
            ..Default::default()
        };
        let _watcher = watch_filesystem(senders, directory.path()).unwrap();
        let path = directory.path().join("native-probe.txt");
        std::fs::write(&path, "created").unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            let (instruction, _) = receiver
                .recv_timeout(remaining)
                .expect("filesystem event was delivered");
            if let PluginInstruction::Update(updates) = instruction {
                for (_, _, event) in updates {
                    if let Event::FileSystemCreate(paths) = event {
                        assert_eq!(
                            paths.iter().map(|(path, _)| path).collect::<Vec<_>>(),
                            vec![&path]
                        );
                        return;
                    }
                }
            }
        }
    }
}
