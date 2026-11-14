use super::{
    dispatch, ConfirmDeleteRecording, OpenRecording, Page, PlayRecording, RenameRecording,
    ShowRecording, ShowRecordingSettings, ToggleRecording,
};
use crate::console::kilobytes;
use crate::live::{self, Now};
use crate::store::Store;
use espx_core::boot::BootReason;
use espx_core::recording::{MomentKind, Saved, Summary};
use espx_desktop::settings::{KeepRecordings, RecordingSpace};
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{
    Button, ButtonSize, ButtonStyle, DropdownMenu, EmptyState, Headline, IconName, Indicator,
    Label, LabelSize, List, ListItem, MenuEntry, Page as PageLayout, Section, Tag,
};
use gpui::{AnyElement, App, Entity, Window};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(IntoElement)]
pub struct RecordingsPage {
    store: Entity<Store>,
}

impl RecordingsPage {
    pub fn new(store: Entity<Store>) -> RecordingsPage {
        RecordingsPage { store }
    }
}

fn thousands(value: usize) -> String {
    let digits = value.to_string();
    let mut grouped = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

fn plural(count: usize, one: &str, many: &str) -> String {
    format!(
        "{} {}",
        thousands(count),
        if count == 1 { one } else { many }
    )
}

pub fn facts(summary: &Summary) -> String {
    let mut parts = vec![
        live::length(summary.duration_ms()),
        plural(summary.events, "event", "events"),
    ];
    match summary.boots() {
        0 => {}
        boots => parts.push(plural(boots, "boot", "boots")),
    }
    parts.join(" · ")
}

fn alarming(reason: BootReason) -> bool {
    match reason {
        BootReason::Watchdog | BootReason::Brownout | BootReason::Panic => true,
        BootReason::PowerOn
        | BootReason::Software
        | BootReason::DeepSleep
        | BootReason::External
        | BootReason::Usb
        | BootReason::Unknown => false,
    }
}

fn reason_word(reason: BootReason) -> &'static str {
    match reason {
        BootReason::Watchdog => "watchdog",
        BootReason::Brownout => "brownout",
        BootReason::Panic => "panic reset",
        BootReason::PowerOn
        | BootReason::Software
        | BootReason::DeepSleep
        | BootReason::External
        | BootReason::Usb
        | BootReason::Unknown => "reset",
    }
}

pub fn problem_tags(summary: &Summary) -> Vec<Tag> {
    let mut tags = Vec::new();
    match summary.panics() {
        0 => {}
        count => tags.push(Tag::new(plural(count, "panic", "panics"), Severity::Error)),
    }
    match summary.exceptions() {
        0 => {}
        count => tags.push(Tag::new(
            plural(count, "exception", "exceptions"),
            Severity::Error,
        )),
    }
    let mut seen = Vec::new();
    for reason in summary
        .reasons()
        .into_iter()
        .filter(|reason| alarming(*reason))
    {
        if !seen.contains(&reason) {
            seen.push(reason);
            tags.push(Tag::new(reason_word(reason), Severity::Warning));
        }
    }
    tags
}

pub fn moment_label(kind: &MomentKind) -> String {
    match kind {
        MomentKind::Boot {
            reason: Some(reason),
        } => format!("Boot, {}", reason.describe()),
        MomentKind::Boot { reason: None } => "Boot".to_string(),
        MomentKind::Panic { message } => format!("Panic: {message}"),
        MomentKind::Exception { kind } => format!("Exception: {kind}"),
        MomentKind::Unplugged => "Unplugged".to_string(),
    }
}

pub fn moment_tone(kind: &MomentKind) -> Option<Severity> {
    match kind {
        MomentKind::Panic { .. } | MomentKind::Exception { .. } => Some(Severity::Error),
        MomentKind::Boot {
            reason: Some(reason),
        } if alarming(*reason) => Some(Severity::Warning),
        MomentKind::Boot { .. } | MomentKind::Unplugged => None,
    }
}

fn keep_words(keep: KeepRecordings, space: RecordingSpace) -> String {
    let age = match keep {
        KeepRecordings::Forever => None,
        KeepRecordings::ThreeMonths => Some("after 3 months"),
        KeepRecordings::Month => Some("after a month"),
        KeepRecordings::Week => Some("after a week"),
    };
    let room = match space {
        RecordingSpace::Unlimited => None,
        RecordingSpace::Mb250 => Some("past 250 MB"),
        RecordingSpace::Gb1 => Some("past 1 GB"),
        RecordingSpace::Gb5 => Some("past 5 GB"),
    };
    match (age, room) {
        (None, None) => "Kept until you delete them.".to_string(),
        (Some(age), None) => format!("Unnamed ones are deleted {age}."),
        (None, Some(room)) => format!("The oldest unnamed ones are deleted {room}."),
        (Some(age), Some(room)) => {
            format!("Unnamed ones are deleted {age}, and the oldest {room}.")
        }
    }
}

fn row(index: usize, file: &Saved, store: &Store, now: &Now, open: Option<&Page>) -> ListItem {
    let started = file.when();
    let time = started.map_or_else(String::new, |ts| now.hour_of(ts));
    let title = match &file.details.name {
        Some(name) => name.clone(),
        None if time.is_empty() => crate::replay::title(None, None, &file.path, now),
        None => time.clone(),
    };
    let summary = store.summary_of(file);
    let mut description = Vec::new();
    if file.details.name.is_some() && !time.is_empty() {
        description.push(time);
    }
    description.push(store.saved_board(file));
    if let Some(project) = file
        .details
        .project
        .as_ref()
        .and_then(|dir| dir.file_name())
    {
        description.push(project.to_string_lossy().into_owned());
    }
    match summary {
        Some(Ok(summary)) => description.push(facts(summary)),
        Some(Err(_)) => description.push("could not be read".to_string()),
        None => description.push("reading…".to_string()),
    }
    description.push(kilobytes(file.bytes));
    let tags: Vec<Tag> = match summary {
        Some(Ok(summary)) => problem_tags(summary),
        Some(Err(_)) => vec![Tag::new("unreadable", Severity::Warning)],
        None => Vec::new(),
    };
    let path = file.path.clone();
    let reveal = file.path.clone();
    let menu = DropdownMenu::new(("recording-menu", index), IconName::Ellipsis)
        .entry(
            MenuEntry::action("Rename…", RenameRecording { path: path.clone() })
                .icon(IconName::Pencil),
        )
        .entry(
            MenuEntry::new("Show in Finder", move |_, cx| cx.reveal_path(&reveal))
                .icon(IconName::Folder),
        )
        .entry(
            MenuEntry::action("Delete…", ConfirmDeleteRecording { path: path.clone() })
                .icon(IconName::Trash)
                .color(Color::Error),
        );
    let item = ListItem::new(("recording-file", index), title)
        .description(description.join(" · "))
        .single_line()
        .end_width(px(ListItem::ACTION_COLUMN))
        .end_slot(
            h_flex()
                .gap(px(4.))
                .children(tags)
                .child(
                    Button::new(("recording-play", index), "Play")
                        .size(ButtonSize::Compact)
                        .icon(IconName::Play)
                        .on_click(dispatch(PlayRecording { path: path.clone() })),
                )
                .child(menu),
        );
    let item = item.on_click(dispatch(ShowRecording { path }));
    if open.is_some() {
        item.title_suffix(Tag::new("open", Severity::Info))
    } else {
        item
    }
}

fn open_pages(store: &Store, cx: &App) -> HashMap<PathBuf, Page> {
    store
        .replays()
        .map(|replay| {
            let replay = replay.read(cx);
            (replay.path.clone(), Page::Recording(replay.id))
        })
        .collect()
}

fn days<'a>(files: &'a [Saved], now: &Now) -> Vec<(String, Vec<(usize, &'a Saved)>)> {
    let mut groups: Vec<(String, Vec<(usize, &Saved)>)> = Vec::new();
    for (index, file) in files.iter().enumerate() {
        let day = file
            .when()
            .map_or_else(|| "Undated".to_string(), |ts| now.day(ts));
        match groups.last_mut().filter(|(known, _)| *known == day) {
            Some((_, rows)) => rows.push((index, file)),
            None => groups.push((day, vec![(index, file)])),
        }
    }
    groups
}

fn live_section(store: &Store) -> Option<AnyElement> {
    let now = store.recordings_now();
    if now.is_empty() {
        return None;
    }
    let rows = now.into_iter().enumerate().map(|(index, recording)| {
        let changing = store.recording_changing(&recording.board);
        ListItem::new(
            ("recording-now", index),
            store.board_label(Some(&recording.board)),
        )
        .start_slot(Indicator::dot(Color::Error).pulsing())
        .description(format!(
            "{} · {}",
            live::uptime(store.now.saturating_sub(recording.since)),
            kilobytes(recording.bytes)
        ))
        .single_line()
        .end_width(px(ListItem::ACTION_COLUMN))
        .end_slot(
            Button::new(("recording-now-stop", index), "Stop")
                .size(ButtonSize::Compact)
                .icon(IconName::Stop)
                .color(Color::Error)
                .busy(changing)
                .on_click(dispatch(ToggleRecording {
                    board: recording.board.clone(),
                })),
        )
    });
    Some(
        v_flex()
            .child(Section::new("Recording now").first())
            .child(List::new().children(rows))
            .into_any_element(),
    )
}

fn header(shown: &[Saved], cx: &App) -> AnyElement {
    let bytes: u64 = shown.iter().map(|file| file.bytes).sum();
    let recordings = &cx.settings().recordings;
    let mut kept = vec![];
    if !shown.is_empty() {
        kept.push(format!(
            "{} · {}.",
            plural(shown.len(), "recording", "recordings"),
            kilobytes(bytes)
        ));
    }
    kept.push(keep_words(recordings.keep, recordings.space));
    v_flex()
        .child(
            h_flex()
                .gap(Spacing::Medium.px())
                .child(div().flex_1().min_w_0().child(Headline::new("Recordings")))
                .child(
                    Button::new("recordings-settings", "Settings")
                        .style(ButtonStyle::Subtle)
                        .size(ButtonSize::Compact)
                        .icon(IconName::Settings)
                        .on_click(dispatch(ShowRecordingSettings)),
                )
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
                    "What boards printed while you recorded them, newest first. Open one to see it all at once, or play it back with its timing.",
                )
                .color(Color::Muted)
                .description(),
            ),
        )
        .child(
            div().mt(Spacing::XSmall.px()).child(
                Label::new(kept.join(" "))
                    .size(LabelSize::Small)
                    .color(Color::Placeholder),
            ),
        )
        .into_any_element()
}

impl RenderOnce for RecordingsPage {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let store = self.store.read(cx);
        let open = open_pages(store, cx);
        let now = Now::system();
        let files: Vec<Saved> = store
            .recording_files
            .iter()
            .filter(|file| !store.is_recording(&file.path))
            .cloned()
            .collect();
        let page = PageLayout::new()
            .child(header(&files, cx))
            .children(live_section(store));
        if files.is_empty() {
            return page.child(EmptyState::new(
                IconName::Record,
                "No recordings yet",
                "Press Record above the output of a running project or a board's monitor, or turn on Record every run in Settings. Each recording keeps what the board printed, its boots and its crashes.",
            ));
        }
        page.children(
            days(&files, &now)
                .into_iter()
                .map(|(day, rows)| -> AnyElement {
                    v_flex()
                        .child(Section::new(day))
                        .child(List::new().children(rows.into_iter().map(|(index, file)| {
                            row(index, file, store, &now, open.get(&file.path))
                        })))
                        .into_any_element()
                }),
        )
    }
}
