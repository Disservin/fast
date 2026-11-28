//! Add database › Web: picking a free public collection and one of its files.

use super::*;
use crate::public_databases::{Catalog, PublicFile};

/// The public collection chosen in the Add database dialog and its file list.
pub(super) struct PublicSource {
    /// `None` while the user types their own download URL.
    pub catalog: Option<Catalog>,
    pub picker: TextSelect,
    pub files: PublicFiles,
    _subscription: Subscription,
}

/// The chosen collection's downloads, fetched when the user picks it.
pub(super) enum PublicFiles {
    None,
    Loading,
    Ready(Vec<PublicFile>, TextSelect),
    Failed(String),
}

/// The source picker's first entry, for a URL the user types.
const OWN_URL: &str = "Your own URL";

impl PublicSource {
    /// Starts on the user's own URL, so opening the dialog fetches nothing.
    pub(super) fn new(window: &mut Window, cx: &mut Context<DatabaseScreen>) -> Self {
        let items = std::iter::once(OWN_URL)
            .chain(Catalog::ALL.iter().map(|catalog| catalog.name()))
            .map(SharedString::from)
            .collect();
        let picker = new_select(items, 0, window, cx);
        let subscription = cx.subscribe_in(
            &picker,
            window,
            |screen, picker, _: &SelectEvent<_>, window, cx| {
                let row = picker
                    .read(cx)
                    .selected_index(cx)
                    .map_or(0, |index| index.row);
                let catalog = row.checked_sub(1).and_then(|row| Catalog::ALL.get(row));
                screen.choose_catalog(catalog.copied(), window, cx);
            },
        );
        Self {
            catalog: None,
            picker,
            files: PublicFiles::None,
            _subscription: subscription,
        }
    }

    /// The file chosen for download, if the list has loaded.
    pub(super) fn chosen(&self, cx: &gpui::App) -> Option<PublicFile> {
        let PublicFiles::Ready(files, picker) = &self.files else {
            return None;
        };
        let row = picker.read(cx).selected_index(cx)?.row;
        files.get(row).cloned()
    }
}

impl DatabaseScreen {
    /// Switches the Web source and loads the collection's files in the background.
    fn choose_catalog(
        &mut self,
        catalog: Option<Catalog>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(public) = self.add_database.as_mut().map(|add| &mut add.public) else {
            return;
        };
        if public.catalog == catalog {
            return;
        }
        public.catalog = catalog;
        self.collection_error = None;
        let Some(catalog) = catalog else {
            public.files = PublicFiles::None;
            cx.notify();
            return;
        };
        public.files = PublicFiles::Loading;
        let task = cx.background_spawn(async move { catalog.files() });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |screen, window, cx| {
                let Some(public) = screen.add_database.as_mut().map(|add| &mut add.public) else {
                    return;
                };
                // The user may have picked another collection meanwhile.
                if public.catalog != Some(catalog) {
                    return;
                }
                public.files = match result {
                    Ok(files) => {
                        let labels: Vec<SharedString> = files
                            .iter()
                            .map(|file| SharedString::from(file.label.clone()))
                            .collect();
                        // Some collections offer hundreds of files, so the list can be searched.
                        let picker = cx.new(|cx| {
                            gpui_component::select::SelectState::new(
                                gpui_component::select::SearchableVec::new(labels),
                                Some(gpui_component::IndexPath::new(0)),
                                window,
                                cx,
                            )
                            .searchable(true)
                        });
                        PublicFiles::Ready(files, picker)
                    }
                    Err(err) => PublicFiles::Failed(ui::i18n::tf(
                        "Could not load the list of downloads: {}",
                        &[&err.to_string()],
                    )),
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The Web source and file pickers, with what the chosen collection holds.
    pub(super) fn render_public_source(&self, public: &PublicSource) -> AnyElement {
        let files = match &public.files {
            PublicFiles::None => None,
            PublicFiles::Loading => Some(
                div()
                    .h(px(34.))
                    .flex()
                    .items_center()
                    .text_as(13., T.muted)
                    .child(ui::i18n::t("Loading…"))
                    .into_any_element(),
            ),
            PublicFiles::Ready(_, picker) => Some(select_el(picker).into_any_element()),
            PublicFiles::Failed(error) => Some(
                div()
                    .h(px(34.))
                    .flex()
                    .items_center()
                    .text_as(13., T.warn)
                    .child(error.clone())
                    .into_any_element(),
            ),
        };
        let mut body = v_flex().gap(px(6.)).child(
            h_flex()
                .gap(px(10.))
                .items_end()
                .child(
                    div()
                        .w(px(200.))
                        .child(field("Source", select_el(&public.picker))),
                )
                .when_some(files, |row, files| {
                    row.child(div().flex_1().min_w_0().child(field("File", files)))
                }),
        );
        if let Some(catalog) = public.catalog {
            body = body.child(
                div()
                    .text_as(13., T.muted)
                    .child(ui::i18n::t(catalog.description())),
            );
        }
        body.into_any_element()
    }
}
