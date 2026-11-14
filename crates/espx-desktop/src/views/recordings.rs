use super::{dispatch, navigate, OpenRecording, Page, PlayRecording};
use crate::console::kilobytes;
use crate::live::Now;
use crate::store::Store;
use espx_core::recording::Saved as SessionFile;
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{
    Button, ButtonSize, ButtonStyle, EmptyState, Headline, IconButton, IconName, Label, List,
    ListItem, Page as PageLayout, Section, Tag,
};
use gpui::{AnyElement, App, Entity, Window};
use std::collections::HashMap;

#[derive(IntoElement)]
pub struct RecordingsPage {
    store: Entity<Store>,
}

impl RecordingsPage {
    pub fn new(store: Entity<Store>) -> RecordingsPage {
        RecordingsPage { store }
    }
}

fn row(index: usize, file: &SessionFile, now: &Now, open: Option<Page>) -> ListItem {
    let when = file
        .started
        .map_or_else(|| crate::replay::title(&file.path), |ts| now.time_of(ts));
    let path = file.path.clone();
    let reveal = file.path.clone();
    let item = ListItem::new(("recording-file", index), when)
        .description(format!(
            "{} · {}",
            kilobytes(file.bytes),
            crate::replay::title(&file.path)
        ))
        .single_line()
        .end_width(px(ListItem::ACTION_COLUMN))
        .end_slot(
            h_flex()
                .gap(px(4.))
                .child(
                    IconButton::new(("recording-reveal", index), IconName::Folder)
                        .on_click(move |_, _, cx| cx.reveal_path(&reveal)),
                )
                .child(
                    Button::new(("recording-play", index), "Play")
                        .size(ButtonSize::Compact)
                        .icon(IconName::Play)
                        .on_click(dispatch(PlayRecording { path })),
                ),
        );
    match open {
        Some(page) => item
            .title_suffix(Tag::new("open", Severity::Info))
            .on_click(navigate(page)),
        None => item,
    }
}

fn open_pages(store: &Store, cx: &App) -> HashMap<std::path::PathBuf, Page> {
    store
        .replays()
        .map(|replay| {
            let replay = replay.read(cx);
            (replay.path.clone(), Page::Recording(replay.id))
        })
        .collect()
}

fn groups(files: &[SessionFile]) -> Vec<(&str, Vec<(usize, &SessionFile)>)> {
    let mut groups: Vec<(&str, Vec<(usize, &SessionFile)>)> = Vec::new();
    for (index, file) in files.iter().enumerate() {
        match groups.iter_mut().find(|(folder, _)| *folder == file.folder) {
            Some((_, rows)) => rows.push((index, file)),
            None => groups.push((file.folder.as_str(), vec![(index, file)])),
        }
    }
    groups
}

impl RenderOnce for RecordingsPage {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let store = self.store.read(cx);
        let open = open_pages(store, cx);
        let now = Now::system();
        let page = PageLayout::new()
            .child(
                h_flex()
                    .gap(Spacing::Medium.px())
                    .child(div().flex_1().min_w_0().child(Headline::new("Recordings")))
                    .child(
                        Button::new("recordings-open", "Open file…")
                            .style(ButtonStyle::Subtle)
                            .size(ButtonSize::Compact)
                            .icon(IconName::FolderOpen)
                            .on_click(dispatch(OpenRecording)),
                    ),
            )
            .child(
                div().mt(Spacing::XXSmall.px()).child(
                    Label::new(
                        "What boards printed while you recorded them, newest first. Each one plays back with its original timing.",
                    )
                    .color(Color::Muted)
                    .description(),
                ),
            );
        if store.recording_files.is_empty() {
            return page.child(EmptyState::new(
                IconName::Record,
                "No recordings yet",
                "Press Record above the output of a running project or a board's monitor. Recordings are kept in ~/.espx/sessions.",
            ));
        }
        page.children(groups(&store.recording_files).into_iter().map(
            |(folder, rows)| -> AnyElement {
                v_flex()
                    .child(Section::new(store.folder_label(folder)))
                    .child(List::new().children(rows.into_iter().map(|(index, file)| {
                        row(index, file, &now, open.get(&file.path).cloned())
                    })))
                    .into_any_element()
            },
        ))
    }
}
