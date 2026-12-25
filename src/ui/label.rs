//! Simple text label widget.
use gpui::*;

#[derive(IntoElement)]
pub struct Label {
    text: SharedString,
    div: Div,
}

impl Label {
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self { text: text.into(), div: div() }
    }
}

impl Styled for Label {
    fn style(&mut self) -> &mut StyleRefinement {
        self.div.style()
    }
}

impl RenderOnce for Label {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        self.div.child(self.text)
    }
}
