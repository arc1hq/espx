use super::GalleryView;
use espx_core::boards::{self, PinRole};
use espx_core::chips;
use espx_core::footprint::{self, Footprint};
use espx_core::gpio::{self, PinState};
use espx_core::image::{self, BoardFlash, Identity};
use espx_core::memory::RegionKind;
use espx_core::probe;
use espx_core::size::FlashConfig;
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{
    bytes_text, Banner, Button, ButtonSize, ButtonStyle, Callout, Direction, HexMark, HexView,
    Icon, IconButton, IconName, IconSize, Indicator, Label, LabelSize, List, ListItem, PinGrid,
    PinHeader, PinKind, PinView, Popover, Section, SegmentedControl, Select, SizeRow, Tab, TabBar,
    Tag, Tone, Treemap, TreemapItem, UsageBar, UsageSegment, WatchRow,
};
use gpui::{Entity, WeakEntity};
use std::rc::Rc;

const ELF: &[u8] = include_bytes!("../../../../tests/fixtures/memtest-c6.elf");
const TABLE: &[u8] = include_bytes!("../../../../tests/fixtures/flash-c6-partitions.bin");
const APP: &[u8] = include_bytes!("../../../../tests/fixtures/flash-c6-app-head.bin");
const IO_MUX: &str = include_str!("../../../../tests/fixtures/probe-iomux-c6.txt");
const GPIO: &str = include_str!("../../../../tests/fixtures/probe-gpio-c6.txt");
const BUFFER: &str = include_str!("../../../../tests/fixtures/probe-read-b8-c6.txt");
const TABS: [&str; 4] = ["Firmware", "Flash", "Variables", "Pins"];
const RATES: [&str; 3] = ["Off", "1 Hz", "4 Hz"];
const TYPES: [&str; 6] = ["u32", "i32", "f32", "u8", "bool", "hex"];
const FLASH_SIZE: u64 = 8 * 1024 * 1024;
const TOP: usize = 12;

pub struct MemorySample {
    footprint: Option<Footprint>,
    flash: BoardFlash,
    head: Rc<[u8]>,
    buffer: Rc<[u8]>,
    pins: Vec<PinState>,
    tab: usize,
    region: usize,
    krate: Option<usize>,
    pin: Option<u8>,
    rate: usize,
    kinds: [usize; 4],
    expanded: bool,
}

impl MemorySample {
    pub fn load() -> MemorySample {
        let footprint = chips::find("esp32c6").and_then(|chip| {
            footprint::parse(ELF, chip, FlashConfig::Detected.partition(Some(8 << 20))).ok()
        });
        let sha = espx_core::fetch::sha256_bytes(ELF);
        let mut words = probe::parse_words(IO_MUX);
        words.extend(probe::parse_words(GPIO));
        let pins = gpio::map("esp32c6")
            .map(|map| map.pins(&words))
            .unwrap_or_default();
        let buffer: Vec<u8> = probe::parse_bytes(BUFFER)
            .into_iter()
            .map(|(_, byte)| byte)
            .collect();
        MemorySample {
            footprint,
            flash: image::board_flash(TABLE, Some(APP), Some(("memtest", &sha))),
            head: Rc::from(&APP[..0x200]),
            buffer: Rc::from(buffer),
            pins,
            tab: 0,
            region: 0,
            krate: None,
            pin: Some(15),
            rate: 2,
            kinds: [0, 2, 5, 5],
            expanded: true,
        }
    }
}

fn update(view: &WeakEntity<GalleryView>, cx: &mut App, change: impl FnOnce(&mut MemorySample)) {
    view.update(cx, |gallery, cx| {
        change(&mut gallery.memory);
        cx.notify();
    })
    .ok();
}

pub fn section(sample: &MemorySample, view: &Entity<GalleryView>) -> Vec<AnyElement> {
    let weak = view.downgrade();
    let tabs = TabBar::new().children(TABS.iter().enumerate().map(|(index, label)| {
        let weak = weak.clone();
        Tab::new(("memory-tab", index), *label)
            .toggle_state(sample.tab == index)
            .on_click(move |_, _, cx| update(&weak, cx, |sample| sample.tab = index))
    }));
    let body = match sample.tab {
        0 => firmware(sample, &weak),
        1 => flash(sample),
        2 => variables(sample, &weak),
        _ => pins(sample, &weak),
    };
    vec![
        Section::new("Memory inspector")
            .description("The Memory page's four tabs, composed from the memtest fixtures: the ELF's map, the C6's flash read back, watched statics and the GPIO registers.")
            .into_any_element(),
        v_flex()
            .gap(Spacing::Large.px())
            .child(
                h_flex()
                    .gap(Spacing::Medium.px())
                    .child(Label::new("Memory").weight(FontWeight::MEDIUM))
                    .child(Label::new("/").color(Color::Placeholder))
                    .child(Label::new("memtest on XIAO C6").color(Color::Muted))
                    .child(div().flex_1())
                    .child(Select::new("memory-project", "memtest").option("memtest", true, |_, _| {}))
                    .child(Select::new("memory-board", "XIAO C6").option("XIAO C6", true, |_, _| {})),
            )
            .child(tabs)
            .child(body)
            .into_any_element(),
    ]
}

fn section_label(name: &str) -> String {
    match name {
        ".text" => "Code".to_string(),
        ".rodata" => "Constants".to_string(),
        ".flash.appdesc" => "App descriptor".to_string(),
        ".data" => "Initialised statics".to_string(),
        ".bss" => "Zeroed statics".to_string(),
        ".rwtext" => "Code in RAM".to_string(),
        ".trap" => "Trap vectors".to_string(),
        other => other.to_string(),
    }
}

fn region_bar(footprint: &Footprint, index: usize) -> UsageBar {
    let region = &footprint.regions[index];
    let flash = region.kind == RegionKind::Flash;
    let segments = footprint
        .sections
        .iter()
        .filter(|section| {
            if flash {
                section.loaded
            } else {
                section.region == region.name && section.name != ".stack"
            }
        })
        .enumerate()
        .map(|(position, section)| {
            let label = if flash && section.region != region.name {
                format!("{} (copied to RAM)", section_label(&section.name))
            } else {
                section_label(&section.name)
            };
            UsageSegment::new(label, section.size, Tone::Series(position))
        });
    let bar = UsageBar::new(("region", index), region.name.clone())
        .segments(segments)
        .capacity(region.capacity)
        .capacity_label(if flash { "app partition" } else { "usable" });
    match region.stack {
        Some(stack) => bar.note(format!(
            "The rest, {}, goes to the stack.",
            bytes_text(stack)
        )),
        None if region.used == 0 => bar.note("Nothing is placed here."),
        None => bar,
    }
}

fn firmware(sample: &MemorySample, view: &WeakEntity<GalleryView>) -> Div {
    let Some(footprint) = sample.footprint.as_ref() else {
        return v_flex().child(Label::new("The memtest fixture did not parse."));
    };
    let regions: Vec<usize> = (0..footprint.regions.len())
        .filter(|index| footprint.regions[*index].used > 0)
        .collect();
    let region = &footprint.regions[regions.get(sample.region).copied().unwrap_or(0)];
    let crates: Vec<_> = footprint.crates_in(&region.name).collect();
    let crate_name = |index: usize| {
        crate_label(
            crates
                .get(index)
                .and_then(|crate_use| crate_use.name.as_ref()),
        )
    };
    let chosen = sample
        .krate
        .and_then(|index| crates.get(index).map(|crate_use| crate_use.name.clone()));
    let region_switch = regions.iter().enumerate().fold(
        SegmentedControl::new("memory-region").size(ButtonSize::Compact),
        |control, (position, index)| {
            let weak = view.clone();
            control.option(
                footprint.regions[*index].name.clone(),
                position == sample.region,
                move |_, _, cx| {
                    update(&weak, cx, |sample| {
                        sample.region = position;
                        sample.krate = None;
                    });
                },
            )
        },
    );
    let crumb = h_flex()
        .gap(Spacing::Small.px())
        .child(
            Button::new("memory-crumb-region", region.name.clone())
                .style(ButtonStyle::Subtle)
                .size(ButtonSize::Compact)
                .on_click({
                    let weak = view.clone();
                    move |_, _, cx| update(&weak, cx, |sample| sample.krate = None)
                }),
        )
        .when_some(sample.krate, |crumb, index| {
            crumb
                .child(
                    Icon::new(IconName::ChevronRight)
                        .size(IconSize::XSmall)
                        .color(Color::Placeholder),
                )
                .child(Label::new(crate_name(index)).size(LabelSize::Small))
        });
    v_flex()
        .gap(Spacing::XLarge.px())
        .child(
            h_flex()
                .gap(Spacing::Medium.px())
                .child(Indicator::dot(Color::Success))
                .child(Label::new("Release build of 09:49").size(LabelSize::Small))
                .child(
                    Label::new("esp-hal 1.1.2 · ESP32-C6")
                        .size(LabelSize::Small)
                        .color(Color::Muted),
                )
                .child(div().flex_1())
                .child(
                    Button::new("memory-build", "Build")
                        .icon(IconName::Refresh)
                        .size(ButtonSize::Compact)
                        .on_click(|_, _, _| {}),
                ),
        )
        .children(regions.iter().map(|index| region_bar(footprint, *index)))
        .child(
            Section::new("What takes the space")
                .description(
                    "Crates by the bytes their symbols hold; click one to see its symbols.",
                )
                .end_slot(region_switch),
        )
        .child(crumb)
        .child(crate_map(&crates, sample.krate, view))
        .child(v_flex().children(symbol_rows(footprint, &region.name, chosen.as_ref())))
}

fn crate_label(name: Option<&String>) -> String {
    name.cloned().unwrap_or_else(|| "Other".to_string())
}

fn crate_map(
    crates: &[&footprint::CrateUse],
    selected: Option<usize>,
    view: &WeakEntity<GalleryView>,
) -> Treemap {
    let weak = view.clone();
    Treemap::new("memory-crates")
        .height(px(150.))
        .items(
            crates
                .iter()
                .take(TOP)
                .enumerate()
                .map(|(index, crate_use)| {
                    TreemapItem::new(
                        crate_label(crate_use.name.as_ref()),
                        crate_use.bytes,
                        Tone::Series(index),
                    )
                }),
        )
        .selected(selected)
        .on_item(move |index, _, cx| {
            update(&weak, cx, |sample| {
                sample.krate = if sample.krate == Some(index) {
                    None
                } else {
                    Some(index)
                };
            });
        })
}

fn symbol_rows(
    footprint: &Footprint,
    region: &str,
    chosen: Option<&Option<String>>,
) -> Vec<SizeRow> {
    let symbols: Vec<_> = footprint
        .symbols_in(region)
        .filter(|symbol| chosen.is_none_or(|name| &symbol.krate == name))
        .take(TOP)
        .collect();
    let largest = symbols.first().map_or(1, |symbol| symbol.size);
    symbols
        .iter()
        .enumerate()
        .map(|(index, symbol)| {
            SizeRow::new(
                ("memory-symbol", index),
                symbol.name.clone(),
                symbol.size,
                largest,
            )
            .mono()
            .detail(format!("{:#010x} {}", symbol.address, symbol.section))
            .tone(
                footprint
                    .crates_in(region)
                    .take(TOP)
                    .position(|crate_use| crate_use.name == symbol.krate)
                    .map_or(Tone::Muted, Tone::Series),
            )
            .tooltip(symbol.mangled.clone())
            .on_click(|_, _, _| {})
        })
        .collect()
}

fn identity_line(flash: &BoardFlash) -> (Severity, String) {
    let described = flash
        .image
        .as_ref()
        .and_then(|image| image.descriptor.as_ref())
        .map(|descriptor| format!("{} {}", descriptor.project, descriptor.version))
        .unwrap_or_default();
    match &flash.identity {
        Identity::CurrentBuild => (
            Severity::Success,
            format!("Runs this project's current build, {described}"),
        ),
        Identity::OtherBuild { project, version } => (
            Severity::Warning,
            format!("Runs a different build of {project} {version}"),
        ),
        Identity::Other { project, version } => (
            Severity::Info,
            format!("Runs something else: {project} {version}"),
        ),
        Identity::NoDescriptor => (
            Severity::Info,
            "Runs firmware without an app descriptor".to_string(),
        ),
    }
}

fn flash(sample: &MemorySample) -> Div {
    let flash = &sample.flash;
    let (tone, line) = identity_line(flash);
    let descriptor = flash
        .image
        .as_ref()
        .and_then(|image| image.descriptor.as_ref());
    let mut segments = vec![
        UsageSegment::new("Bootloader", 0x8000, Tone::Muted),
        UsageSegment::new("Partition table", 0x1000, Tone::Muted),
    ];
    let mut end = 0x9000;
    for (index, partition) in flash.partitions.iter().enumerate() {
        segments.push(UsageSegment::new(
            partition.name.clone(),
            partition.size,
            Tone::Series(index),
        ));
        end = partition.end().unwrap_or(end).max(end);
    }
    if end < FLASH_SIZE {
        segments.push(UsageSegment::new("Free", FLASH_SIZE - end, Tone::Muted));
    }
    let marks = [
        HexMark::new(
            0..24,
            "Image header: magic e9, 4 segments, flash mode and size, entry point",
            Tone::Series(0),
        ),
        HexMark::new(
            24..32,
            "First segment: load address and length",
            Tone::Series(1),
        ),
        HexMark::new(32..36, "Descriptor magic ABCD5432", Tone::Series(2)),
        HexMark::new(48..80, "Version", Tone::Series(3)),
        HexMark::new(80..112, "Project name", Tone::Series(4)),
        HexMark::new(112..144, "Time and date", Tone::Series(5)),
        HexMark::new(
            144..176,
            "ESP-IDF version (esp-hal writes 0.0.0)",
            Tone::Series(0),
        ),
        HexMark::new(176..208, "ELF sha256, written by espflash", Tone::Series(2)),
    ];
    v_flex()
        .gap(Spacing::XLarge.px())
        .child(
            v_flex()
                .gap(Spacing::Small.px())
                .child(
                    Callout::new(tone, line)
                        .detail(descriptor.map_or_else(String::new, |descriptor| {
                            format!(
                                "descriptor dated {} {} · ELF sha256 {}…",
                                descriptor.date,
                                descriptor.time,
                                &descriptor.elf_sha256[..12]
                            )
                        }))
                        .end_slot(
                            Button::new("memory-read-board", "Read again")
                                .icon(IconName::Refresh)
                                .size(ButtonSize::Compact)
                                .on_click(|_, _, _| {}),
                        ),
                )
                .child(
                    Label::new("Reading resets the board; an open monitor pauses and picks up the new boot.")
                        .size(LabelSize::XSmall)
                        .color(Color::Placeholder),
                ),
        )
        .child(
            UsageBar::new("memory-partitions", "Partitions")
                .segments(segments)
                .capacity(Some(FLASH_SIZE))
                .summary(format!("{} partitions on 8 MB of flash", flash.partitions.len()))
                .on_segment(|_, _, _| {}),
        )
        .child(
            Section::new("factory at 0x10000")
                .description("The app image's first bytes. Hover a coloured range to see what it holds; click a byte to decode it.")
                .end_slot(
                    h_flex()
                        .gap(Spacing::Small.px())
                        .child(Tag::neutral("0x10000 · 512 B"))
                        .child(Button::new("memory-save", "Save to file…").size(ButtonSize::Compact).on_click(|_, _, _| {})),
                ),
        )
        .child(HexView::new("memory-hex", 0x1_0000, Rc::clone(&sample.head)).marks(marks).height(px(200.)))
}

fn series(points: impl Iterator<Item = f64>) -> Vec<(f64, f64)> {
    points
        .enumerate()
        .map(|(index, value)| (f64::from(u32::try_from(index).unwrap_or(0)) * 0.25, value))
        .collect()
}

fn type_select(sample: &MemorySample, view: &WeakEntity<GalleryView>, row: usize) -> Select {
    TYPES.iter().enumerate().fold(
        Select::new(("memory-type", row), TYPES[sample.kinds[row]]).min_width(px(88.)),
        |select, (index, kind)| {
            let weak = view.clone();
            select.option(*kind, sample.kinds[row] == index, move |_, cx| {
                update(&weak, cx, |sample| sample.kinds[row] = index);
            })
        },
    )
}

fn variables(sample: &MemorySample, view: &WeakEntity<GalleryView>) -> Div {
    let footprint = sample.footprint.as_ref();
    let matches: Vec<_> = footprint
        .map(|footprint| {
            footprint
                .data_symbols()
                .filter(|symbol| symbol.krate.as_deref() == Some("memtest"))
                .take(4)
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    let rate = RATES.iter().enumerate().fold(
        SegmentedControl::new("memory-rate").size(ButtonSize::Compact),
        |control, (index, label)| {
            let weak = view.clone();
            control.option(*label, sample.rate == index, move |_, _, cx| {
                update(&weak, cx, |sample| sample.rate = index);
            })
        },
    );
    let remove = |row: usize| {
        IconButton::new(("memory-unwatch", row), IconName::Close).on_click(|_, _, _| {})
    };
    let counter = series((0..40).map(|step| f64::from(step) * 12.5 + 700.));
    let temperature = series((0..40).map(|step| {
        let phase = f64::from(step % 40) / 40.;
        let x = phase * 2. - 1.;
        22. + 3. * 4. * x * (1. - x.abs())
    }));
    let span = (0., 9.75);
    let expand = {
        let weak = view.clone();
        move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            update(&weak, cx, |sample| sample.expanded = !sample.expanded);
        }
    };
    v_flex()
        .gap(Spacing::Large.px())
        .child(
            List::new().children(matches.iter().enumerate().map(|(index, symbol)| {
                ListItem::new(("memory-match", index), symbol.name.clone())
                    .single_line()
                    .description(format!("{:#010x} · {} · {}", symbol.address, bytes_text(symbol.size), symbol.section))
                    .end_slot(Button::new(("memory-watch", index), "Watch").icon(IconName::Plus).size(ButtonSize::Compact).on_click(|_, _, _| {}))
            })),
        )
        .child(
            Section::new("Watching")
                .description("Read over the board's USB-JTAG port while it runs; nothing is halted or reset.")
                .end_slot(rate),
        )
        .child(Banner::new(Severity::Info, "Paused while espx flash flashes the board. Watching resumes on the new firmware."))
        .child(
            List::new()
                .child(
                    WatchRow::new("memory-watch-counter", "memtest::COUNTER", "0x40800fc0 · 4 B · .bss")
                        .krate(Some("memtest".into()))
                        .value("1187", true)
                        .history(counter, Tone::Series(0), span)
                        .control(type_select(sample, view, 0))
                        .control(remove(0)),
                )
                .child(
                    WatchRow::new("memory-watch-temperature", "memtest::TEMPERATURE", "0x40800e5c · 4 B · .data")
                        .krate(Some("memtest".into()))
                        .value("23.40", false)
                        .history(temperature, Tone::Series(1), span)
                        .control(type_select(sample, view, 1))
                        .control(remove(1)),
                )
                .child(
                    WatchRow::new("memory-watch-stats", "memtest::STATS", "0x40801148 · 16 B · .bss")
                        .krate(Some("memtest".into()))
                        .value("1f 03 00 00 00 00 01 00 …", false)
                        .control(type_select(sample, view, 2))
                        .control(remove(2)),
                )
                .child(
                    WatchRow::new("memory-watch-buffer", "memtest::BUFFER", "0x40801158 · 64 B · .bss · click to collapse")
                        .krate(Some("memtest".into()))
                        .value("00 01 02 03 …", true)
                        .stale(sample.rate == 0)
                        .control(type_select(sample, view, 3))
                        .control(remove(3))
                        .on_click(expand)
                        .expanded(sample.expanded.then(|| {
                            HexView::new("memory-buffer-hex", 0x4080_1158, Rc::clone(&sample.buffer))
                                .changed(16..22)
                                .height(px(84.))
                                .into_any_element()
                        })),
                ),
        )
}

fn direction(pin: &PinState) -> Option<Direction> {
    if pin.is_output() {
        Some(Direction::Output)
    } else {
        pin.pad.input_enabled.then_some(Direction::Input)
    }
}

fn header_pin(sample: &MemorySample, label: &str, gpio: u8) -> PinView {
    let state = sample.pins.get(usize::from(gpio));
    PinView::gpio(label.to_string(), gpio)
        .level(state.map(PinState::shown_level))
        .direction(state.and_then(direction))
        .function(
            state
                .and_then(|pin| pin.label.clone())
                .map(SharedString::from),
        )
        .changed(gpio == 15)
}

fn details(pin: &PinState) -> Popover {
    let yes = |value: bool| if value { "on" } else { "off" };
    let mono = |text: String| Label::new(text).mono().size(LabelSize::XSmall);
    Popover::new(format!("GPIO{}", pin.gpio))
        .leading(Indicator::dot(if pin.shown_level() {
            Color::Success
        } else {
            Color::Muted
        }))
        .description(format!(
            "{} · {}",
            if pin.shown_level() { "high" } else { "low" },
            if pin.is_output() { "output" } else { "input" }
        ))
        .row(
            "IO_MUX function",
            mono(format!(
                "{} ({})",
                pin.function,
                pin.label.clone().unwrap_or_else(|| "GPIO".into())
            )),
        )
        .row("Pull", mono(pin.pad.pull.label().to_string()))
        .row("Drive", mono(format!("{}", pin.pad.drive)))
        .row("Input enable", mono(yes(pin.pad.input_enabled).to_string()))
        .row(
            "Output signal",
            mono(
                pin.signal
                    .clone()
                    .unwrap_or_else(|| "GPIO OUT register".into()),
            ),
        )
        .row(
            "Inputs from it",
            mono(if pin.inputs.is_empty() {
                "none".into()
            } else {
                pin.inputs.join(", ")
            }),
        )
        .row("IO_MUX_GPIO", mono(format!("{:#010x}", pin.io_mux_word)))
        .row("FUNC_OUT_SEL", mono(format!("{:#010x}", pin.out_sel_word)))
}

fn pins(sample: &MemorySample, view: &WeakEntity<GalleryView>) -> Div {
    let xiao = boards::find("xiao-esp32c6").ok();
    let column = |index: usize| -> Vec<PinView> {
        xiao.and_then(|board| board.headers.get(index))
            .map(|header| {
                header
                    .pins
                    .iter()
                    .map(|pin| match pin.role {
                        PinRole::Gpio(gpio) => header_pin(sample, pin.label, gpio),
                        PinRole::Power => PinView::fixed(pin.label, PinKind::Power),
                        PinRole::Ground => PinView::fixed(pin.label, PinKind::Ground),
                        PinRole::Other => PinView::fixed(pin.label, PinKind::Other),
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let left = column(0);
    let right = column(1);
    let select = |gpio: u8, _: &mut Window, cx: &mut App, weak: &WeakEntity<GalleryView>| {
        update(weak, cx, |sample| sample.pin = Some(gpio));
    };
    let header = {
        let weak = view.clone();
        PinHeader::new("memory-header", "Seeed Studio XIAO ESP32C6")
            .left(left)
            .right(right)
            .selected(sample.pin)
            .on_pin(move |gpio, window, cx| select(gpio, window, cx, &weak))
    };
    let on_board = {
        let weak = view.clone();
        PinGrid::new("memory-onboard")
            .columns(2)
            .pins([header_pin(sample, "LED", 15), header_pin(sample, "BOOT", 9)])
            .selected(sample.pin)
            .on_pin(move |gpio, window, cx| select(gpio, window, cx, &weak))
    };
    let grid = {
        let weak = view.clone();
        PinGrid::new("memory-grid")
            .columns(4)
            .pins(sample.pins.iter().map(|pin| {
                PinView::gpio(format!("GPIO{}", pin.gpio), pin.gpio)
                    .level(Some(pin.shown_level()))
                    .direction(direction(pin))
                    .function(pin.label.clone().map(SharedString::from))
            }))
            .selected(sample.pin)
            .on_pin(move |gpio, window, cx| select(gpio, window, cx, &weak))
    };
    let popover = sample
        .pin
        .and_then(|gpio| sample.pins.get(usize::from(gpio)))
        .map(details);
    v_flex()
        .gap(Spacing::XLarge.px())
        .child(
            h_flex()
                .items_start()
                .gap(Spacing::XLarge.px())
                .child(div().flex_1().min_w_0().child(header))
                .children(popover.map(|popover| div().flex_none().child(popover))),
        )
        .child(
            Section::new("On the board")
                .description("Wired to the LED and the BOOT button, not to the header."),
        )
        .child(div().w(px(420.)).child(on_board))
        .child(
            Section::new("Every GPIO")
                .description("What the page shows for a chip whose board espx does not know."),
        )
        .child(grid)
}
