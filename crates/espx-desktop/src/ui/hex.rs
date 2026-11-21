use super::usage::Tone;
use super::{prelude::*, Label, LabelSize, Tooltip};
use gpui::{uniform_list, Entity, MouseButton, Pixels};
use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;

pub const ROW: usize = 16;

#[derive(Clone, Debug, PartialEq)]
pub struct HexMark {
    pub range: Range<usize>,
    pub label: SharedString,
    pub tone: Tone,
}

impl HexMark {
    pub fn new(range: Range<usize>, label: impl Into<SharedString>, tone: Tone) -> HexMark {
        HexMark {
            range,
            label: label.into(),
            tone,
        }
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
struct Selection {
    anchor: Option<usize>,
    cursor: Option<usize>,
}

impl Selection {
    fn range(self) -> Option<Range<usize>> {
        let (anchor, cursor) = (self.anchor?, self.cursor?);
        Some(anchor.min(cursor)..anchor.max(cursor) + 1)
    }
}

pub fn decode(bytes: &[u8]) -> Vec<(&'static str, String)> {
    let mut rows = Vec::new();
    let take = |count: usize| bytes.get(..count);
    if let Some(&[byte]) = take(1) {
        rows.push(("u8", byte.to_string()));
        rows.push(("i8", i8::from_le_bytes([byte]).to_string()));
    }
    if let Some(&[a, b]) = take(2) {
        rows.push(("u16", u16::from_le_bytes([a, b]).to_string()));
        rows.push(("i16", i16::from_le_bytes([a, b]).to_string()));
    }
    if let Some(&[a, b, c, d]) = take(4) {
        rows.push(("u32", u32::from_le_bytes([a, b, c, d]).to_string()));
        rows.push(("i32", i32::from_le_bytes([a, b, c, d]).to_string()));
        rows.push(("f32", f32::from_le_bytes([a, b, c, d]).to_string()));
        rows.push(("hex", format!("{:#010x}", u32::from_le_bytes([a, b, c, d]))));
    }
    if let Some(&[a, b, c, d, e, f, g, h]) = take(8) {
        rows.push((
            "u64",
            u64::from_le_bytes([a, b, c, d, e, f, g, h]).to_string(),
        ));
        rows.push((
            "f64",
            f64::from_le_bytes([a, b, c, d, e, f, g, h]).to_string(),
        ));
    }
    if !bytes.is_empty() {
        rows.push(("ascii", ascii(&bytes[..bytes.len().min(32)])));
    }
    rows
}

pub fn ascii(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|byte| {
            if byte.is_ascii_graphic() || *byte == b' ' {
                char::from(*byte)
            } else {
                '.'
            }
        })
        .collect()
}

struct Shown {
    base: u64,
    bytes: Rc<[u8]>,
    marks: Vec<HexMark>,
    changed: HashSet<usize>,
    selection: Option<Range<usize>>,
    state: Entity<Selection>,
}

impl Shown {
    fn mark(&self, offset: usize) -> Option<&HexMark> {
        self.marks.iter().find(|mark| mark.range.contains(&offset))
    }

    fn cell(&self, offset: usize, cx: &App) -> AnyElement {
        let colors = cx.theme().colors();
        let Some(byte) = self.bytes.get(offset).copied() else {
            return div().w(px(HexView::CELL)).into_any_element();
        };
        let selected = self
            .selection
            .as_ref()
            .is_some_and(|range| range.contains(&offset));
        let changed = self.changed.contains(&offset);
        let mark = self.mark(offset);
        let background = if selected {
            Some(colors.accent_background)
        } else if changed {
            Some(cx.theme().status().warning_background)
        } else {
            mark.map(|mark| mark.tone.color(cx).opacity(0.2))
        };
        let state = self.state.clone();
        div()
            .id(("byte", offset))
            .w(px(HexView::CELL))
            .flex()
            .justify_center()
            .rounded(px(2.))
            .when_some(background, Styled::bg)
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                let extend = event.modifiers.shift;
                state.update(cx, |selection, cx| {
                    if extend && selection.anchor.is_some() {
                        selection.cursor = Some(offset);
                    } else {
                        *selection = Selection {
                            anchor: Some(offset),
                            cursor: Some(offset),
                        };
                    }
                    cx.notify();
                });
            })
            .when_some(mark, |cell, mark| {
                cell.tooltip(Tooltip::text(mark.label.clone()))
            })
            .child(
                Label::new(format!("{byte:02x}"))
                    .mono()
                    .size(LabelSize::XSmall)
                    .color(if changed {
                        Color::Warning
                    } else if byte == 0 {
                        Color::Placeholder
                    } else {
                        Color::Default
                    }),
            )
            .into_any_element()
    }

    fn row(&self, row: usize, cx: &App) -> AnyElement {
        let start = row * ROW;
        let end = (start + ROW).min(self.bytes.len());
        let address = self.base + u64::try_from(start).unwrap_or(u64::MAX);
        h_flex()
            .id(("row", row))
            .h(px(HexView::ROW_HEIGHT))
            .gap(Spacing::XXSmall.px())
            .child(
                div().w(px(84.)).flex_none().child(
                    Label::new(format!("{address:08x}"))
                        .mono()
                        .size(LabelSize::XSmall)
                        .color(Color::Placeholder),
                ),
            )
            .children((start..start + 8).map(|offset| self.cell(offset, cx)))
            .child(div().w(Spacing::Medium.px()))
            .children((start + 8..start + ROW).map(|offset| self.cell(offset, cx)))
            .child(
                div().ml(Spacing::Large.px()).child(
                    Label::new(ascii(self.bytes.get(start..end).unwrap_or_default()))
                        .mono()
                        .size(LabelSize::XSmall)
                        .color(Color::Muted),
                ),
            )
            .into_any_element()
    }
}

#[derive(IntoElement)]
pub struct HexView {
    id: ElementId,
    base: u64,
    bytes: Rc<[u8]>,
    marks: Vec<HexMark>,
    changed: HashSet<usize>,
    height: Pixels,
    footer: bool,
}

impl HexView {
    const CELL: f32 = 20.;
    const ROW_HEIGHT: f32 = 20.;

    pub fn new(id: impl Into<ElementId>, base: u64, bytes: Rc<[u8]>) -> HexView {
        HexView {
            id: id.into(),
            base,
            bytes,
            marks: Vec::new(),
            changed: HashSet::new(),
            height: px(240.),
            footer: true,
        }
    }

    #[must_use]
    pub fn marks(mut self, marks: impl IntoIterator<Item = HexMark>) -> HexView {
        self.marks.extend(marks);
        self
    }

    #[must_use]
    pub fn changed(mut self, offsets: impl IntoIterator<Item = usize>) -> HexView {
        self.changed.extend(offsets);
        self
    }

    #[must_use]
    pub fn height(mut self, height: Pixels) -> HexView {
        self.height = height;
        self
    }

    #[must_use]
    pub fn footer(mut self, shown: bool) -> HexView {
        self.footer = shown;
        self
    }
}

fn footer(shown: &Shown, cx: &App) -> Div {
    let colors = cx.theme().colors();
    let content = match shown.selection.clone() {
        Some(range) => {
            let start = range.start;
            let bytes = shown.bytes.get(range.clone()).unwrap_or_default();
            let address = shown.base + u64::try_from(start).unwrap_or(u64::MAX);
            let fields = decode(bytes);
            h_flex()
                .flex_wrap()
                .gap_x(Spacing::Large.px())
                .gap_y(Spacing::XSmall.px())
                .child(
                    Label::new(format!(
                        "{address:#010x} · {} byte{}",
                        bytes.len(),
                        if bytes.len() == 1 { "" } else { "s" }
                    ))
                    .mono()
                    .size(LabelSize::XSmall)
                    .color(Color::Muted),
                )
                .children(fields.into_iter().map(|(name, value)| {
                    h_flex()
                        .gap(Spacing::XSmall.px())
                        .child(
                            Label::new(name)
                                .size(LabelSize::XSmall)
                                .color(Color::Placeholder),
                        )
                        .child(Label::new(value).mono().size(LabelSize::XSmall))
                }))
        }
        None => h_flex().child(
            Label::new("Click a byte to decode it; Shift-click to select a range.")
                .size(LabelSize::XSmall)
                .color(Color::Placeholder),
        ),
    };
    div()
        .px(Spacing::Medium.px())
        .py(Spacing::Small.px())
        .border_t_1()
        .border_color(colors.border)
        .bg(colors.surface_subtle)
        .child(content)
}

impl RenderOnce for HexView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| Selection::default());
        let selection = state
            .read(cx)
            .range()
            .filter(|range| range.end <= self.bytes.len());
        let rows = self.bytes.len().div_ceil(ROW);
        let shown = Rc::new(Shown {
            base: self.base,
            bytes: self.bytes,
            marks: self.marks,
            changed: self.changed,
            selection,
            state,
        });
        let listed = Rc::clone(&shown);
        let colors = cx.theme().colors();
        v_flex()
            .w_full()
            .min_w_0()
            .border_1()
            .border_color(colors.border)
            .rounded(px(6.))
            .overflow_hidden()
            .child(
                uniform_list(self.id.clone(), rows, move |range, _, cx| {
                    range.map(|row| listed.row(row, cx)).collect::<Vec<_>>()
                })
                .h(self.height)
                .px(Spacing::Medium.px())
                .py(Spacing::XSmall.px()),
            )
            .when(self.footer, |view| view.child(footer(&shown, cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::{ascii, decode, Selection};

    #[test]
    fn a_selection_decodes_little_endian() {
        let rows = decode(&[0x32, 0x54, 0xcd, 0xab, 0, 0, 0x80, 0x3f]);
        let find = |name: &str| {
            rows.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, v)| v.clone())
        };
        assert_eq!(find("u8").as_deref(), Some("50"));
        assert_eq!(find("u16").as_deref(), Some("21554"));
        assert_eq!(find("hex").as_deref(), Some("0xabcd5432"));
        assert_eq!(find("ascii").as_deref(), Some("2T.....?"));
        assert_eq!(decode(&[0, 0, 0x80, 0x3f])[6], ("f32", "1".to_string()));
        assert!(decode(&[]).is_empty());
        assert_eq!(ascii(b"memtest\0"), "memtest.");
    }

    #[test]
    fn a_selection_runs_either_way() {
        let forward = Selection {
            anchor: Some(4),
            cursor: Some(7),
        };
        assert_eq!(forward.range(), Some(4..8));
        let backward = Selection {
            anchor: Some(7),
            cursor: Some(4),
        };
        assert_eq!(backward.range(), Some(4..8));
        assert_eq!(Selection::default().range(), None);
    }
}
