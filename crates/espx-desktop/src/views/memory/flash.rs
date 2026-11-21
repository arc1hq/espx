use super::MemoryView;
use crate::live::Now;
use crate::store::{BoardRead, BoardTask};
use crate::wording;
use espx_core::espflash;
use espx_core::image::{self, BoardFlash, FlashRead, Identity, TABLE_OFFSET, TABLE_SIZE};
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{
    bytes_text, Banner, Button, ButtonSize, ButtonStyle, Callout, EmptyState, HexMark, HexView,
    IconName, InputEvent, InputField, Label, LabelSize, Page as PageLayout, Section, TextInput,
    Tone, UsageBar, UsageSegment,
};
use gpui::{Entity, Subscription};
use std::rc::Rc;

const SHOWN_LIMIT: u64 = 0x1_0000;
const PEEK: u64 = 0x1000;
const BOOTLOADER: u64 = 0x0;
const ENTRY: usize = 32;

struct Shown {
    board: String,
    address: u64,
    length: u64,
    generation: u64,
    bytes: Rc<[u8]>,
}

pub struct FlashTab {
    address: Entity<TextInput>,
    length: Entity<TextInput>,
    range: Option<(u64, u64)>,
    problem: Option<String>,
    shown: Option<Shown>,
    _inputs: [Subscription; 2],
}

#[derive(Clone)]
struct Part {
    label: String,
    address: u64,
    size: u64,
    tone: Tone,
}

fn parts(read: &FlashRead, flash: &BoardFlash) -> Vec<Part> {
    let mut parts = vec![
        Part {
            label: "Bootloader".to_string(),
            address: BOOTLOADER,
            size: TABLE_OFFSET,
            tone: Tone::Muted,
        },
        Part {
            label: "Partition table".to_string(),
            address: TABLE_OFFSET,
            size: 0x1000,
            tone: Tone::Muted,
        },
    ];
    let mut partitions: Vec<_> = flash
        .partitions
        .iter()
        .filter_map(|partition| Some((partition.offset?, partition)))
        .collect();
    partitions.sort_by_key(|(offset, _)| *offset);
    let mut end = TABLE_OFFSET + 0x1000;
    for (index, (offset, partition)) in partitions.into_iter().enumerate() {
        if offset > end {
            parts.push(Part {
                label: "Unused".to_string(),
                address: end,
                size: offset - end,
                tone: Tone::Muted,
            });
        }
        parts.push(Part {
            label: partition.name.clone(),
            address: offset,
            size: partition.size,
            tone: Tone::Series(index),
        });
        end = end.max(offset + partition.size);
    }
    if let Some(size) = read.flash_size.or(flash.flash_size) {
        if size > end {
            parts.push(Part {
                label: "Free".to_string(),
                address: end,
                size: size - end,
                tone: Tone::Muted,
            });
        }
    }
    parts
}

fn identity(flash: &BoardFlash, compared: Option<&str>, built: bool) -> (Severity, String, String) {
    let named = flash
        .descriptor()
        .map(|descriptor| format!("{} {}", descriptor.project, descriptor.version))
        .unwrap_or_default();
    match (&flash.identity, compared) {
        (Identity::NoDescriptor, _) if flash.app_partition.is_none() => (
            Severity::Info,
            "No app on this flash".to_string(),
            "The flash holds no partition table with an app in it. It may be erased.".to_string(),
        ),
        (Identity::NoDescriptor, _) => (
            Severity::Info,
            "Runs firmware without an app descriptor".to_string(),
            "Only firmware with an app descriptor can be named; esp-hal projects made with New project have one.".to_string(),
        ),
        (Identity::CurrentBuild, _) => (
            Severity::Success,
            "Runs this project's current build".to_string(),
            named,
        ),
        (Identity::OtherBuild { project, version }, _) if !built => (
            Severity::Info,
            format!("Runs a build of {project} {version}"),
            "Build the project to tell whether it is the current build.".to_string(),
        ),
        (Identity::OtherBuild { project, version }, _) => (
            Severity::Warning,
            format!("Runs a different build of {project} {version}"),
            "Not the release build on this Mac. Flash the project to put that build on the board.".to_string(),
        ),
        (Identity::Other { project, version }, Some(compared)) => (
            Severity::Info,
            format!("Runs other firmware: {project} {version}"),
            format!("Not {compared}."),
        ),
        (Identity::Other { project, version }, None) => (
            Severity::Info,
            format!("Runs {project} {version}"),
            "Open its project to tell whether it is the current build.".to_string(),
        ),
    }
}

fn app_marks() -> Vec<HexMark> {
    vec![
        HexMark::new(
            0..24,
            "Image header: magic e9, segments, flash mode and size, entry point",
            Tone::Series(0),
        ),
        HexMark::new(
            24..32,
            "First segment: load address and length",
            Tone::Series(1),
        ),
        HexMark::new(32..36, "App descriptor magic ABCD5432", Tone::Series(2)),
        HexMark::new(48..80, "Version", Tone::Series(3)),
        HexMark::new(80..112, "Project name", Tone::Series(4)),
        HexMark::new(112..144, "Time and date", Tone::Series(5)),
        HexMark::new(
            144..176,
            "ESP-IDF version (esp-hal writes 0.0.0)",
            Tone::Series(0),
        ),
        HexMark::new(
            176..208,
            "ELF sha256, written when the image is made",
            Tone::Series(2),
        ),
    ]
}

fn table_marks(flash: &BoardFlash, table: &[u8]) -> Vec<HexMark> {
    let mut marks: Vec<HexMark> = flash
        .partitions
        .iter()
        .enumerate()
        .map(|(index, partition)| {
            HexMark::new(
                index * ENTRY..(index + 1) * ENTRY,
                format!(
                    "{}: {} {}, {}",
                    partition.name,
                    partition.kind,
                    partition.subtype,
                    bytes_text(partition.size)
                ),
                Tone::Series(index),
            )
        })
        .collect();
    let checksum = flash.partitions.len() * ENTRY;
    if table.get(checksum..checksum + 2) == Some(&[0xeb, 0xeb][..]) {
        marks.push(HexMark::new(
            checksum..checksum + ENTRY,
            "Checksum: the MD5 of the entries above",
            Tone::Muted,
        ));
    }
    marks
}

impl FlashTab {
    pub fn new(cx: &mut Context<MemoryView>) -> FlashTab {
        let address = cx.new(|cx| TextInput::new("0x8000", cx));
        let length = cx.new(|cx| TextInput::new("0x1000", cx));
        let submitted =
            |view: &mut MemoryView, event: &InputEvent, cx: &mut Context<MemoryView>| match event {
                InputEvent::Submitted(_) => view.show_range(cx),
                InputEvent::Changed(_) => {
                    view.flash.problem = None;
                    cx.notify();
                }
            };
        let inputs = [
            cx.subscribe(&address, move |view, _, event: &InputEvent, cx| {
                submitted(view, event, cx);
            }),
            cx.subscribe(&length, move |view, _, event: &InputEvent, cx| {
                submitted(view, event, cx);
            }),
        ];
        FlashTab {
            address,
            length,
            range: None,
            problem: None,
            shown: None,
            _inputs: inputs,
        }
    }

    pub fn reset(&mut self, cx: &mut Context<MemoryView>) {
        self.range = None;
        self.problem = None;
        self.shown = None;
        self.address.update(cx, TextInput::clear);
        self.length.update(cx, TextInput::clear);
    }

    fn aim(&mut self, address: u64, length: u64, cx: &mut Context<MemoryView>) {
        self.range = Some((address, length));
        self.problem = None;
        self.address
            .update(cx, |input, cx| input.set_text(format!("{address:#x}"), cx));
        self.length
            .update(cx, |input, cx| input.set_text(format!("{length:#x}"), cx));
    }

    fn typed(&self, flash_size: Option<u64>, cx: &App) -> Result<(u64, u64), String> {
        let address = image::parse_number(self.address.read(cx).text())
            .ok_or("Enter the address as a number, such as 0x8000.")?;
        let length = image::parse_number(self.length.read(cx).text())
            .ok_or("Enter the length as a number, such as 0x1000.")?;
        espflash::check_range(address, length, flash_size)
            .map_err(|error| wording::error(&error))?;
        Ok((address, length))
    }

    fn bytes(&mut self, board: &str, known: &BoardRead) -> Option<Rc<[u8]>> {
        let (address, length) = self.range?;
        if let Some(shown) = &self.shown {
            let same = shown.board == board
                && shown.address == address
                && shown.length == length
                && shown.generation == known.generation;
            if same {
                return Some(Rc::clone(&shown.bytes));
            }
        }
        let bytes: Rc<[u8]> = Rc::from(known.read.slice(address, length)?);
        self.shown = Some(Shown {
            board: board.to_string(),
            address,
            length,
            generation: known.generation,
            bytes: Rc::clone(&bytes),
        });
        Some(bytes)
    }
}

impl MemoryView {
    fn show_range(&mut self, cx: &mut Context<MemoryView>) {
        let Some(board) = self.board.clone() else {
            return;
        };
        match self.flash.typed(self.flash_size(&board, cx), cx) {
            Ok((_, length)) if length > SHOWN_LIMIT => {
                self.flash.problem = Some(format!(
                    "Show at most {} here; Save to file reads any length.",
                    bytes_text(SHOWN_LIMIT)
                ));
            }
            Ok((address, length)) => {
                self.flash.range = Some((address, length));
                self.flash.problem = None;
                let cached = self
                    .store
                    .read(cx)
                    .flash_of(&board)
                    .and_then(|known| known.as_ref().ok())
                    .is_some_and(|known| known.read.slice(address, length).is_some());
                if !cached {
                    if let Some(held) = self.held(&board, cx) {
                        self.flash.problem = Some(held);
                        cx.notify();
                        return;
                    }
                    self.store.update(cx, |store, cx| {
                        store.dump_board_flash(board, address, length, cx);
                    });
                }
            }
            Err(problem) => self.flash.problem = Some(problem),
        }
        cx.notify();
    }

    fn held(&self, board: &str, cx: &App) -> Option<String> {
        let store = self.store.read(cx);
        if let Some(project) = store.flashing(board, cx) {
            return Some(format!(
                "{project} is being flashed to this board. Read it once that is done."
            ));
        }
        store
            .board_tasks
            .contains_key(board)
            .then(|| "Wait for what the board is doing now to finish.".to_string())
    }

    fn flash_size(&self, board: &str, cx: &App) -> Option<u64> {
        self.store
            .read(cx)
            .flash_of(board)
            .and_then(|known| known.as_ref().ok())
            .and_then(|known| known.read.flash_size)
    }

    fn save_range(&mut self, cx: &mut Context<MemoryView>) {
        let Some(board) = self.board.clone() else {
            return;
        };
        match self.flash.typed(self.flash_size(&board, cx), cx) {
            Ok(_) if self.held(&board, cx).is_some() => self.flash.problem = self.held(&board, cx),
            Ok((address, length)) => {
                self.flash.problem = None;
                self.store.update(cx, |store, cx| {
                    store.pick_flash_file(board, address, length, cx);
                });
            }
            Err(problem) => self.flash.problem = Some(problem),
        }
        cx.notify();
    }

    fn read_button(&self, board: &str, label: &str, cx: &App) -> Button {
        let store = self.store.read(cx);
        let reading = store.board_tasks.get(board) == Some(&BoardTask::Flash);
        let blocked = (store.board_tasks.contains_key(board) && !reading)
            || store.flashing(board, cx).is_some();
        Button::new("memory-read-board", label.to_string())
            .icon(IconName::Refresh)
            .busy(reading)
            .disabled(blocked)
            .on_click(super::super::dispatch(super::super::ReadBoardFlash {
                board: board.to_string(),
            }))
    }

    pub(super) fn flash_tab(&mut self, cx: &mut Context<MemoryView>) -> AnyElement {
        let store = self.store.read(cx);
        let Some(board) = self
            .board
            .clone()
            .filter(|board| store.live.board(board).is_some())
        else {
            return PageLayout::new()
                .child(EmptyState::new(
                    IconName::Memory,
                    "No board plugged in",
                    "Plug in a board to read what its flash holds: the partition table, the app and which firmware it is.",
                ))
                .into_any_element();
        };
        match store.flash_of(&board).cloned() {
            None => PageLayout::new()
                .child(
                    v_flex()
                        .items_center()
                        .gap(Spacing::Large.px())
                        .child(EmptyState::new(
                            IconName::Memory,
                            "Read the board's flash",
                            "See the partition table, the app's first bytes and whether the board runs this project's current build.",
                        ))
                        .child(
                            self.read_button(&board, "Read the board", cx)
                                .style(ButtonStyle::Filled),
                        )
                        .child(resets_note()),
                )
                .into_any_element(),
            Some(Err(error)) => PageLayout::new()
                .child(
                    v_flex()
                        .gap(Spacing::Large.px())
                        .child(Banner::new(Severity::Error, error).title("Could not read the flash"))
                        .child(h_flex().child(self.read_button(&board, "Read again", cx))),
                )
                .into_any_element(),
            Some(Ok(known)) => self.flash_page(&board, &known, cx),
        }
    }

    fn compared(&self, known: &BoardRead, cx: &App) -> (BoardFlash, Callout) {
        let store = self.store.read(cx);
        let opened = self.project.and_then(|id| store.project(id));
        let built = opened
            .and_then(|opened| store.firmware(opened.id))
            .and_then(|firmware| firmware.built())
            .map(|built| built.footprint.sha256.clone());
        let compared = opened.map(|opened| {
            (
                opened.project.name.clone(),
                built.clone().unwrap_or_default(),
            )
        });
        let flash = known.read.flash(
            compared
                .as_ref()
                .map(|(name, sha256)| (name.as_str(), sha256.as_str())),
        );
        let (tone, title, detail) = identity(
            &flash,
            opened.map(|opened| opened.project.name.as_str()),
            built.is_some(),
        );
        let detail = [
            Some(detail).filter(|detail| !detail.is_empty()),
            Some(format!("Read at {}", Now::system().time_of(known.at))),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
        (flash, Callout::new(tone, title).detail(detail))
    }

    fn partition_bar(
        &self,
        parts: &[Part],
        flash: &BoardFlash,
        flash_size: Option<u64>,
        cx: &Context<MemoryView>,
    ) -> UsageBar {
        let selected = self.flash.range.and_then(|(address, _)| {
            parts
                .iter()
                .position(|part| part.address == address && part.label != "Free")
        });
        let weak = cx.weak_entity();
        let clicked = parts.to_vec();
        UsageBar::new("memory-partitions", "Partitions")
            .segments(
                parts
                    .iter()
                    .map(|part| UsageSegment::new(part.label.clone(), part.size, part.tone)),
            )
            .capacity(flash_size)
            .capacity_label("flash")
            .summary(match flash_size {
                Some(size) => format!(
                    "{} partitions on {} of flash",
                    flash.partitions.len(),
                    bytes_text(size)
                ),
                None => format!("{} partitions", flash.partitions.len()),
            })
            .selected(selected)
            .on_segment(move |index, _, cx| {
                let Some(part) = clicked.get(index).cloned() else {
                    return;
                };
                weak.update(cx, |view, cx| {
                    view.flash.aim(part.address, part.size.min(PEEK), cx);
                    view.show_range(cx);
                })
                .ok();
            })
    }

    fn flash_page(
        &mut self,
        board: &str,
        known: &BoardRead,
        cx: &mut Context<MemoryView>,
    ) -> AnyElement {
        let (flash, identity_card) = self.compared(known, cx);
        let parts = parts(&known.read, &flash);
        if self.flash.range.is_none() {
            match known
                .read
                .app_offset()
                .filter(|_| known.read.app().is_some())
            {
                Some(offset) => self.flash.aim(offset, image::APP_HEAD, cx),
                None => self.flash.aim(TABLE_OFFSET, TABLE_SIZE, cx),
            }
        }
        let partition_bar = self.partition_bar(
            &parts,
            &flash,
            known.read.flash_size.or(flash.flash_size),
            cx,
        );
        let hex = self.hex_section(board, known, &flash, &parts, cx);
        PageLayout::new()
            .child(
                v_flex()
                    .gap(Spacing::XLarge.px())
                    .child(
                        v_flex()
                            .gap(Spacing::Small.px())
                            .child(
                                identity_card.end_slot(
                                    self.read_button(board, "Read again", cx)
                                        .size(ButtonSize::Compact),
                                ),
                            )
                            .child(resets_note()),
                    )
                    .child(partition_bar)
                    .child(hex),
            )
            .into_any_element()
    }

    fn hex_section(
        &mut self,
        board: &str,
        known: &BoardRead,
        flash: &BoardFlash,
        parts: &[Part],
        cx: &mut Context<MemoryView>,
    ) -> Div {
        let store = self.store.read(cx);
        let reading = store.board_tasks.get(board) == Some(&BoardTask::Flash);
        let blocked = (store.board_tasks.contains_key(board) && !reading)
            || store.flashing(board, cx).is_some();
        let range = self.flash.range;
        let (title, marks) = match range {
            Some((address, length)) => {
                let named = match parts
                    .iter()
                    .find(|part| part.address <= address && address < part.address + part.size)
                {
                    Some(part) if part.address == address => format!("{} at", part.label),
                    Some(part) => format!("In {} at", part.label),
                    None => "At".to_string(),
                };
                let marks = if Some(address) == known.read.app_offset() {
                    app_marks()
                } else if address == TABLE_OFFSET {
                    table_marks(flash, known.read.table())
                } else {
                    Vec::new()
                };
                (
                    format!("{named} {address:#x}, {}", bytes_text(length)),
                    marks,
                )
            }
            None => (String::new(), Vec::new()),
        };
        let invalid = self.flash.problem.is_some();
        let inputs = h_flex()
            .gap(Spacing::Small.px())
            .child(
                div()
                    .w(px(120.))
                    .child(InputField::new(&self.flash.address).invalid(invalid)),
            )
            .child(
                div()
                    .w(px(100.))
                    .child(InputField::new(&self.flash.length).invalid(invalid)),
            )
            .child(
                Button::new("memory-hex-read", "Read")
                    .size(ButtonSize::Large)
                    .busy(reading)
                    .disabled(blocked)
                    .on_click(cx.listener(|view, _: &ClickEvent, _, cx| view.show_range(cx))),
            )
            .child(
                Button::new("memory-hex-save", "Save to file…")
                    .size(ButtonSize::Large)
                    .disabled(reading || blocked)
                    .on_click(cx.listener(|view, _: &ClickEvent, _, cx| view.save_range(cx))),
            );
        let hex = match self.flash.bytes(board, known) {
            Some(bytes) => {
                HexView::new("memory-hex", range.map_or(0, |(address, _)| address), bytes)
                    .marks(marks)
                    .height(px(260.))
                    .into_any_element()
            }
            None if reading => Label::new("Reading the board…")
                .color(Color::Muted)
                .into_any_element(),
            None => Label::new(
                "Not read yet. Read fetches these bytes from the board, which resets it.",
            )
            .size(LabelSize::Small)
            .color(Color::Muted)
            .into_any_element(),
        };
        v_flex()
            .gap(Spacing::Medium.px())
            .child(Section::new(title).description(
                "Click a partition above, or enter an address and a length. Hover a coloured range to see what it holds; click a byte to decode it.",
            ))
            .child(inputs)
            .children(self.flash.problem.clone().map(|problem| {
                Label::new(problem).size(LabelSize::Small).color(Color::Error)
            }))
            .child(hex)
    }
}

fn resets_note() -> Label {
    Label::new("Reading resets the board; an open monitor pauses and picks up the new boot.")
        .size(LabelSize::XSmall)
        .color(Color::Placeholder)
}
