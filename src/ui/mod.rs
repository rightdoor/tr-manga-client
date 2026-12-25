//! Native gpui widgets drawn by tr-manga-client.
pub use gpui::prelude::*;
pub use gpui::*;

mod button;
mod icon;
mod input;
mod label;
pub mod motion;
mod select;
pub mod theme;

pub use button::Button;
pub use icon::Icon;
pub use input::{
    Backspace, Copy, Cut, Delete, Down, End, Enter, Home, IgnoreKey, Input, InputState, Left, Paste, Redo, Right,
    SelectAll, SelectEnd, SelectHome, SelectLeft, SelectRight, Textarea, Undo, Up,
};
pub use label::Label;
pub use select::{Select, SelectEvent, SelectState};
pub use theme::{radius, text, ActiveTheme, Theme, ThemeMode};

struct TooltipText {
    text: SharedString,
}

impl Render for TooltipText {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .px_2()
            .py_1()
            .max_w(px(280.))
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .text_size(text::SECONDARY)
            .child(self.text.clone())
    }
}

pub fn tooltip_content(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |_window, cx| cx.new(|_| TooltipText { text: text.clone() }).into()
}

pub fn h_flex() -> Div {
    div().flex().flex_row().items_center()
}

pub fn v_flex() -> Div {
    div().flex().flex_col()
}

pub fn micro_label(text: impl Into<SharedString>) -> Div {
    div().text_size(text::META).font_weight(FontWeight::SEMIBOLD).whitespace_nowrap().child(text.into())
}
