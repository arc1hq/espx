use super::MemoryView;
use crate::live::{Now, ProjectId};
use crate::store::Built;
use crate::wording;
use espx_core::footprint::{self, Footprint, Query, SymbolUse};
use espx_core::memory::RegionKind;
use espx_core::size::AppPartition;
use espx_desktop::fuzzy;
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{
    bytes_text, Button, ButtonSize, ButtonStyle, Card, Details, Icon, IconName, IconSize,
    Indicator, InputEvent, InputField, Label, LabelSize, Page as PageLayout, Section,
    SegmentedControl, SizeRow, TextInput, Tone, Treemap, TreemapItem, UsageBar, UsageSegment,
};
use gpui::{Entity, Subscription};
use std::rc::Rc;

struct Measured {
    partition: Option<AppPartition>,
    note: Option<String>,
}

const CRATES: usize = 12;
const ROWS: usize = 25;
const MORE: usize = 100;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Key {
    sha256: String,
    region: String,
    section: Option<String>,
    krate: Option<String>,
}

pub struct Explorer {
    region: Option<String>,
    section: Option<String>,
    krate: Option<String>,
    symbol: Option<(String, u64)>,
    shown: usize,
    search: Entity<TextInput>,
    narrowed: Option<(Key, Rc<Footprint>)>,
    ranked: Option<(Key, String, Rc<[usize]>)>,
    _search: Subscription,
}

impl Explorer {
    pub fn new(cx: &mut Context<MemoryView>) -> Explorer {
        let search = cx.new(|cx| TextInput::new("Search symbols", cx));
        let subscription = cx.subscribe(&search, |view, _, event: &InputEvent, cx| {
            if let InputEvent::Changed(_) = event {
                view.explorer.shown = ROWS;
                view.explorer.symbol = None;
                cx.notify();
            }
        });
        Explorer {
            region: None,
            section: None,
            krate: None,
            symbol: None,
            shown: ROWS,
            search,
            narrowed: None,
            ranked: None,
            _search: subscription,
        }
    }

    pub fn reset(&mut self, cx: &mut Context<MemoryView>) {
        self.region = None;
        self.drill(None, None);
        self.search.update(cx, TextInput::clear);
    }

    fn drill(&mut self, section: Option<String>, krate: Option<String>) {
        self.section = section;
        self.krate = krate;
        self.symbol = None;
        self.shown = ROWS;
    }

    fn region_of<'a>(&self, footprint: &'a Footprint) -> &'a str {
        let used = || footprint.regions.iter().filter(|region| region.used > 0);
        self.region
            .as_deref()
            .and_then(|name| used().find(|region| region.name == name))
            .or_else(|| used().next())
            .or_else(|| footprint.regions.first())
            .map_or("", |region| region.name.as_str())
    }

    fn narrowed(&mut self, footprint: &Footprint) -> Rc<Footprint> {
        let key = Key {
            sha256: footprint.sha256.clone(),
            region: self.region_of(footprint).to_string(),
            section: self.section.clone(),
            krate: self.krate.clone(),
        };
        if let Some((known, narrowed)) = &self.narrowed {
            if *known == key {
                return Rc::clone(narrowed);
            }
        }
        let query = Query {
            region: Some(key.region.clone()),
            section: key.section.clone(),
            krate: key.krate.clone(),
            top: None,
        };
        let narrowed = Rc::new(footprint.narrow(&query).unwrap_or_else(|_| Footprint {
            crates: Vec::new(),
            symbols: Vec::new(),
            ..footprint.clone()
        }));
        self.narrowed = Some((key, Rc::clone(&narrowed)));
        self.ranked = None;
        narrowed
    }

    fn ranked(&mut self, narrowed: &Footprint, query: &str) -> Option<Rc<[usize]>> {
        let query = query.trim();
        if query.is_empty() {
            return None;
        }
        let key = self.narrowed.as_ref().map(|(key, _)| key.clone())?;
        if let Some((known, text, ranked)) = &self.ranked {
            if *known == key && text == query {
                return Some(Rc::clone(ranked));
            }
        }
        let ranked: Rc<[usize]> = fuzzy::rank(
            query,
            narrowed.symbols.iter().map(|symbol| symbol.name.as_str()),
        )
        .into_iter()
        .map(|found| found.candidate)
        .collect();
        self.ranked = Some((key, query.to_string(), Rc::clone(&ranked)));
        Some(ranked)
    }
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
        ".rtc_fast.text" => "Code in RTC memory".to_string(),
        ".rtc_fast.data" | ".rtc_fast.bss" => "Statics in RTC memory".to_string(),
        other => other.to_string(),
    }
}

fn crate_name(krate: Option<&String>) -> String {
    footprint::crate_label(krate.map(String::as_str)).to_string()
}

impl MemoryView {
    pub(super) fn firmware_tab(
        &mut self,
        project: ProjectId,
        built: &Built,
        rebuild: Button,
        notice: Option<AnyElement>,
        cx: &mut Context<MemoryView>,
    ) -> AnyElement {
        let footprint = &built.footprint;
        let reading = self
            .store
            .read(cx)
            .firmware(project)
            .is_some_and(|firmware| matches!(firmware, crate::store::Firmware::Reading(_)));
        let region = self.explorer.region_of(footprint).to_string();
        let narrowed = self.explorer.narrowed(footprint);
        let query = self.explorer.search.read(cx).text().to_string();
        let ranked = self.explorer.ranked(&narrowed, &query);
        let chip = self
            .store
            .read(cx)
            .project(project)
            .and_then(|opened| opened.project.chip)
            .map_or_else(String::new, |chip| chip.name.to_string());
        let facts = [
            built.hal.as_ref().map(|hal| format!("esp-hal {hal}")),
            Some(chip).filter(|chip| !chip.is_empty()),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
        let status = h_flex()
            .gap(Spacing::Medium.px())
            .child(if reading {
                Icon::new(IconName::Loader)
                    .size(IconSize::XSmall)
                    .color(Color::Muted)
                    .spinning()
                    .into_any_element()
            } else {
                Indicator::dot(Color::Success).into_any_element()
            })
            .child(
                Label::new(format!(
                    "Release build of {}",
                    Now::system().time_of(built.modified)
                ))
                .size(LabelSize::Small),
            )
            .child(Label::new(facts).size(LabelSize::Small).color(Color::Muted))
            .child(div().flex_1())
            .child(rebuild.size(ButtonSize::Compact));
        let measured = self.measured(built, cx);
        let bars: Vec<AnyElement> = footprint
            .regions
            .iter()
            .filter(|candidate| candidate.used > 0)
            .enumerate()
            .map(|(index, candidate)| {
                self.region_bar(footprint, index, &candidate.name, &measured, cx)
            })
            .collect();
        PageLayout::new()
            .child(
                v_flex()
                    .gap(Spacing::XLarge.px())
                    .children(notice)
                    .child(status)
                    .children(bars)
                    .child(self.space_header(footprint, &region, cx))
                    .child(self.drill_crumb(&region, cx))
                    .when(
                        self.explorer.krate.is_none() && ranked.is_none(),
                        |column| column.child(MemoryView::crate_map(&narrowed, cx)),
                    )
                    .child(self.symbol_list(&narrowed, ranked.as_deref(), cx)),
            )
            .into_any_element()
    }

    fn measured(&self, built: &Built, cx: &Context<MemoryView>) -> Measured {
        let store = self.store.read(cx);
        let board = self.board.as_deref();
        let board_flash = board.and_then(|board| store.flash_size_of(board, cx));
        let partition = built.partition(board_flash);
        let label = board.map(|board| store.board_label(Some(board)));
        Measured {
            partition,
            note: partition.map(|partition| {
                wording::measured_against(partition, board_flash, label.as_deref())
            }),
        }
    }

    fn region_bar(
        &self,
        footprint: &Footprint,
        index: usize,
        name: &str,
        measured: &Measured,
        cx: &Context<MemoryView>,
    ) -> AnyElement {
        let Ok(region) = footprint.region_named(name) else {
            return div().into_any_element();
        };
        let region = region.against(measured.partition);
        let flash = region.kind == RegionKind::Flash;
        let sections: Vec<String> = footprint
            .sections_in(&region.name)
            .map(|section| section.name.clone())
            .collect();
        let segments =
            footprint
                .sections_in(&region.name)
                .enumerate()
                .map(|(position, section)| {
                    let label = if flash && section.region != region.name {
                        format!("{} (copied to RAM)", section_label(&section.name))
                    } else {
                        section_label(&section.name)
                    };
                    UsageSegment::new(label, section.size, Tone::Series(position))
                });
        let selected = (self.explorer.region.as_deref() == Some(region.name.as_str()))
            .then(|| {
                self.explorer
                    .section
                    .as_ref()
                    .and_then(|chosen| sections.iter().position(|section| section == chosen))
            })
            .flatten();
        let weak = cx.weak_entity();
        let region_name = region.name.clone();
        let bar = UsageBar::new(("memory-region", index), region.name.clone())
            .segments(segments)
            .capacity(region.capacity)
            .capacity_label(region.kind.capacity())
            .selected(selected)
            .on_segment(move |position, _, cx| {
                let Some(section) = sections.get(position).cloned() else {
                    return;
                };
                let region = region_name.clone();
                weak.update(cx, |view, cx| {
                    let again = view.explorer.region.as_deref() == Some(region.as_str())
                        && view.explorer.section.as_deref() == Some(section.as_str());
                    view.explorer.region = Some(region);
                    view.explorer.drill((!again).then_some(section), None);
                    cx.notify();
                })
                .ok();
            });
        let note = match region.stack {
            Some(stack) => Some(format!(
                "The rest, {}, goes to the stack.",
                bytes_text(stack)
            )),
            None => measured.note.clone().filter(|_| flash),
        };
        match note {
            Some(note) => bar.note(note).into_any_element(),
            None => bar.into_any_element(),
        }
    }

    fn space_header(
        &self,
        footprint: &Footprint,
        region: &str,
        cx: &Context<MemoryView>,
    ) -> AnyElement {
        let switch = footprint
            .regions
            .iter()
            .filter(|candidate| candidate.used > 0)
            .fold(
                SegmentedControl::new("memory-region-switch").size(ButtonSize::Compact),
                |control, candidate| {
                    let name = candidate.name.clone();
                    let weak = cx.weak_entity();
                    control.option(
                        candidate.name.clone(),
                        candidate.name == region,
                        move |_, _, cx| {
                            let name = name.clone();
                            weak.update(cx, |view, cx| {
                                view.explorer.region = Some(name);
                                view.explorer.drill(None, None);
                                cx.notify();
                            })
                            .ok();
                        },
                    )
                },
            );
        v_flex()
            .gap(Spacing::Medium.px())
            .child(
                Section::new("What takes the space")
                    .description(
                        "Crates by the bytes their symbols hold. Click a crate, or a part of a bar above, to see its symbols.",
                    )
                    .end_slot(switch),
            )
            .child(InputField::new(&self.explorer.search).icon(IconName::Search))
            .into_any_element()
    }

    fn drill_crumb(&self, region: &str, cx: &Context<MemoryView>) -> AnyElement {
        let chevron = || {
            Icon::new(IconName::ChevronRight)
                .size(IconSize::XSmall)
                .color(Color::Placeholder)
                .into_any_element()
        };
        let step = |id: &'static str, label: String, back: fn(&mut MemoryView)| {
            let weak = cx.weak_entity();
            Button::new(id, label)
                .style(ButtonStyle::Subtle)
                .size(ButtonSize::Compact)
                .on_click(move |_, _, cx| {
                    weak.update(cx, |view, cx| {
                        back(view);
                        cx.notify();
                    })
                    .ok();
                })
                .into_any_element()
        };
        let explorer = &self.explorer;
        let mut steps = vec![step("memory-crumb-region", region.to_string(), |view| {
            view.explorer.drill(None, None);
        })];
        if let Some(section) = &explorer.section {
            steps.push(chevron());
            steps.push(step(
                "memory-crumb-section",
                section_label(section),
                |view| {
                    let section = view.explorer.section.clone();
                    view.explorer.drill(section, None);
                },
            ));
        }
        if let Some(krate) = &explorer.krate {
            steps.push(chevron());
            steps.push(step("memory-crumb-crate", krate.clone(), |view| {
                view.explorer.symbol = None;
            }));
        }
        if let Some((mangled, _)) = &explorer.symbol {
            let name = explorer
                .narrowed
                .as_ref()
                .and_then(|(_, narrowed)| {
                    narrowed
                        .symbols
                        .iter()
                        .find(|symbol| &symbol.mangled == mangled)
                })
                .map_or_else(|| mangled.clone(), |symbol| symbol.name.clone());
            steps.push(chevron());
            steps.push(
                div()
                    .min_w_0()
                    .child(Label::new(name).size(LabelSize::Small).mono().truncate())
                    .into_any_element(),
            );
        }
        h_flex()
            .min_w_0()
            .gap(Spacing::XSmall.px())
            .children(steps)
            .into_any_element()
    }

    fn crate_map(narrowed: &Footprint, cx: &Context<MemoryView>) -> AnyElement {
        let crates: Vec<String> = narrowed
            .crates
            .iter()
            .take(CRATES)
            .map(|crate_use| crate_name(crate_use.name.as_ref()))
            .collect();
        if crates.is_empty() {
            return div().into_any_element();
        }
        let weak = cx.weak_entity();
        Treemap::new("memory-crates")
            .height(px(150.))
            .items(
                narrowed
                    .crates
                    .iter()
                    .take(CRATES)
                    .enumerate()
                    .map(|(index, crate_use)| {
                        TreemapItem::new(
                            crate_name(crate_use.name.as_ref()),
                            crate_use.bytes,
                            Tone::Series(index),
                        )
                    }),
            )
            .on_item(move |index, _, cx| {
                let Some(krate) = crates.get(index).cloned() else {
                    return;
                };
                weak.update(cx, |view, cx| {
                    let section = view.explorer.section.clone();
                    view.explorer.drill(section, Some(krate));
                    cx.notify();
                })
                .ok();
            })
            .into_any_element()
    }

    fn symbol_card(symbol: &SymbolUse) -> AnyElement {
        let size = if symbol.size < 1024 {
            format!("{} bytes", symbol.size)
        } else {
            format!("{} ({} bytes)", bytes_text(symbol.size), symbol.size)
        };
        let details = Details::new()
            .row("Name", symbol.name.clone())
            .row("Symbol", symbol.mangled.clone())
            .row("Address", format!("{:#010x}", symbol.address))
            .row("Size", size)
            .row("Section", symbol.section.clone())
            .row("Region", symbol.region.clone())
            .text("Crate", crate_name(symbol.krate.as_ref()))
            .text(
                "Kind",
                match symbol.kind {
                    footprint::Kind::Code => "Code",
                    footprint::Kind::Data => "Data",
                },
            );
        div()
            .pt(Spacing::XSmall.px())
            .pb(Spacing::Medium.px())
            .child(Card::new("memory-symbol-card").child(details))
            .into_any_element()
    }

    fn symbol_list(
        &self,
        narrowed: &Footprint,
        ranked: Option<&[usize]>,
        cx: &Context<MemoryView>,
    ) -> AnyElement {
        let symbols: Vec<&SymbolUse> = match ranked {
            Some(ranked) => ranked
                .iter()
                .filter_map(|index| narrowed.symbols.get(*index))
                .collect(),
            None => narrowed.symbols.iter().collect(),
        };
        let total: u64 = symbols.iter().map(|symbol| symbol.size).sum();
        let count = symbols.len();
        let largest = symbols.iter().map(|symbol| symbol.size).max().unwrap_or(1);
        let tones: Vec<Option<String>> = narrowed
            .crates
            .iter()
            .take(CRATES)
            .map(|crate_use| crate_use.name.clone())
            .collect();
        let rows: Vec<AnyElement> = symbols
            .iter()
            .take(self.explorer.shown)
            .enumerate()
            .flat_map(|(index, symbol)| {
                let weak = cx.weak_entity();
                let chosen = (symbol.mangled.clone(), symbol.address);
                let open = self.explorer.symbol.as_ref() == Some(&chosen);
                let row = SizeRow::new(
                    ("memory-symbol", index),
                    symbol.name.clone(),
                    symbol.size,
                    largest,
                )
                .mono()
                .detail(format!(
                    "{:#010x} · {} · {}",
                    symbol.address,
                    symbol.section,
                    crate_name(symbol.krate.as_ref())
                ))
                .tone(
                    tones
                        .iter()
                        .position(|krate| *krate == symbol.krate)
                        .map_or(Tone::Muted, Tone::Series),
                )
                .tooltip(symbol.mangled.clone())
                .on_click(move |_, _, cx| {
                    let chosen = chosen.clone();
                    weak.update(cx, |view, cx| {
                        view.explorer.symbol = if view.explorer.symbol.as_ref() == Some(&chosen) {
                            None
                        } else {
                            Some(chosen)
                        };
                        cx.notify();
                    })
                    .ok();
                })
                .into_any_element();
                std::iter::once(row).chain(open.then(|| MemoryView::symbol_card(symbol)))
            })
            .collect();
        let hidden = count.saturating_sub(self.explorer.shown);
        let weak = cx.weak_entity();
        v_flex()
            .gap(Spacing::Small.px())
            .child(
                Label::new(if count == 0 {
                    "No symbols match.".to_string()
                } else {
                    format!(
                        "{count} symbol{} · {}",
                        if count == 1 { "" } else { "s" },
                        bytes_text(total)
                    )
                })
                .size(LabelSize::Small)
                .color(Color::Muted),
            )
            .child(v_flex().children(rows))
            .when(hidden > 0, |column| {
                column.child(
                    h_flex().child(
                        Button::new("memory-more", format!("Show {} more", hidden.min(MORE)))
                            .size(ButtonSize::Compact)
                            .on_click(move |_, _, cx| {
                                weak.update(cx, |view, cx| {
                                    view.explorer.shown += MORE;
                                    cx.notify();
                                })
                                .ok();
                            }),
                    ),
                )
            })
            .into_any_element()
    }
}
