//! Native single-line text input widget.
use gpui::*;
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

use crate::ui::theme::{text, ActiveTheme};

actions!(
    tr_input,
    [
        Backspace,
        Delete,
        Left,
        Right,
        Home,
        End,
        Up,
        Down,
        Enter,
        Paste,
        Cut,
        Copy,
        SelectAll,
        IgnoreKey,
        Undo,
        Redo,
        SelectLeft,
        SelectRight,
        SelectHome,
        SelectEnd
    ]
);

pub struct InputState {
    focus_handle: FocusHandle,
    content: SharedString,
    placeholder: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    multiline: bool,
    last_layout: Option<ShapedLine>,
    last_lines: Vec<WrappedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    is_selecting: bool,
    undo_stack: Vec<(SharedString, Range<usize>)>,
    redo_stack: Vec<(SharedString, Range<usize>)>,
    scroll_x: Pixels,
}

impl InputState {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            content: SharedString::default(),
            placeholder: SharedString::default(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            multiline: false,
            last_layout: None,
            last_lines: Vec::new(),
            last_bounds: None,
            is_selecting: false,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            scroll_x: px(0.),
        }
    }

    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub fn default_value(mut self, value: impl Into<SharedString>) -> Self {
        self.content = value.into();
        self.selected_range = self.content.len()..self.content.len();
        self
    }

    pub fn value(&self) -> &str {
        &self.content
    }

    pub fn set_value(&mut self, value: impl Into<SharedString>, window: &mut Window, cx: &mut Context<Self>) {
        self.content = value.into();
        self.selected_range = self.content.len()..self.content.len();
        self.selection_reversed = false;
        self.marked_range = None;
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.scroll_x = px(0.);
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    pub fn textarea(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut state = Self::new(window, cx);
        state.multiline = true;
        state
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn move_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        if self.selection_reversed {
            self.selected_range.start = offset
        } else {
            self.selected_range.end = offset
        };
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn push_undo(&mut self) {
        if self.undo_stack.last().map(|(c, _)| c == &self.content).unwrap_or(false) {
            return;
        }
        self.undo_stack.push((self.content.clone(), self.selected_range.clone()));
        if self.undo_stack.len() > 200 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((content, range)) = self.undo_stack.pop() else { return };
        self.redo_stack.push((self.content.clone(), self.selected_range.clone()));
        self.content = content;
        self.selected_range = range;
        self.selection_reversed = false;
        self.marked_range = None;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn redo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((content, range)) = self.redo_stack.pop() else { return };
        self.undo_stack.push((self.content.clone(), self.selected_range.clone()));
        self.content = content;
        self.selected_range = range;
        self.selection_reversed = false;
        self.marked_range = None;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn select_left(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let off = self.previous_boundary(self.cursor_offset());
        self.select_to(off, window, cx);
    }

    fn select_right(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let off = self.next_boundary(self.cursor_offset());
        self.select_to(off, window, cx);
    }

    fn select_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let starts = self.line_starts();
        let cursor = self.cursor_offset();
        let start = starts.iter().rev().find(|&&s| s <= cursor).copied().unwrap_or(0);
        self.select_to(start, window, cx);
    }

    fn select_end(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let starts = self.line_starts();
        let cursor = self.cursor_offset();
        let next = starts.iter().find(|&&s| s > cursor).copied().unwrap_or(self.content.len());
        let end = if next > 0 && self.content.as_bytes().get(next - 1) == Some(&b'\n') { next - 1 } else { next };
        self.select_to(end, window, cx);
    }

    fn word_range_at(&self, idx: usize) -> Range<usize> {
        let idx = idx.min(self.content.len());
        for (start, word) in self.content.split_word_bound_indices() {
            let end = start + word.len();
            if idx >= start && idx <= end && !word.trim().is_empty() {
                return start..end;
            }
        }
        idx..idx
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content.grapheme_indices(true).rev().find_map(|(idx, _)| (idx < offset).then_some(idx)).unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .find_map(|(idx, _)| (idx > offset).then_some(idx))
            .unwrap_or(self.content.len())
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf8_offset = 0;
        let mut utf16_count = 0;
        for ch in self.content.chars() {
            if utf16_count >= offset {
                break;
            }
            utf16_count += ch.len_utf16();
            utf8_offset += ch.len_utf8();
        }
        utf8_offset
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf16_offset = 0;
        let mut utf8_count = 0;
        for ch in self.content.chars() {
            if utf8_count >= offset {
                break;
            }
            utf8_count += ch.len_utf8();
            utf16_offset += ch.len_utf16();
        }
        utf16_offset
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range_utf16: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range_utf16.start)..self.offset_from_utf16(range_utf16.end)
    }

    fn line_starts(&self) -> Vec<usize> {
        let mut starts = Vec::with_capacity(self.last_lines.len());
        let mut offset = 0usize;
        for line in &self.last_lines {
            starts.push(offset.min(self.content.len()));
            offset += line.text.len();
            if offset < self.content.len() && self.content.as_bytes().get(offset) == Some(&b'\n') {
                offset += 1;
            }
        }
        starts
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>, line_height: Pixels) -> usize {
        let Some(bounds) = self.last_bounds.as_ref() else {
            return self.content.len();
        };
        if self.content.is_empty() {
            return 0;
        }
        let local = position - bounds.origin;
        if self.multiline {
            if self.last_lines.is_empty() {
                return 0;
            }
            let row = (local.y / line_height).max(0.) as usize;
            let row = row.min(self.last_lines.len() - 1);
            let starts = self.line_starts();
            let line = &self.last_lines[row];
            let in_line = match line.closest_index_for_position(point(local.x, px(0.)), line_height) {
                Ok(i) | Err(i) => i,
            };
            starts[row] + in_line.min(line.text.len())
        } else if let Some(line) = self.last_layout.as_ref() {
            line.closest_index_for_x(local.x)
        } else {
            self.content.len()
        }
    }

    fn on_mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.click_count >= 2 {
            let idx = self.index_for_mouse_position(event.position, window.line_height());
            self.selected_range = self.word_range_at(idx);
            self.selection_reversed = false;
            self.is_selecting = false;
            window.notify_text_selection_changed(&self.focus_handle);
            cx.notify();
            return;
        }
        self.is_selecting = true;
        let idx = self.index_for_mouse_position(event.position, window.line_height());
        if event.modifiers.shift {
            self.select_to(idx, window, cx);
        } else {
            self.move_to(idx, window, cx);
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_selecting {
            let idx = self.index_for_mouse_position(event.position, window.line_height());
            self.select_to(idx, window, cx);
        }
    }

    fn backspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.push_undo();
        if self.selected_range.is_empty() {
            let prev = self.previous_boundary(self.cursor_offset());
            if self.cursor_offset() == prev {
                return;
            }
            self.select_to(prev, window, cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.push_undo();
        if self.selected_range.is_empty() {
            let next = self.next_boundary(self.cursor_offset());
            if self.cursor_offset() == next {
                return;
            }
            self.select_to(next, window, cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn left(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()), window, cx);
        } else {
            self.move_to(self.selected_range.start, window, cx)
        }
    }

    fn right(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.selected_range.end), window, cx);
        } else {
            self.move_to(self.selected_range.end, window, cx)
        }
    }

    fn home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let starts = self.line_starts();
        let cursor = self.cursor_offset();
        let start = starts.iter().rev().find(|&&s| s <= cursor).copied().unwrap_or(0);
        self.move_to(start, window, cx);
    }

    fn end(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let starts = self.line_starts();
        let cursor = self.cursor_offset();
        let next = starts.iter().find(|&&s| s > cursor).copied().unwrap_or(self.content.len());
        let end = if next > 0 && self.content.as_bytes().get(next - 1) == Some(&b'\n') { next - 1 } else { next };
        self.move_to(end, window, cx);
    }

    fn up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let starts = self.line_starts();
        let cursor = self.cursor_offset();
        let idx = starts.iter().rposition(|&s| s <= cursor).unwrap_or(0);
        if idx == 0 {
            self.move_to(0, window, cx);
        } else {
            let col = cursor - starts[idx];
            let target = (starts[idx - 1] + col).min(starts[idx].saturating_sub(1));
            self.move_to(target, window, cx);
        }
    }

    fn down(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let starts = self.line_starts();
        let cursor = self.cursor_offset();
        let idx = starts.iter().rposition(|&s| s <= cursor).unwrap_or(0);
        if idx + 1 < starts.len() {
            let col = cursor - starts[idx];
            let line_end = starts[idx + 1].saturating_sub(1);
            let target = (starts[idx + 1] + col).min(line_end);
            self.move_to(target, window, cx);
        } else {
            self.move_to(self.content.len(), window, cx);
        }
    }

    fn select_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
        self.select_to(self.content.len(), window, cx)
    }

    fn copy(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.content[self.selected_range.clone()].to_string()));
        }
    }

    fn cut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.content[self.selected_range.clone()].to_string()));
            self.replace_text_in_range(None, "", window, cx)
        }
    }

    fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            let text = if self.multiline { text } else { text.replace('\n', " ") };
            self.replace_text_in_range(None, &text, window, cx);
        }
    }

    fn insert_at_selection(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.push_undo();
        let range = self.selected_range.clone();
        self.content = (self.content[0..range.start].to_owned() + text + &self.content[range.end..]).into();
        self.selected_range = range.start + text.len()..range.start + text.len();
        self.selection_reversed = false;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.multiline {
            self.insert_at_selection("\n", window, cx);
        }
    }
}

impl Focusable for InputState {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl EntityInputHandler for InputState {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.range_to_utf16(&self.selected_range), reversed: self.selection_reversed })
    }

    fn set_selected_text_range(&mut self, range_utf16: Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.selected_range = self.range_from_utf16(&range_utf16);
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn text_length_utf16(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> Option<usize> {
        Some(self.content.encode_utf16().count())
    }

    fn marked_text_range(&self, _window: &mut Window, _cx: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked_range.as_ref().map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked_range = None;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.marked_range.is_none() {
            self.push_undo();
        }
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());

        self.content = (self.content[0..range.start].to_owned() + new_text + &self.content[range.end..]).into();
        self.selected_range = range.start + new_text.len()..range.start + new_text.len();
        self.selection_reversed = false;
        self.marked_range.take();
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());

        self.content = (self.content[0..range.start].to_owned() + new_text + &self.content[range.end..]).into();
        if !new_text.is_empty() {
            self.marked_range = Some(range.start..range.start + new_text.len());
        } else {
            self.marked_range = None;
        }
        let insertion_start_utf16 = self.offset_to_utf16(range.start);
        let inserted_length_utf16 = new_text.encode_utf16().count();
        self.selected_range = new_selected_range_utf16
            .map(|selected| {
                self.range_from_utf16(
                    &(insertion_start_utf16 + selected.start.min(inserted_length_utf16)
                        ..insertion_start_utf16 + selected.end.min(inserted_length_utf16)),
                )
            })
            .unwrap_or_else(|| range.start + new_text.len()..range.start + new_text.len());
        self.selection_reversed = false;

        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.range_from_utf16(&range_utf16);
        if self.multiline {
            let starts = self.line_starts();
            let idx = starts.iter().rposition(|&s| s <= range.start).unwrap_or(0);
            let line = self.last_lines.get(idx)?;
            let line_start = starts[idx];
            let x0 = line
                .position_for_index(range.start.saturating_sub(line_start).min(line.text.len()), window.line_height())
                .map(|p| p.x)
                .unwrap_or_default();
            let x1 = line
                .position_for_index(range.end.saturating_sub(line_start).min(line.text.len()), window.line_height())
                .map(|p| p.x)
                .unwrap_or_default();
            let line_h = window.line_height();
            let top = bounds.top() + line_h * idx as f32;
            Some(Bounds::from_corners(point(bounds.left() + x0, top), point(bounds.left() + x1, top + line_h)))
        } else {
            let last_layout = self.last_layout.as_ref()?;
            if last_layout.text != self.content {
                return None;
            }
            Some(Bounds::from_corners(
                point(bounds.left() + last_layout.x_for_index(range.start), bounds.top()),
                point(bounds.left() + last_layout.x_for_index(range.end), bounds.bottom()),
            ))
        }
    }

    fn selection_bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        self.bounds_for_range(range_utf16, bounds, window, cx).into_iter().collect()
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let bounds = self.last_bounds?;
        let local = bounds.localize(&position)?;
        let idx = if self.multiline {
            if self.last_lines.is_empty() {
                0
            } else {
                let line_h = window.line_height();
                let row = (local.y / line_h).max(0.) as usize;
                let row = row.min(self.last_lines.len() - 1);
                let starts = self.line_starts();
                let line = &self.last_lines[row];
                let in_line = match line.closest_index_for_position(point(local.x, px(0.)), line_h) {
                    Ok(i) | Err(i) => i,
                };
                starts[row] + in_line.min(line.text.len())
            }
        } else {
            let last_layout = self.last_layout.as_ref()?;
            if last_layout.text != self.content {
                return None;
            }
            last_layout.closest_index_for_x(local.x)
        };
        Some(self.offset_to_utf16(idx))
    }
}

fn wrapped_x_for_index(line: &WrappedLine, index: usize, line_height: Pixels) -> Pixels {
    line.position_for_index(index, line_height).map(|p| p.x).unwrap_or_else(|| line.width())
}

struct TextElement {
    input: Entity<InputState>,
    multiline: bool,
}

struct PrepaintState {
    line: Option<ShapedLine>,
    lines: Vec<WrappedLine>,
    cursor: Option<PaintQuad>,
    selection: Vec<PaintQuad>,
    line_height: Pixels,
    scroll_x: Pixels,
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.input.read(cx);
        let content = input.content.clone();
        let selected_range = input.selected_range.clone();
        let cursor = input.cursor_offset();
        let style = window.text_style();
        let theme = cx.theme().clone();

        let (display_text, text_color) = if content.is_empty() {
            (input.placeholder.clone(), theme.muted_foreground)
        } else {
            (content, style.color)
        };

        let run = TextRun {
            len: display_text.len(),
            font: style.font(),
            color: text_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = vec![run];

        let font_size = style.font_size.to_pixels(window.rem_size());
        let line_height = window.line_height();

        if self.multiline {
            let text = display_text.clone();
            let lines = window
                .text_system()
                .shape_text(text.clone(), font_size, &runs, Some(bounds.size.width), None)
                .unwrap_or_default();
            let starts = {
                let mut starts = Vec::with_capacity(lines.len());
                let mut offset = 0usize;
                for line in &lines {
                    starts.push(offset);
                    offset += line.text.len();
                    if offset < text.len() && text.as_bytes().get(offset) == Some(&b'\n') {
                        offset += 1;
                    }
                }
                starts
            };
            let mut selection = Vec::new();
            let mut cursor_quad = None;
            for (i, line) in lines.iter().enumerate() {
                let start = starts[i];
                let end = start + line.text.len();
                let y = bounds.top() + line_height * i as f32;
                if !selected_range.is_empty() {
                    let sel_start = selected_range.start.max(start).min(end);
                    let sel_end = selected_range.end.max(start).min(end);
                    if sel_start < sel_end {
                        selection.push(fill(
                            Bounds::from_corners(
                                point(bounds.left() + wrapped_x_for_index(line, sel_start - start, line_height), y),
                                point(
                                    bounds.left() + wrapped_x_for_index(line, sel_end - start, line_height),
                                    y + line_height,
                                ),
                            ),
                            theme.primary.opacity(0.25),
                        ));
                    }
                }
                if selected_range.is_empty() && cursor >= start && cursor <= end {
                    let x = wrapped_x_for_index(line, cursor - start, line_height);
                    cursor_quad = Some(fill(
                        Bounds::new(point(bounds.left() + x, y), size(px(2.), line_height)),
                        theme.foreground,
                    ));
                }
            }
            PrepaintState {
                line: None,
                lines: lines.into_iter().collect(),
                cursor: cursor_quad,
                selection,
                line_height,
                scroll_x: px(0.),
            }
        } else {
            let line = window.text_system().shape_line(display_text, font_size, &runs, None);
            let cursor_pos = line.x_for_index(cursor);
            let y = bounds.top() + (bounds.size.height - line_height) / 2.;
            let avail_w = f32::from(bounds.size.width);
            let line_w = f32::from(line.width());
            let cursor_x = f32::from(cursor_pos);
            let mut scroll = f32::from(input.scroll_x);
            let max_scroll = (line_w - avail_w).max(0.0);
            if cursor_x - scroll > avail_w - 4.0 {
                scroll = cursor_x - avail_w + 4.0;
            }
            if cursor_x - scroll < 0.0 {
                scroll = cursor_x;
            }
            let scroll = px(scroll.clamp(0.0, max_scroll));
            let (selection_quad, cursor_quad) = if selected_range.is_empty() {
                (
                    None,
                    Some(fill(
                        Bounds::new(point(bounds.left() + cursor_pos - scroll, y), size(px(2.), line_height)),
                        theme.foreground,
                    )),
                )
            } else {
                (
                    Some(fill(
                        Bounds::from_corners(
                            point(bounds.left() + line.x_for_index(selected_range.start) - scroll, y),
                            point(bounds.left() + line.x_for_index(selected_range.end) - scroll, y + line_height),
                        ),
                        theme.primary.opacity(0.25),
                    )),
                    None,
                )
            };
            PrepaintState {
                line: Some(line),
                lines: Vec::new(),
                cursor: cursor_quad,
                selection: selection_quad.into_iter().collect(),
                line_height,
                scroll_x: scroll,
            }
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(&focus_handle, ElementInputHandler::new(bounds, self.input.clone()), cx);
        for quad in prepaint.selection.drain(..) {
            window.paint_quad(quad);
        }
        if let Some(line) = prepaint.line.take() {
            let y = bounds.top() + (bounds.size.height - prepaint.line_height) / 2.;
            line.paint(
                point(bounds.left() - prepaint.scroll_x, y),
                prepaint.line_height,
                TextAlign::Left,
                None,
                window,
                cx,
            )
            .ok();
        }
        for (i, line) in prepaint.lines.iter().enumerate() {
            line.paint(
                point(bounds.left(), bounds.top() + prepaint.line_height * i as f32),
                prepaint.line_height,
                TextAlign::Left,
                Some(bounds),
                window,
                cx,
            )
            .ok();
        }
        if focus_handle.is_focused(window) {
            if let Some(cursor) = prepaint.cursor.take() {
                window.paint_quad(cursor);
            }
        }

        let lines = std::mem::take(&mut prepaint.lines);
        let line = prepaint.line.take();
        self.input.update(cx, |input, _cx| {
            input.last_layout = line;
            input.last_lines = lines;
            input.last_bounds = Some(bounds);
            input.scroll_x = prepaint.scroll_x;
        });
    }
}

fn input_element(
    state: Entity<InputState>,
    multiline: bool,
    div: Div,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let focus_handle = state.read(cx).focus_handle.clone();
    let focused = focus_handle.is_focused(window);
    let spring_id = format!("input-focus-{:?}", state.entity_id());
    let border = cx.theme().border;
    let ring = cx.theme().ring;
    let input_bg = cx.theme().background;
    let down_state = state.clone();
    let up_state = state.clone();
    let move_state = state.clone();

    macro_rules! bind_action {
        ($div:expr, $action:ty, $method:ident) => {{
            let state = state.clone();
            $div.on_action(move |_: &$action, window, cx| {
                state.update(cx, |s, cx| s.$method(window, cx));
                cx.stop_propagation();
            })
        }};
    }

    let div = div.key_context("TrInput").track_focus(&focus_handle).cursor(CursorStyle::IBeam);
    let div = bind_action!(div, Backspace, backspace);
    let div = bind_action!(div, Delete, delete);
    let div = bind_action!(div, Left, left);
    let div = bind_action!(div, Right, right);
    let div = bind_action!(div, Home, home);
    let div = bind_action!(div, End, end);
    let div = bind_action!(div, Up, up);
    let div = bind_action!(div, Down, down);
    let div = bind_action!(div, Enter, enter);
    let div = bind_action!(div, Paste, paste);
    let div = bind_action!(div, Cut, cut);
    let div = bind_action!(div, Copy, copy);
    let div = bind_action!(div, SelectAll, select_all);
    let div = bind_action!(div, Undo, undo);
    let div = bind_action!(div, Redo, redo);
    let div = bind_action!(div, SelectLeft, select_left);
    let div = bind_action!(div, SelectRight, select_right);
    let div = bind_action!(div, SelectHome, select_home);
    let div = bind_action!(div, SelectEnd, select_end);
    let div = div.on_action(|_: &IgnoreKey, _window, cx| {
        cx.stop_propagation();
    });

    div.on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, window, cx| {
        window.focus(&focus_handle, cx);
        down_state.update(cx, |s, cx| s.on_mouse_down(event, window, cx));
    })
    .on_mouse_up(MouseButton::Left, move |event: &MouseUpEvent, window, cx| {
        up_state.update(cx, |s, cx| s.on_mouse_up(event, window, cx));
    })
    .on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
        move_state.update(cx, |s, cx| s.on_mouse_move(event, window, cx));
    })
    .child(TextElement { input: state, multiline })
    .with_spring(
        spring_id,
        SpringAnimation::new(crate::ui::motion::SNAPPY).to(focused).from(focused),
        move |el, phase| {
            let p = phase.0.clamp(0.0, 1.0);
            el.border_color(Hsla::interpolate(border, ring, p)).bg(Hsla::interpolate(input_bg, ring.opacity(0.06), p))
        },
    )
}

#[derive(IntoElement)]
pub struct Input {
    state: Entity<InputState>,
    div: Div,
}

impl Input {
    pub fn new(state: &Entity<InputState>) -> Self {
        Self { state: state.clone(), div: div() }
    }
}

impl Styled for Input {
    fn style(&mut self) -> &mut StyleRefinement {
        self.div.style()
    }
}

impl RenderOnce for Input {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme().clone();
        let state = self.state;
        let div = self
            .div
            .h(px(30.))
            .px_2()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .bg(theme.surface)
            .text_size(text::STRONG)
            .text_color(theme.foreground)
            .overflow_hidden();
        input_element(state, false, div, window, cx)
    }
}

#[derive(IntoElement)]
pub struct Textarea {
    state: Entity<InputState>,
    div: Div,
}

impl Textarea {
    pub fn new(state: &Entity<InputState>) -> Self {
        Self { state: state.clone(), div: div() }
    }
}

impl Styled for Textarea {
    fn style(&mut self) -> &mut StyleRefinement {
        self.div.style()
    }
}

impl RenderOnce for Textarea {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme().clone();
        let state = self.state;
        let div = self
            .div
            .h(px(80.))
            .p_2()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .bg(theme.surface)
            .text_size(text::STRONG)
            .text_color(theme.foreground)
            .overflow_hidden();
        input_element(state, true, div, window, cx)
    }
}
