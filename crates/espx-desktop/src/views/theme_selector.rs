use super::{PaletteLayer, Workspace};
use espx_desktop::fuzzy;
use espx_desktop::theme::{self, Appearance, Theme};
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{HighlightedLabel, Icon, IconName, IconSize, Picker, PickerDelegate};
use gpui::{
    actions, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, MouseButton, Subscription,
};
use std::sync::Arc;

actions!(espx, [SelectTheme]);

const WIDTH: f32 = 420.;

impl Workspace {
    pub(super) fn toggle_theme_selector(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self
            .command_palette
            .as_ref()
            .is_some_and(|layer| layer.palette.clone().downcast::<ThemeSelector>().is_ok());
        self.close_command_palette(window, cx);
        if open {
            return;
        }
        theme::reload(cx);
        let previous_focus = self.focus.clone();
        let selector = cx.new(|cx| ThemeSelector::new(previous_focus, window, cx));
        let dismissed = cx.subscribe_in(
            &selector,
            window,
            |workspace, _, _: &DismissEvent, window, cx| {
                workspace.close_command_palette(window, cx);
            },
        );
        selector.focus_handle(cx).focus(window, cx);
        self.popover = None;
        self.command_palette = Some(PaletteLayer {
            palette: selector.into(),
            _dismissed: dismissed,
        });
        cx.notify();
    }
}

pub struct ThemeSelector {
    picker: Entity<Picker<ThemeSelectorDelegate>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<DismissEvent> for ThemeSelector {}

impl Focusable for ThemeSelector {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.picker.focus_handle(cx)
    }
}

impl ThemeSelector {
    fn new(
        previous_focus: FocusHandle,
        window: &mut Window,
        cx: &mut Context<ThemeSelector>,
    ) -> ThemeSelector {
        let shown = cx.theme().clone();
        let delegate = ThemeSelectorDelegate {
            themes: theme::themes(shown.appearance, cx),
            appearance: shown.appearance,
            original: shown.name.clone(),
            matches: Vec::new(),
            selected: 0,
            previous_focus,
        };
        let picker = cx.new(|cx| Picker::new(delegate, window, cx));
        ThemeSelector {
            _subscriptions: vec![
                cx.subscribe(&picker, |_, _, _: &DismissEvent, cx| cx.emit(DismissEvent)),
                cx.on_release(|_, cx| theme::preview(None, cx)),
            ],
            picker,
        }
    }
}

impl Render for ThemeSelector {
    fn render(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<ThemeSelector>,
    ) -> impl IntoElement {
        let theme = cx.theme().clone();
        let colors = theme.colors();
        v_flex()
            .key_context("ThemeSelector")
            .w(px(WIDTH))
            .bg(colors.surface)
            .border_1()
            .border_color(colors.border)
            .rounded(px(10.))
            .shadow(theme.elevated_shadow())
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(self.picker.clone())
    }
}

pub struct ThemeSelectorDelegate {
    themes: Vec<Arc<Theme>>,
    appearance: Appearance,
    original: SharedString,
    matches: Vec<fuzzy::Match>,
    selected: usize,
    previous_focus: FocusHandle,
}

impl ThemeSelectorDelegate {
    fn theme(&self, index: usize) -> Option<(&Arc<Theme>, &fuzzy::Match)> {
        let found = self.matches.get(index)?;
        Some((self.themes.get(found.candidate)?, found))
    }
}

impl PickerDelegate for ThemeSelectorDelegate {
    type ListItem = Div;

    fn placeholder(&self) -> SharedString {
        format!("Select a {} theme", self.appearance.word()).into()
    }

    fn no_matches(&self) -> SharedString {
        "No matching themes".into()
    }

    fn match_count(&self) -> usize {
        self.matches.len()
    }

    fn selected_index(&self) -> usize {
        self.selected
    }

    fn set_selected_index(&mut self, index: usize) {
        self.selected = index;
    }

    fn update_matches(&mut self, query: &str) {
        self.matches = fuzzy::rank(query, self.themes.iter().map(|theme| theme.name.as_ref()));
        self.selected = if query.trim().is_empty() {
            self.matches
                .iter()
                .position(|found| {
                    self.themes
                        .get(found.candidate)
                        .is_some_and(|theme| theme.name == self.original)
                })
                .unwrap_or(0)
        } else {
            0
        };
    }

    fn selection_changed(&mut self, cx: &mut Context<Picker<Self>>) {
        let selected = self
            .theme(self.selected)
            .map(|(theme, _)| Arc::clone(theme));
        theme::preview(selected, cx);
    }

    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Picker<Self>>) {
        let Some((chosen, _)) = self.theme(self.selected) else {
            return;
        };
        let chosen = Arc::clone(chosen);
        theme::choose(&chosen, cx);
        self.previous_focus.focus(window, cx);
        cx.emit(DismissEvent);
    }

    fn render_match(
        &self,
        index: usize,
        _selected: bool,
        _window: &mut Window,
        _cx: &mut Context<Picker<Self>>,
    ) -> Option<Div> {
        let (theme, found) = self.theme(index)?;
        Some(
            h_flex()
                .flex_1()
                .min_w_0()
                .gap(Spacing::Large.px())
                .child(
                    HighlightedLabel::new(theme.name.clone(), found.positions.clone())
                        .grow()
                        .truncate(),
                )
                .when(theme.name == self.original, |row| {
                    row.child(
                        Icon::new(IconName::Check)
                            .size(IconSize::Small)
                            .color(Color::Muted),
                    )
                }),
        )
    }
}
