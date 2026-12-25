//! Native dropdown select widget.
use gpui::*;
use std::marker::PhantomData;

use crate::ui::theme::{radius, text, ActiveTheme};
use crate::ui::v_flex;

pub struct SelectState<T: 'static> {
    items: Vec<SharedString>,
    selected_index: Option<usize>,
    highlighted: Option<usize>,
    open: bool,
    open_up: bool,
    open_max_h: f32,
    suppress_click: bool,
    focus_handle: FocusHandle,
    _marker: PhantomData<T>,
}

pub enum SelectEvent<T> {
    Change(PhantomData<T>),
}

impl<T: 'static> SelectState<T> {
    pub fn new(
        items: Vec<SharedString>,
        selected: Option<SharedString>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let selected_index = selected.and_then(|value| items.iter().position(|item| item == &value));
        Self {
            items,
            selected_index,
            highlighted: selected_index,
            open: false,
            open_up: false,
            open_max_h: 280.0,
            suppress_click: false,
            focus_handle: cx.focus_handle(),
            _marker: PhantomData,
        }
    }

    pub fn set_items(&mut self, items: Vec<SharedString>, _window: &mut Window, cx: &mut Context<Self>) {
        let current = self.selected_index.and_then(|i| self.items.get(i).cloned());
        self.items = items;
        self.selected_index = current
            .and_then(|value| self.items.iter().position(|item| item == &value))
            .or_else(|| (!self.items.is_empty()).then_some(0));
        cx.notify();
    }

    pub fn set_selected_value(&mut self, value: &SharedString, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self.items.iter().position(|item| item == value) {
            if self.selected_index != Some(index) {
                self.selected_index = Some(index);
                cx.emit(SelectEvent::Change(PhantomData));
            }
            cx.notify();
        }
    }

    pub fn selected_value(&self) -> Option<&SharedString> {
        self.selected_index.and_then(|i| self.items.get(i))
    }
}

impl<T: 'static> Focusable for SelectState<T> {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl<T: 'static> EventEmitter<SelectEvent<T>> for SelectState<T> {}

#[derive(IntoElement)]
pub struct Select<T: 'static> {
    state: Entity<SelectState<T>>,
    placeholder: SharedString,
    div: Div,
}

impl<T: 'static> Select<T> {
    pub fn new(state: &Entity<SelectState<T>>) -> Self {
        Self { state: state.clone(), placeholder: SharedString::default(), div: div() }
    }

    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }
}

impl<T: 'static> Styled for Select<T> {
    fn style(&mut self) -> &mut StyleRefinement {
        self.div.style()
    }
}

impl<T: 'static> RenderOnce for Select<T> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme().clone();
        let entity = self.state.clone();
        let state = self.state.read(cx);
        let selected = state.selected_value().cloned();
        let open = state.open;
        let list_max_h = state.open_max_h;
        let items = state.items.clone();
        let highlighted = state.highlighted;
        let focus_handle = state.focus_handle.clone();
        let focused = focus_handle.is_focused(window);
        let placeholder = self.placeholder.clone();
        let trigger_id = ElementId::Name(format!("select-trigger-{:?}", entity.entity_id()).into());

        let trigger = div()
            .id(trigger_id)
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_1()
            .h(px(30.))
            .px_2()
            .rounded(theme.radius)
            .border_1()
            .border_color(if open || focused { theme.ring } else { theme.border })
            .bg(theme.surface)
            .text_size(text::STRONG)
            .text_color(if selected.is_some() { theme.foreground } else { theme.muted_foreground })
            .cursor_pointer()
            .track_focus(&focus_handle)
            .hover({
                let ring = theme.ring;
                move |s| s.border_color(ring)
            })
            .on_mouse_down(MouseButton::Left, {
                let entity = entity.clone();
                move |_, _, cx| {
                    entity.update(cx, |state, _| state.suppress_click = false);
                }
            })
            .child(div().min_w_0().overflow_hidden().whitespace_nowrap().child(selected.unwrap_or(placeholder)))
            .child(svg().path("icons/chevron-down.svg").size(px(12.)).text_color(theme.muted_foreground))
            .on_key_down({
                let entity = entity.clone();
                move |event: &KeyDownEvent, _window, cx| {
                    let key = event.keystroke.key.as_str();
                    if !matches!(key, "up" | "down" | "enter" | "return" | "space" | "escape" | "home" | "end") {
                        return;
                    }
                    entity.update(cx, |state, cx| {
                        let n = state.items.len();
                        match key {
                            "up" => {
                                if state.open {
                                    let cur = state.highlighted.unwrap_or(0);
                                    state.highlighted = Some(if cur == 0 { n.saturating_sub(1) } else { cur - 1 });
                                }
                            }
                            "down" => {
                                if !state.open {
                                    state.open = true;
                                }
                                let cur = state.highlighted;
                                state.highlighted = Some(match cur {
                                    Some(i) if i + 1 < n => i + 1,
                                    _ => 0,
                                });
                            }
                            "home" if state.open => state.highlighted = Some(0),
                            "end" if state.open => state.highlighted = n.checked_sub(1),
                            "enter" | "return" => {
                                state.suppress_click = true;
                                if state.open {
                                    if let Some(i) = state.highlighted.filter(|i| *i < n) {
                                        state.selected_index = Some(i);
                                        state.open = false;
                                        cx.emit(SelectEvent::Change(PhantomData));
                                    } else {
                                        state.open = false;
                                    }
                                } else {
                                    state.open = true;
                                    state.highlighted = state.selected_index.or(Some(0));
                                }
                            }
                            "escape" => state.open = false,
                            "space" => {
                                state.suppress_click = true;
                                state.open = !state.open;
                                if state.open {
                                    state.highlighted = state.selected_index.or(Some(0));
                                }
                            }
                            _ => {}
                        }
                        cx.notify();
                    });
                    cx.stop_propagation();
                }
            })
            .on_click({
                let entity = entity.clone();
                let focus_handle = focus_handle.clone();
                move |event: &ClickEvent, window, cx| {
                    window.focus(&focus_handle, cx);
                    let y = f32::from(event.position().y);
                    let vp_h = f32::from(window.viewport_size().height);
                    let below = vp_h - y - 36.0;
                    let above = y - 36.0;
                    entity.update(cx, |state, cx| {
                        if state.suppress_click {
                            state.suppress_click = false;
                            return;
                        }
                        state.open = !state.open;
                        if state.open {
                            state.highlighted = state.selected_index.or(Some(0));
                            state.open_up = below < 200.0 && above > below;
                            state.open_max_h =
                                if state.open_up { above.clamp(120.0, 280.0) } else { below.clamp(120.0, 280.0) };
                        }
                        cx.notify();
                    });
                }
            });

        let list_hover = theme.list_hover;
        let mut root = self.div.w_full().child(trigger);
        if open {
            let mut list = v_flex()
                .id(ElementId::Name(format!("select-list-card-{:?}", entity.entity_id()).into()))
                .w_full()
                .min_w(px(200.))
                .gap(px(4.))
                .p(px(4.))
                .rounded(theme.radius)
                .border_1()
                .border_color(theme.border)
                .bg(theme.popover)
                .shadow(theme.shadow_overlay.clone())
                .max_h(px(list_max_h))
                .overflow_y_scroll()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
            if items.is_empty() {
                list = list.child(
                    div().px_2().py_1().text_size(text::BODY).text_color(theme.muted_foreground).child("无可选项"),
                );
            }
            for (index, item) in items.into_iter().enumerate() {
                let is_selected = state.selected_index == Some(index);
                let item_id = ElementId::Name(format!("select-item-{:?}-{index}", entity.entity_id()).into());
                let entity = entity.clone();
                list = list.child(
                    div()
                        .id(item_id)
                        .flex()
                        .flex_row()
                        .items_center()
                        .h(px(30.))
                        .px_2()
                        .rounded(radius::MD)
                        .text_size(text::STRONG)
                        .cursor_pointer()
                        .bg(if is_selected {
                            theme.accent
                        } else if highlighted == Some(index) {
                            theme.list_hover
                        } else {
                            theme.popover
                        })
                        .text_color(if is_selected { theme.accent_foreground } else { theme.foreground })
                        .hover(move |s| s.bg(list_hover))
                        .child(item)
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            entity.update(cx, |state, cx| {
                                state.selected_index = Some(index);
                                state.open = false;
                                cx.emit(SelectEvent::Change(PhantomData));
                                cx.notify();
                            });
                        }),
                );
            }

            let list = list
                .on_mouse_down_out({
                    let entity = entity.clone();
                    move |_, _, cx| {
                        let entity = entity.clone();
                        cx.spawn(async move |cx| {
                            cx.background_executor().timer(std::time::Duration::from_millis(160)).await;
                            entity.update(cx, |state, cx| {
                                if state.open {
                                    state.open = false;
                                    cx.notify();
                                }
                            });
                        })
                        .detach();
                    }
                })
                .with_spring(
                    format!("select-list-{:?}", entity.entity_id()),
                    SpringAnimation::new(crate::ui::motion::SOFT).to(true).from(false),
                    |el, phase| {
                        let p = phase.0;
                        el.mt(px(6.0 * (1.0 - p))).opacity(p.clamp(0.0, 1.0))
                    },
                );

            let open_up = state.open_up;
            let mut pos = div().absolute().left_0().w_full();
            pos = if open_up { pos.bottom(px(36.)) } else { pos.top(px(36.)) };
            let dropdown = deferred(pos.child(list)).with_priority(2);

            root = root.relative().child(dropdown);
        }
        root
    }
}
