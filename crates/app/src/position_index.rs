//! Keeps every database's position index complete in the background: databases from
//! before the compact index are rebuilt once, one at a time, with progress and Cancel.

use std::{collections::HashSet, path::PathBuf};

use db::{Database, ImportControl};
use gpui::{AppContext as _, Context, SharedString, Task};

use crate::model::{AppModel, ModelEvent};

/// The database whose position index is being updated, and how far it is.
pub struct PositionIndexing {
    pub path: std::path::PathBuf,
    pub name: SharedString,
    pub done: u64,
    pub total: u64,
    control: ImportControl,
    _task: Task<()>,
}

/// Databases whose update was cancelled or failed, left alone until the app restarts.
#[derive(Default)]
pub struct Paused(HashSet<PathBuf>);

impl Paused {
    /// Whether the update of this database was stopped for this session.
    pub fn contains(&self, path: &std::path::Path) -> bool {
        self.0.contains(path)
    }
}

impl AppModel {
    /// Starts updating the first database whose position index is incomplete, unless an
    /// update is already running.
    pub fn update_position_indexes(&mut self, cx: &mut Context<Self>) {
        if self.position_indexing.is_some() {
            return;
        }
        let Some(entry) = self
            .databases
            .iter()
            .find(|entry| {
                !entry.positions_ready && !self.position_index_paused.0.contains(&entry.path)
            })
            .cloned()
        else {
            return;
        };
        let control = ImportControl::default();
        let (send, receive) = smol::channel::bounded::<(u64, u64)>(1);
        let worker = cx.background_spawn({
            let path = entry.path.clone();
            let control = control.clone();
            async move {
                Database::open(&path)?.update_position_index(&control, |done, total| {
                    let _ = send.try_send((done, total));
                })
            }
        });
        let path = entry.path.clone();
        let task = cx.spawn(async move |this, cx| {
            while let Ok((done, total)) = receive.recv().await {
                let alive = this.update(cx, |model, cx| {
                    if let Some(running) = &mut model.position_indexing {
                        (running.done, running.total) = (done, total);
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    return;
                }
            }
            let outcome = worker.await;
            let _ = this.update(cx, |model, cx| {
                model.position_indexing = None;
                match outcome {
                    Ok(true) => {}
                    Ok(false) => {
                        model.position_index_paused.0.insert(path);
                    }
                    Err(err) => {
                        log::warn!("updating the position index of {}: {err}", path.display());
                        model.position_index_paused.0.insert(path);
                    }
                }
                // The re-scan marks the database ready and starts the next one.
                model.refresh_databases(cx);
                cx.emit(ModelEvent::Databases);
            });
        });
        self.position_indexing = Some(PositionIndexing {
            path: entry.path,
            name: entry.name,
            done: 0,
            total: entry.games,
            control,
            _task: task,
        });
        cx.notify();
    }

    /// Stops the running update; it resumes where it stopped the next time the app starts.
    pub fn cancel_position_index(&mut self, cx: &mut Context<Self>) {
        if let Some(running) = &self.position_indexing {
            running.control.cancel();
        }
        cx.notify();
    }
}
