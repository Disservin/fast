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
    Ready(ReadyFiles),
    Failed(String),
}

/// A loaded file list, the file picker and the chosen file's download size.
pub(super) struct ReadyFiles {
    files: Vec<PublicFile>,
    picker: TextSelect,
    size: DownloadSize,
    _subscription: Subscription,
}

/// How large the chosen file is, as far as its server says.
enum DownloadSize {
    Checking(String),
    Known(u64),
    Unknown,
}

/// The source picker's first entry, for a URL the user types.
const OWN_URL: &str = "database.public_sources.own_url";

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
        let PublicFiles::Ready(ready) = &self.files else {
            return None;
        };
        let row = ready.picker.read(cx).selected_index(cx)?.row;
        ready.files.get(row).cloned()
    }
}

impl DatabaseScreen {
    /// Asks the server how large the chosen file is, in the background.
    fn check_download_size(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(public) = self.add_database_mut().map(|add| &mut add.public) else {
            return;
        };
        let Some(url) = public.chosen(cx).map(|file| file.url) else {
            return;
        };
        let PublicFiles::Ready(ready) = &mut public.files else {
            return;
        };
        if matches!(&ready.size, DownloadSize::Checking(checking) if *checking == url) {
            return;
        }
        ready.size = DownloadSize::Checking(url.clone());
        let task = cx.background_spawn({
            let url = url.clone();
            async move { crate::public_databases::download_size(&url) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let bytes = task.await;
            let _ = this.update(cx, |screen, cx| {
                let Some(PublicFiles::Ready(ready)) =
                    screen.add_database_mut().map(|add| &mut add.public.files)
                else {
                    return;
                };
                // Only the answer for the file still chosen counts.
                if matches!(&ready.size, DownloadSize::Checking(checking) if *checking == url) {
                    ready.size = bytes.map_or(DownloadSize::Unknown, DownloadSize::Known);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Switches the Web source and loads the collection's files in the background.
    fn choose_catalog(
        &mut self,
        catalog: Option<Catalog>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(add) = self.add_database_mut() {
            add.error = None;
        }
        let Some(public) = self.add_database_mut().map(|add| &mut add.public) else {
            return;
        };
        if public.catalog == catalog {
            return;
        }
        public.catalog = catalog;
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
                let Some(public) = screen.add_database_mut().map(|add| &mut add.public) else {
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
                        let subscription = cx.subscribe_in(
                            &picker,
                            window,
                            |screen, _, _: &SelectEvent<_>, window, cx| {
                                screen.check_download_size(window, cx)
                            },
                        );
                        PublicFiles::Ready(ReadyFiles {
                            files,
                            picker,
                            size: DownloadSize::Unknown,
                            _subscription: subscription,
                        })
                    }
                    Err(err) => PublicFiles::Failed(ui::i18n::tf(
                        "database.public_sources.could_not_load_list_downloads",
                        &[&err.to_string()],
                    )),
                };
                screen.check_download_size(window, cx);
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
                    .child(ui::i18n::t("common.loading"))
                    .into_any_element(),
            ),
            PublicFiles::Ready(ready) => Some(select_el(&ready.picker).into_any_element()),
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
                        .child(field("common.source", select_el(&public.picker))),
                )
                .when_some(files, |row, files| {
                    row.child(div().flex_1().min_w_0().child(field("common.file", files)))
                }),
        );
        if let Some(catalog) = public.catalog {
            body = body.child(
                div()
                    .text_as(13., T.muted)
                    .child(ui::i18n::t(catalog.description())),
            );
        }
        if let PublicFiles::Ready(ready) = &public.files {
            body = body.child(render_download_size(&ready.size));
        }
        body.into_any_element()
    }
}

/// "Download size 80.3 MB", or that the server did not say.
fn render_download_size(size: &DownloadSize) -> gpui::Div {
    let label = h_flex()
        .gap(px(6.))
        .text_as(13., T.muted)
        .child(ui::i18n::t("database.public_sources.download_size"));
    match size {
        DownloadSize::Checking(_) => label.child(ui::i18n::t("database.public_sources.checking")),
        DownloadSize::Known(bytes) => {
            label.child(mono(crate::format::format_bytes(*bytes)).text_color(rgb(T.fg_2)))
        }
        DownloadSize::Unknown => label.child(ui::i18n::t(
            "database.public_sources.unknown_server_does_not_say",
        )),
    }
}
