use super::MemoryView;
use crate::live::Now;
use crate::store::{Built, Firmware};
use crate::watcher::{Placement, Watch, Watcher, Watching};
use espx_core::footprint::SymbolUse;
use espx_core::peek::{self, Target, ValueKind};
use espx_desktop::fuzzy;
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{
    bytes_text, Button, ButtonSize, ButtonStyle, EmptyState, HexMark, HexView, IconButton,
    IconName, InputEvent, InputField, Label, LabelSize, List, ListItem, Page as PageLayout,
    Section, Select, Tag, TextInput, Tone, WatchRow,
};
use gpui::{Entity, Subscription};
use std::rc::Rc;
use std::sync::Arc;

const MATCHES: usize = 10;

pub struct Variables {
    search: Entity<TextInput>,
    ranked: Option<(String, String, Rc<[usize]>)>,
    _search: Subscription,
}

impl Variables {
    pub fn new(cx: &mut Context<MemoryView>) -> Variables {
        let search = cx.new(|cx| TextInput::new("Search statics", cx));
        let subscription = cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if let InputEvent::Changed(_) = event {
                cx.notify();
            }
        });
        Variables {
            search,
            ranked: None,
            _search: subscription,
        }
    }

    fn matches<'a>(&mut self, built: &'a Built, project: &str, query: &str) -> Vec<&'a SymbolUse> {
        let statics: Vec<&SymbolUse> = built.footprint.data_symbols().collect();
        let query = query.trim();
        if query.is_empty() {
            let own = project.replace('-', "_");
            let mut shown: Vec<&SymbolUse> = statics
                .iter()
                .copied()
                .filter(|symbol| symbol.krate.as_deref() == Some(own.as_str()))
                .collect();
            shown.sort_by_key(|symbol| symbol.address);
            if shown.is_empty() {
                shown = statics;
            }
            shown.truncate(MATCHES);
            return shown;
        }
        let sha256 = &built.footprint.sha256;
        let cached = self
            .ranked
            .as_ref()
            .filter(|(known, text, _)| known == sha256 && text == query)
            .map(|(_, _, ranked)| Rc::clone(ranked));
        let ranked = cached.unwrap_or_else(|| {
            let ranked: Rc<[usize]> =
                fuzzy::rank(query, statics.iter().map(|symbol| symbol.name.as_str()))
                    .into_iter()
                    .map(|found| found.candidate)
                    .collect();
            self.ranked = Some((sha256.clone(), query.to_string(), Rc::clone(&ranked)));
            ranked
        });
        ranked
            .iter()
            .take(MATCHES)
            .filter_map(|index| statics.get(*index).copied())
            .collect()
    }
}

fn detail(target: &Target) -> String {
    let mut parts = vec![format!("{:#010x}", target.address), bytes_text(target.size)];
    if let Some(section) = &target.section {
        parts.push(section.clone());
    }
    parts.join(" · ")
}

fn kind_select(watcher: &Entity<Watcher>, watch: &Watch) -> Select {
    let id = watch.id;
    ValueKind::ALL
        .into_iter()
        .filter(|kind| kind.fits(watch.target.size))
        .fold(
            Select::new(("memory-watch-kind", id), watch.kind.name()),
            |select, kind| {
                let watcher = watcher.downgrade();
                select.option(kind.name(), watch.kind == kind, move |_, cx| {
                    watcher
                        .update(cx, |watcher, cx| watcher.set_kind(id, kind, cx))
                        .ok();
                })
            },
        )
}

fn row(watcher: &Entity<Watcher>, watch: &Watch, index: usize, live: bool) -> WatchRow {
    let id = watch.id;
    let mut text = detail(&watch.target);
    match watch.placement {
        Placement::Missing => text.push_str(" · not in the new build"),
        Placement::Skipped => text.push_str(" · too much to read at once"),
        Placement::Read if watch.target.size > peek::MAX_VALUE => {
            text.push_str(" · the first 1 KB is read");
        }
        Placement::Read => {}
    }
    let value = watch.value().unwrap_or_else(|| "…".to_string());
    let points = watch.points();
    let span = (
        points.first().map_or(0., |(at, _)| *at),
        points.last().map_or(1., |(at, _)| *at),
    );
    let remove = {
        let watcher = watcher.downgrade();
        IconButton::new(("memory-unwatch", id), IconName::Close).on_click(move |_, _, cx| {
            watcher
                .update(cx, |watcher, cx| watcher.remove(id, cx))
                .ok();
        })
    };
    let expanded = watch.expanded.then(|| match &watch.context {
        Some((base, bytes)) => {
            let start = usize::try_from(watch.target.address - base).unwrap_or(0);
            let length = usize::try_from(watch.target.size.min(peek::MAX_VALUE)).unwrap_or(0);
            HexView::new(("memory-watch-hex", id), *base, Rc::from(bytes.as_slice()))
                .marks([HexMark::new(
                    start..start + length,
                    watch.target.label(),
                    Tone::Series(index),
                )])
                .changed(watch.context_changed.iter().copied())
                .height(px(124.))
                .into_any_element()
        }
        None => Label::new("Reading the bytes around it…")
            .size(LabelSize::Small)
            .color(Color::Muted)
            .into_any_element(),
    });
    let toggle = {
        let watcher = watcher.downgrade();
        move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            watcher
                .update(cx, |watcher, cx| watcher.toggle(id, cx))
                .ok();
        }
    };
    WatchRow::new(("memory-watch", id), watch.target.label(), text)
        .krate(watch.target.krate.clone().map(SharedString::from))
        .value(value, watch.changed && live)
        .stale(!live || watch.placement != Placement::Read)
        .history(points, Tone::Series(index), span)
        .control(kind_select(watcher, watch).min_width(px(88.)))
        .control(remove)
        .on_click(toggle)
        .expanded(expanded)
}

impl MemoryView {
    pub(super) fn variables_tab(&mut self, cx: &mut Context<MemoryView>) -> AnyElement {
        let watcher = match self.live_gate(cx) {
            Ok(watcher) => watcher,
            Err(blocked) => return blocked,
        };
        let store = self.store.read(cx);
        let Some(opened) = self.project.and_then(|id| store.project(id)) else {
            return PageLayout::new()
                .child(EmptyState::new(
                    IconName::Memory,
                    "No project open",
                    "Open the board's project to watch its statics: their names and addresses come from its release build.",
                ))
                .into_any_element();
        };
        let project = opened.id;
        let name = opened.project.name.clone();
        let built = match store.firmware(project) {
            Some(Firmware::NotBuilt) => {
                return PageLayout::new()
                    .child(
                        v_flex()
                            .items_center()
                            .gap(Spacing::Large.px())
                            .child(EmptyState::new(
                                IconName::Wrench,
                                "Not built yet",
                                "Build the project once: the statics to watch come from its release build.",
                            ))
                            .child(
                                Button::new("memory-variables-build", "Build")
                                    .icon(IconName::Wrench)
                                    .style(ButtonStyle::Filled)
                                    .on_click(super::super::on_store(
                                        &self.store,
                                        move |store, cx| {
                                            store.start(project, crate::session::Mode::Build, cx);
                                        },
                                    )),
                            ),
                    )
                    .into_any_element();
            }
            Some(firmware) => firmware.built().cloned(),
            None => None,
        };
        let status = self.live_status(&watcher, cx);
        let state = watcher.read(cx);
        let live = state.state == Watching::Live;
        let waits = state.waits_for_flash().then(|| {
            Label::new("The project was built again. The watched addresses switch to the new build once it is flashed to the board.")
                .size(LabelSize::Small)
                .color(Color::Muted)
        });
        let rows: Vec<WatchRow> = state
            .watches
            .iter()
            .enumerate()
            .map(|(index, watch)| row(&watcher, watch, index, live))
            .collect();
        let watching = if rows.is_empty() {
            Label::new("Nothing watched yet. Search for a static below and Watch it.")
                .size(LabelSize::Small)
                .color(Color::Muted)
                .into_any_element()
        } else {
            List::new().children(rows).into_any_element()
        };
        let search = self.search_section(&watcher, built.as_ref(), &name, cx);
        PageLayout::new()
            .child(
                v_flex()
                    .gap(Spacing::XLarge.px())
                    .child(status)
                    .children(waits)
                    .child(
                        v_flex()
                            .gap(Spacing::Medium.px())
                            .child(Section::new("Watching").description(
                                "Each value is read from the board as it runs. Click a row to see the bytes around it.",
                            ))
                            .child(watching),
                    )
                    .child(search),
            )
            .into_any_element()
    }

    fn search_section(
        &mut self,
        watcher: &Entity<Watcher>,
        built: Option<&Arc<Built>>,
        project: &str,
        cx: &mut Context<MemoryView>,
    ) -> Div {
        let Some(built) = built else {
            return v_flex().child(
                Label::new("Reading the firmware…")
                    .size(LabelSize::Small)
                    .color(Color::Muted),
            );
        };
        let query = self.variables.search.read(cx).text().to_string();
        let found = self.variables.matches(built, project, &query);
        let state = watcher.read(cx);
        let items = found.into_iter().enumerate().map(|(index, symbol)| {
            let target = Target::of(symbol);
            let already = state.watching(&target);
            let weak = watcher.downgrade();
            let button = Button::new(
                ("memory-watch-add", index),
                if already { "Watching" } else { "Watch" },
            )
            .icon(if already {
                IconName::Check
            } else {
                IconName::Plus
            })
            .size(ButtonSize::Compact)
            .disabled(already)
            .on_click(move |_, _, cx| {
                let target = target.clone();
                weak.update(cx, |watcher, cx| watcher.add(target, cx)).ok();
            });
            ListItem::new(("memory-static", index), symbol.name.clone())
                .single_line()
                .description(detail(&Target::of(symbol)))
                .when_some(symbol.krate.clone(), |item, krate| {
                    item.title_suffix(Tag::neutral(krate))
                })
                .end_slot(button)
        });
        let items: Vec<ListItem> = items.collect();
        let list = if items.is_empty() {
            Label::new("No static matches.")
                .size(LabelSize::Small)
                .color(Color::Muted)
                .into_any_element()
        } else {
            List::new().children(items).into_any_element()
        };
        v_flex()
            .gap(Spacing::Medium.px())
            .child(Section::new(format!("Statics of {project}")).description(format!(
                "From the release build of {}. Their addresses come from that build, so the board should run it.",
                Now::system().time_of(built.modified)
            )))
            .child(InputField::new(&self.variables.search).icon(IconName::Search))
            .child(list)
    }
}
