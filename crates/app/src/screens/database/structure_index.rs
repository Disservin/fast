//! Building a database's structure index, which pawn structure and material search
//! need.

use super::*;

impl DatabaseScreen {
    /// Builds the structure index of `path` on a worker with progress and Cancel in the
    /// job strip. Queries keep using the complete old index until it is done.
    pub(super) fn build_structure_index(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.jobs.blocks(&path) {
            return;
        }
        let control = ImportControl::default();
        let job = self.jobs.start(
            JobKind::StructureIndex,
            vec![path.clone()],
            ui::i18n::tf(
                "database.left.building_structure_index_of",
                &[&self.database_name(&path, cx)],
            ),
            jobs::Stop::Import(control.clone()),
        );
        let (send, receive) = smol::channel::unbounded();
        let worker = cx.background_spawn({
            let path = path.clone();
            async move {
                Database::open(&path)?.build_structure_index(&control, |done, total| {
                    let _ = send.try_send((done, total));
                })
            }
        });
        cx.spawn(async move |this, cx| {
            while let Ok((done, total)) = receive.recv().await {
                let _ = this.update(cx, |screen, cx| {
                    screen.jobs.report(
                        job,
                        ui::i18n::tf(
                            "database.import.games_of",
                            &[&format_count(done), &format_count(total)],
                        ),
                        (total > 0).then(|| done as f32 / total as f32),
                    );
                    cx.notify();
                });
            }
            let result = worker.await;
            let _ = this.update(cx, |screen, cx| {
                screen.jobs.finish(job);
                // The structure index changed but the game count did not, so count again.
                screen.catalog.invalidate(&path);
                screen.refresh_catalog(cx);
                match result {
                    Ok(true) => screen
                        .model
                        .toast("database.left.structure_index_ready", cx),
                    Ok(false) => screen
                        .model
                        .toast("database.left.structure_indexing_cancelled", cx),
                    Err(err) => screen.model.toast(
                        ui::i18n::tf(
                            "database.left.could_not_build_structure_index",
                            &[&err.to_string()],
                        ),
                        cx,
                    ),
                }
                if screen.selected_db.as_ref() == Some(&path) {
                    screen.apply_filter(cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
