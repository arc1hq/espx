use super::{
    prelude::*, rems_from_px, Button, ButtonSize, ButtonStyle, Icon, IconButton, IconName,
    IconSize, Label, LabelSize,
};
use gpui::{
    actions, Action, FocusHandle, KeyBinding, MouseButton, Pixels, Subscription, Task, WeakEntity,
};
use std::collections::HashMap;
use std::future::Future;
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};

actions!(
    toast,
    [FocusToasts, CloseToast, NextControl, PreviousControl]
);

const CONTEXT: &str = "Toast";
const DEFAULT_LIMIT: usize = 3;
const MINIMUM_RESUME: Duration = Duration::from_millis(800);
const PILE_STEP: f32 = 6.;
const PILE_INSET: f32 = 10.;
const RADIUS: Pixels = px(8.);
const LINE: f32 = 20.;

pub const TOAST_WIDTH: Pixels = px(360.);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("f6", FocusToasts, None),
        KeyBinding::new("escape", CloseToast, Some(CONTEXT)),
        KeyBinding::new("tab", NextControl, Some(CONTEXT)),
        KeyBinding::new("shift-tab", PreviousControl, Some(CONTEXT)),
    ]);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ToastId(usize);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Expiry {
    #[default]
    Auto,
    Timed,
    After(Duration),
    Never,
}

pub struct ToastAction {
    label: SharedString,
    action: Box<dyn Action>,
}

impl ToastAction {
    pub fn new(label: impl Into<SharedString>, action: impl Action) -> ToastAction {
        ToastAction {
            label: label.into(),
            action: Box::new(action),
        }
    }
}

impl Clone for ToastAction {
    fn clone(&self) -> ToastAction {
        ToastAction {
            label: self.label.clone(),
            action: self.action.boxed_clone(),
        }
    }
}

type CloseHandler = Rc<dyn Fn(&mut Window, &mut App) + 'static>;

#[derive(Clone)]
struct Controls {
    actions: Vec<FocusHandle>,
    close: FocusHandle,
}

impl Controls {
    fn new(actions: usize, cx: &App) -> Controls {
        Controls {
            actions: (0..actions)
                .map(|_| cx.focus_handle().tab_stop(true))
                .collect(),
            close: cx.focus_handle().tab_stop(true),
        }
    }

    fn first(&self) -> &FocusHandle {
        self.actions.first().unwrap_or(&self.close)
    }

    fn is_focused(&self, window: &Window) -> bool {
        self.actions
            .iter()
            .chain([&self.close])
            .any(|handle| handle.is_focused(window))
    }
}

#[derive(Clone, IntoElement)]
pub struct Toast {
    id: ElementId,
    title: SharedString,
    description: Option<SharedString>,
    severity: Severity,
    icon: Option<IconName>,
    loading: bool,
    actions: Vec<ToastAction>,
    expiry: Expiry,
    on_close: Option<CloseHandler>,
    controls: Option<Controls>,
}

impl Toast {
    pub fn new(title: impl Into<SharedString>) -> Toast {
        let title = title.into();
        Toast {
            id: ElementId::Name(title.clone()),
            title,
            description: None,
            severity: Severity::Info,
            icon: None,
            loading: false,
            actions: Vec::new(),
            expiry: Expiry::Auto,
            on_close: None,
            controls: None,
        }
    }

    #[must_use]
    pub fn id(mut self, id: impl Into<ElementId>) -> Toast {
        self.id = id.into();
        self
    }

    #[must_use]
    pub fn description(mut self, description: impl Into<SharedString>) -> Toast {
        self.description = Some(description.into());
        self
    }

    #[must_use]
    pub fn severity(mut self, severity: Severity) -> Toast {
        self.severity = severity;
        self
    }

    #[must_use]
    pub fn icon(mut self, icon: IconName) -> Toast {
        self.icon = Some(icon);
        self
    }

    #[must_use]
    pub fn loading(mut self) -> Toast {
        self.loading = true;
        self
    }

    #[must_use]
    pub fn action(mut self, action: ToastAction) -> Toast {
        self.actions.push(action);
        self
    }

    #[must_use]
    pub fn expiry(mut self, expiry: Expiry) -> Toast {
        self.expiry = expiry;
        self
    }

    #[must_use]
    pub fn on_close(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Toast {
        self.on_close = Some(Rc::new(handler));
        self
    }

    fn lifetime(&self, default: Duration) -> Option<Duration> {
        match self.expiry {
            Expiry::Auto
                if self.loading || self.severity == Severity::Error || !self.actions.is_empty() =>
            {
                None
            }
            Expiry::Auto | Expiry::Timed => Some(default),
            Expiry::After(lifetime) => Some(lifetime),
            Expiry::Never => None,
        }
    }

    fn leading(&self) -> Icon {
        if self.loading {
            return Icon::new(IconName::Loader)
                .spinning()
                .size(IconSize::Medium)
                .color(Color::Muted);
        }
        Icon::new(self.icon.unwrap_or(self.severity.icon()))
            .size(IconSize::Medium)
            .color(self.severity.color())
    }
}

impl RenderOnce for Toast {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme().clone();
        let colors = theme.colors();
        let leading = self.leading();
        let (action_focus, close_focus) = match self.controls {
            Some(controls) => (controls.actions, Some(controls.close)),
            None => (Vec::new(), None),
        };
        let close = self.on_close;
        let buttons: Vec<Button> = self
            .actions
            .into_iter()
            .enumerate()
            .map(|(index, entry)| {
                let close = close.clone();
                let action = entry.action;
                Button::new(("toast-action", index), entry.label)
                    .size(ButtonSize::Default)
                    .style(if index == 0 {
                        ButtonStyle::Outlined
                    } else {
                        ButtonStyle::Subtle
                    })
                    .when_some(action_focus.get(index), Button::track_focus)
                    .on_click(move |_, window, cx| {
                        window.dispatch_action(action.boxed_clone(), cx);
                        if let Some(close) = &close {
                            close(window, cx);
                        }
                    })
            })
            .collect();
        h_flex()
            .id(self.id)
            .key_context(CONTEXT)
            .when_some(close.clone(), |toast, close| {
                toast.on_action(move |_: &CloseToast, window, cx| close(window, cx))
            })
            .w_full()
            .items_start()
            .gap(Spacing::Medium.px())
            .pl(Spacing::Large.px())
            .pr(Spacing::Small.px())
            .py(Spacing::Medium.px())
            .line_height(rems_from_px(LINE))
            .bg(colors.surface)
            .border_1()
            .border_color(colors.border)
            .rounded(RADIUS)
            .shadow(theme.elevated_shadow())
            .child(line_slot().child(leading))
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(px(2.))
                    .child(
                        Label::new(self.title)
                            .size(LabelSize::Small)
                            .weight(FontWeight::MEDIUM),
                    )
                    .children(self.description.map(|description| {
                        Label::new(description)
                            .size(LabelSize::Small)
                            .color(Color::Muted)
                    }))
                    .when(!buttons.is_empty(), |text| {
                        text.child(
                            h_flex()
                                .mt(Spacing::Medium.px())
                                .mb(Spacing::XXSmall.px())
                                .gap(Spacing::Small.px())
                                .children(buttons),
                        )
                    }),
            )
            .children(close.map(|close| {
                line_slot().child(
                    IconButton::new("toast-close", IconName::Close)
                        .when_some(close_focus.as_ref(), IconButton::track_focus)
                        .on_click(move |_, window, cx| close(window, cx)),
                )
            }))
    }
}

fn line_slot() -> Div {
    h_flex().flex_none().h(rems_from_px(LINE))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Countdown {
    remaining: Duration,
    since: Option<Instant>,
}

impl Countdown {
    fn new(lifetime: Duration) -> Countdown {
        Countdown {
            remaining: lifetime,
            since: None,
        }
    }

    fn running(&self) -> bool {
        self.since.is_some()
    }

    fn start(&mut self, now: Instant) -> Duration {
        self.since = Some(now);
        self.remaining
    }

    fn pause(&mut self, now: Instant) {
        if let Some(since) = self.since.take() {
            self.remaining = self
                .remaining
                .saturating_sub(now.saturating_duration_since(since))
                .max(MINIMUM_RESUME);
        }
    }
}

fn shown(len: usize, limit: usize) -> Range<usize> {
    len.saturating_sub(limit)..len
}

struct Entry {
    id: ToastId,
    toast: Toast,
    countdown: Option<Countdown>,
    expiry: Option<Task<gpui::Result<()>>>,
    controls: Controls,
}

pub struct ToastManager {
    entries: Vec<Entry>,
    next: usize,
    limit: usize,
    hovered: bool,
    focused: bool,
    active: bool,
    focus: FocusHandle,
    restore: Option<FocusHandle>,
    pending: HashMap<ToastId, Task<gpui::Result<()>>>,
    _subscriptions: Vec<Subscription>,
}

impl ToastManager {
    pub fn new(window: &mut Window, cx: &mut Context<ToastManager>) -> ToastManager {
        let focus = cx.focus_handle();
        let subscriptions = vec![
            cx.on_focus_in(&focus, window, |manager, _, cx| {
                manager.set_focused(true, cx);
            }),
            cx.on_focus_out(&focus, window, |manager, _, window, cx| {
                if window.is_window_active() {
                    let restore = manager.restore.take();
                    if let (None, Some(restore)) = (window.focused(cx), restore) {
                        restore.focus(window, cx);
                    }
                }
                manager.set_focused(false, cx);
            }),
            cx.observe_window_activation(window, |manager, window, cx| {
                manager.active = window.is_window_active();
                manager.schedule(cx);
            }),
        ];
        ToastManager {
            entries: Vec::new(),
            next: 0,
            limit: DEFAULT_LIMIT,
            hovered: false,
            focused: false,
            active: window.is_window_active(),
            focus,
            restore: None,
            pending: HashMap::new(),
            _subscriptions: subscriptions,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn contains(&self, id: ToastId) -> bool {
        self.entries.iter().any(|entry| entry.id == id)
    }

    pub fn set_limit(&mut self, limit: usize, cx: &mut Context<ToastManager>) {
        self.limit = limit.max(1);
        self.schedule(cx);
        cx.notify();
    }

    pub fn add(&mut self, toast: Toast, cx: &mut Context<ToastManager>) -> ToastId {
        let id = ToastId(self.next);
        self.next += 1;
        let lifetime = toast.lifetime(cx.settings().notifications.duration.lifetime());
        let controls = Controls::new(toast.actions.len(), cx);
        self.entries.push(Entry {
            id,
            toast,
            countdown: lifetime.map(Countdown::new),
            expiry: None,
            controls,
        });
        self.schedule(cx);
        cx.notify();
        id
    }

    pub fn update(&mut self, id: ToastId, toast: Toast, cx: &mut Context<ToastManager>) -> bool {
        let default = cx.settings().notifications.duration.lifetime();
        let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) else {
            return false;
        };
        if entry.controls.actions.len() != toast.actions.len() {
            entry.controls.actions = Controls::new(toast.actions.len(), cx).actions;
        }
        entry.countdown = toast.lifetime(default).map(Countdown::new);
        entry.expiry = None;
        entry.toast = toast;
        self.schedule(cx);
        cx.notify();
        true
    }

    pub fn close(&mut self, id: ToastId, cx: &mut Context<ToastManager>) {
        let before = self.entries.len();
        self.entries.retain(|entry| entry.id != id);
        if self.entries.len() == before {
            return;
        }
        if self.entries.is_empty() {
            self.hovered = false;
        }
        self.schedule(cx);
        cx.notify();
    }

    pub fn promise<T: 'static>(
        &mut self,
        loading: Toast,
        work: impl Future<Output = T> + 'static,
        settle: impl FnOnce(T) -> Toast + 'static,
        cx: &mut Context<ToastManager>,
    ) -> ToastId {
        let id = self.add(loading.loading(), cx);
        let task = cx.spawn(async move |this, cx| {
            let value = work.await;
            this.update(cx, |manager, cx| {
                manager.pending.remove(&id);
                manager.update(id, settle(value), cx);
            })
        });
        self.pending.insert(id, task);
        id
    }

    pub fn toggle_focus(&mut self, window: &mut Window, cx: &mut Context<ToastManager>) {
        if self.focus.contains_focused(window, cx) {
            match self.restore.take() {
                Some(restore) => restore.focus(window, cx),
                None => window.blur(cx),
            }
            return;
        }
        let Some(front) = self.entries.last() else {
            return;
        };
        self.restore = window.focused(cx);
        front.controls.first().focus(window, cx);
    }

    fn step_focus(&mut self, forward: bool, window: &mut Window, cx: &mut Context<ToastManager>) {
        let controls: Vec<&FocusHandle> = self.entries[shown(self.entries.len(), self.limit)]
            .iter()
            .flat_map(|entry| entry.controls.actions.iter().chain([&entry.controls.close]))
            .collect();
        let count = controls.len();
        if count == 0 {
            return;
        }
        let next = match controls.iter().position(|handle| handle.is_focused(window)) {
            Some(index) if forward => (index + 1) % count,
            Some(index) => (index + count - 1) % count,
            None if forward => 0,
            None => count - 1,
        };
        controls[next].focus(window, cx);
    }

    fn dismiss(&mut self, id: ToastId, window: &mut Window, cx: &mut Context<ToastManager>) {
        let focused = self
            .entries
            .iter()
            .any(|entry| entry.id == id && entry.controls.is_focused(window));
        if focused {
            let next = self.entries[shown(self.entries.len(), self.limit)]
                .iter()
                .rev()
                .find(|entry| entry.id != id)
                .map(|entry| entry.controls.first().clone());
            match next.or_else(|| self.restore.take()) {
                Some(handle) => handle.focus(window, cx),
                None => window.blur(cx),
            }
        }
        self.close(id, cx);
    }

    fn set_focused(&mut self, focused: bool, cx: &mut Context<ToastManager>) {
        if self.focused != focused {
            self.focused = focused;
            self.schedule(cx);
            cx.notify();
        }
    }

    fn set_hovered(&mut self, hovered: bool, cx: &mut Context<ToastManager>) {
        if self.hovered != hovered {
            self.hovered = hovered;
            self.schedule(cx);
            cx.notify();
        }
    }

    fn schedule(&mut self, cx: &mut Context<ToastManager>) {
        let running = self.active && !self.hovered && !self.focused;
        let shown = shown(self.entries.len(), self.limit);
        let now = Instant::now();
        for (index, entry) in self.entries.iter_mut().enumerate() {
            let Some(countdown) = entry.countdown.as_mut() else {
                continue;
            };
            if running && shown.contains(&index) {
                if !countdown.running() {
                    let wait = countdown.start(now);
                    let id = entry.id;
                    entry.expiry = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(wait).await;
                        this.update(cx, |manager, cx| manager.close(id, cx))
                    }));
                }
            } else if countdown.running() {
                countdown.pause(now);
                entry.expiry = None;
            }
        }
    }

    fn dressed(entry: &Entry, manager: &WeakEntity<ToastManager>) -> Toast {
        let id = entry.id;
        let manager = manager.clone();
        let mut toast = entry
            .toast
            .clone()
            .id(("toast", id.0))
            .on_close(move |window, cx| {
                manager
                    .update(cx, |manager, cx| manager.dismiss(id, window, cx))
                    .ok();
            });
        toast.controls = Some(entry.controls.clone());
        toast
    }
}

fn pile_edge(depth: usize, cx: &App) -> Div {
    let theme = cx.theme();
    let colors = theme.colors();
    let step = px(PILE_STEP * depth as f32);
    let inset = px(PILE_INSET * depth as f32);
    div()
        .absolute()
        .top(-step)
        .bottom(step)
        .left(inset)
        .right(inset)
        .rounded(RADIUS)
        .border_1()
        .border_color(colors.border)
        .bg(colors.surface_subtle)
        .shadow(theme.elevated_shadow())
}

impl Render for ToastManager {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<ToastManager>) -> impl IntoElement {
        let shown = shown(self.entries.len(), self.limit);
        let hidden = shown.start;
        let expanded = self.hovered || self.focused;
        let manager = cx.entity().downgrade();
        let mut toasts: Vec<Toast> = self.entries[shown]
            .iter()
            .map(|entry| ToastManager::dressed(entry, &manager))
            .collect();
        let behind = toasts.len().saturating_sub(1);
        v_flex()
            .id("toasts")
            .track_focus(&self.focus)
            .w(TOAST_WIDTH)
            .max_w_full()
            .when(!toasts.is_empty(), InteractiveElement::occlude)
            .on_action(cx.listener(|manager, _: &NextControl, window, cx| {
                manager.step_focus(true, window, cx);
            }))
            .on_action(cx.listener(|manager, _: &PreviousControl, window, cx| {
                manager.step_focus(false, window, cx);
            }))
            .on_hover(cx.listener(|manager, hovered: &bool, _, cx| {
                manager.set_hovered(*hovered, cx);
            }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .map(|stack| {
                if expanded {
                    stack
                        .gap(Spacing::Small.px())
                        .when(hidden > 0, |stack| {
                            stack.child(
                                h_flex().justify_end().px(Spacing::XSmall.px()).child(
                                    Label::new(format!("{hidden} more"))
                                        .size(LabelSize::XSmall)
                                        .color(Color::Muted),
                                ),
                            )
                        })
                        .children(toasts)
                } else {
                    let front = toasts.pop();
                    stack.child(
                        div()
                            .relative()
                            .children((1..=behind).rev().map(|depth| pile_edge(depth, cx)))
                            .children(front),
                    )
                }
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    actions!(test, [Retry]);

    const DEFAULT: Duration = Duration::from_millis(3200);

    #[test]
    fn plain_toasts_take_the_default_duration() {
        assert_eq!(Toast::new("Plugged in").lifetime(DEFAULT), Some(DEFAULT));
        assert_eq!(
            Toast::new("Erased")
                .severity(Severity::Success)
                .lifetime(DEFAULT),
            Some(DEFAULT)
        );
        assert_eq!(
            Toast::new("Careful")
                .severity(Severity::Warning)
                .lifetime(DEFAULT),
            Some(DEFAULT)
        );
    }

    #[test]
    fn errors_actions_and_loading_stay_until_dismissed() {
        assert_eq!(
            Toast::new("Failed")
                .severity(Severity::Error)
                .lifetime(DEFAULT),
            None
        );
        assert_eq!(
            Toast::new("Failed")
                .action(ToastAction::new("Retry", Retry))
                .lifetime(DEFAULT),
            None
        );
        assert_eq!(Toast::new("Erasing").loading().lifetime(DEFAULT), None);
    }

    #[test]
    fn an_explicit_expiry_wins() {
        let timed = Toast::new("Plugged in")
            .action(ToastAction::new("Open", Retry))
            .expiry(Expiry::Timed);
        assert_eq!(timed.lifetime(DEFAULT), Some(DEFAULT));
        let after = Toast::new("Failed")
            .severity(Severity::Error)
            .expiry(Expiry::After(Duration::from_secs(9)));
        assert_eq!(after.lifetime(DEFAULT), Some(Duration::from_secs(9)));
        assert_eq!(
            Toast::new("Note").expiry(Expiry::Never).lifetime(DEFAULT),
            None
        );
    }

    #[test]
    fn a_paused_countdown_keeps_what_is_left() {
        let start = Instant::now();
        let mut countdown = Countdown::new(Duration::from_millis(3000));
        assert_eq!(countdown.start(start), Duration::from_millis(3000));
        assert!(countdown.running());
        countdown.pause(start + Duration::from_millis(1200));
        assert!(!countdown.running());
        assert_eq!(countdown.remaining, Duration::from_millis(1800));
        let resumed = start + Duration::from_secs(60);
        assert_eq!(countdown.start(resumed), Duration::from_millis(1800));
    }

    #[test]
    fn a_countdown_resumes_with_at_least_the_minimum() {
        let start = Instant::now();
        let mut countdown = Countdown::new(Duration::from_millis(1000));
        countdown.start(start);
        countdown.pause(start + Duration::from_millis(990));
        assert_eq!(countdown.remaining, MINIMUM_RESUME);
        countdown.pause(start + Duration::from_secs(5));
        assert_eq!(countdown.remaining, MINIMUM_RESUME);
    }

    #[test]
    fn only_the_newest_toasts_within_the_limit_are_shown() {
        assert_eq!(shown(0, 3), 0..0);
        assert_eq!(shown(2, 3), 0..2);
        assert_eq!(shown(5, 3), 2..5);
    }

    #[test]
    fn a_toast_action_clones_its_action() {
        let action = ToastAction::new("Retry", Retry);
        let copy = action.clone();
        assert_eq!(copy.label, action.label);
        assert!(copy.action.partial_eq(action.action.as_ref()));
    }
}
