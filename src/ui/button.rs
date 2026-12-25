//! Native button widget drawn from a plain Div.
use gpui::*;
use std::time::Duration;

use crate::ui::icon::Icon;
use crate::ui::theme::{text, ActiveTheme};
use crate::ui::tooltip_content;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ButtonVariant {
    Default,
    Primary,
    Danger,
}

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    div: Div,
    label: Option<SharedString>,
    icon: Option<Icon>,
    children: Vec<AnyElement>,
    variant: ButtonVariant,
    outline: bool,
    selected: bool,
    disabled: bool,
    small: bool,
    tooltip: Option<SharedString>,
    on_click: Option<ClickHandler>,
    focus: Option<FocusHandle>,
}

impl Button {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            div: div(),
            label: None,
            icon: None,
            children: Vec::new(),
            variant: ButtonVariant::Default,
            outline: false,
            selected: false,
            disabled: false,
            small: false,
            tooltip: None,
            on_click: None,
            focus: None,
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn primary(mut self) -> Self {
        self.variant = ButtonVariant::Primary;
        self
    }

    pub fn danger(mut self) -> Self {
        self.variant = ButtonVariant::Danger;
        self
    }

    pub fn outline(mut self) -> Self {
        self.outline = true;
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    pub fn focus(mut self, handle: FocusHandle) -> Self {
        self.focus = Some(handle);
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl Styled for Button {
    fn style(&mut self) -> &mut StyleRefinement {
        self.div.style()
    }
}

impl ParentElement for Button {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements)
    }
}

impl RenderOnce for Button {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme().clone();
        let disabled = self.disabled;
        let (bg, fg, hover_bg) = if disabled {
            (
                match self.variant {
                    ButtonVariant::Primary => theme.muted,
                    ButtonVariant::Danger => theme.danger.opacity(0.08),
                    ButtonVariant::Default => gpui::transparent_black(),
                },
                theme.muted_foreground,
                match self.variant {
                    ButtonVariant::Primary => theme.muted,
                    ButtonVariant::Danger => theme.danger.opacity(0.08),
                    ButtonVariant::Default => gpui::transparent_black(),
                },
            )
        } else if self.selected {
            (theme.accent, theme.accent_foreground, theme.accent.opacity(0.75))
        } else {
            match self.variant {
                ButtonVariant::Primary => {
                    (theme.button_primary, theme.button_primary_foreground, theme.button_primary_hover)
                }
                ButtonVariant::Danger => {
                    if self.outline {
                        (theme.background, theme.danger, theme.danger.opacity(0.08))
                    } else {
                        (theme.danger, theme.danger_foreground, theme.danger.opacity(0.9))
                    }
                }
                ButtonVariant::Default => {
                    if self.outline {
                        (theme.surface, theme.foreground, theme.muted)
                    } else {
                        (gpui::transparent_black(), theme.foreground, theme.list_hover)
                    }
                }
            }
        };

        let height = if self.small { px(28.) } else { px(32.) };
        let padding_x = if self.small { px(8.) } else { px(12.) };
        let text_size = text::STRONG;
        let active_bg = if disabled {
            bg
        } else if self.selected {
            theme.accent
        } else {
            match self.variant {
                ButtonVariant::Primary => theme.button_primary_active,
                ButtonVariant::Danger => theme.danger.opacity(0.8),
                ButtonVariant::Default => theme.secondary_hover,
            }
        };

        let mut el = self
            .div
            .id(self.id)
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .gap_1()
            .h(height)
            .px(padding_x)
            .rounded(theme.radius)
            .text_size(text_size)
            .text_color(fg)
            .bg(bg);
        if self.selected {
            el = el.border_l_2().border_color(theme.primary);
        } else {
            el = el.border_1().border_color(if self.outline { theme.border } else { gpui::transparent_black() });
        }

        if disabled {
            el = el.opacity(0.4);
        } else {
            el = el
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg).text_color(fg))
                .active(move |s| s.bg(active_bg).opacity(0.92));
        }

        if let Some(icon) = self.icon {
            let icon = icon.with_default_color(fg);
            el = el.child(if self.small { icon.w(px(14.)).h(px(14.)) } else { icon.w(px(16.)).h(px(16.)) });
        }
        if let Some(label) = self.label {
            el = el.child(div().whitespace_nowrap().child(label));
        }
        for child in self.children {
            el = el.child(child);
        }

        if let Some(focus) = self.focus.clone() {
            let ring = theme.ring;
            el = el.track_focus(&focus).focus_visible(move |s| {
                s.border_color(ring).shadow(vec![BoxShadow {
                    color: ring.opacity(0.35),
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(2.),
                    inset: false,
                }])
            });
        }

        if let Some(handler) = self.on_click {
            if !disabled {
                el = el.on_click(handler);
            }
        }

        if let Some(tooltip) = self.tooltip {
            el = el.tooltip_show_delay(Duration::from_millis(400)).tooltip(tooltip_content(tooltip));
        }

        el
    }
}
