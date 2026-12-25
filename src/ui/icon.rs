//! SVG icon widget with a default color.
use gpui::*;

use crate::ui::theme::ActiveTheme;

#[derive(IntoElement)]
pub struct Icon {
    svg: Svg,
}

impl Icon {
    pub fn new(path: impl Into<SharedString>) -> Self {
        Self { svg: svg().path(path.into()).size(px(16.)) }
    }

    pub fn with_default_color(mut self, color: Hsla) -> Self {
        if self.svg.style().text.color.is_none() {
            self.svg = self.svg.text_color(color);
        }
        self
    }
}

impl Styled for Icon {
    fn style(&mut self) -> &mut StyleRefinement {
        self.svg.style()
    }
}

impl RenderOnce for Icon {
    fn render(mut self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        if self.svg.style().text.color.is_some() {
            self.svg
        } else {
            let fallback = cx.theme().foreground;
            self.svg.text_color(fallback)
        }
    }
}
