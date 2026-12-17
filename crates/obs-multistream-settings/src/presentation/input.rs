//! Single-line, IME-aware settings fields. Credentials never enter these fields.

use super::text::Text;
use super::theme::{AppearanceMode, SurfaceContext, Theme};
use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, KeyDownEvent, MouseButton, Pixels, Point, Role,
    ShapedLine, TextRun, UTF16Selection, Window, canvas, div, fill, point, prelude::*, px, size,
};
use std::ops::Range;

pub struct Edited(pub String);
pub struct Field {
    label: &'static str,
    value: Text,
    focus: FocusHandle,
    dragging: bool,
    line: Option<(ShapedLine, Pixels)>,
    left: Pixels,
}

impl EventEmitter<Edited> for Field {}

impl Field {
    pub fn new(label: &'static str, value: &str, cx: &mut Context<Self>) -> Self {
        Self {
            label,
            value: Text::new(value),
            focus: cx.focus_handle().tab_stop(true),
            dragging: false,
            line: None,
            left: px(0.),
        }
    }

    pub(super) fn edit_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        self.value.move_to(0, false);
        self.value.move_to(self.value.value.len(), true);
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    pub(super) fn is_focused(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }

    fn changed(&mut self, window: &Window, cx: &mut Context<Self>) {
        window.notify_text_input_changed(&self.focus);
        cx.emit(Edited(self.value.value.clone()));
        cx.notify();
    }

    fn select(&mut self, position: Pixels, extend: bool, window: &Window, cx: &mut Context<Self>) {
        if let Some((line, x)) = &self.line {
            self.value
                .move_to(line.closest_index_for_x(position - *x), extend);
            window.notify_text_selection_changed(&self.focus);
            cx.notify();
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.value.marked.is_some() || event.prefer_character_input {
            return;
        }
        let stroke = &event.keystroke;
        let extend = stroke.modifiers.shift;
        let key = stroke.key.as_str();
        match (stroke.modifiers.secondary(cx), key) {
            (false, "left" | "right") => self.value.step(key == "left", extend),
            (_, "home") => self.value.move_to(0, extend),
            (_, "end") => self.value.move_to(self.value.value.len(), extend),
            (false, "backspace" | "delete") => {
                if self.value.delete(key == "backspace") {
                    self.changed(window, cx);
                }
            }
            (true, "a") => {
                self.value.move_to(0, false);
                self.value.move_to(self.value.value.len(), true);
            }
            (true, "v") => {
                if let Some(clipboard) = cx.read_from_clipboard() {
                    self.paste(clipboard, window, cx);
                }
            }
            (true, "c" | "x") => {
                if let Some(value) = self.value.value.get(self.value.selection())
                    && !value.is_empty()
                {
                    cx.write_to_clipboard(ClipboardItem::new_string(value.into()));
                    if key == "x" {
                        self.replace_text_in_range(None, "", window, cx);
                    }
                }
            }
            _ => return,
        }
        window.notify_text_selection_changed(&self.focus);
        cx.stop_propagation();
        cx.notify();
    }

    fn paint(
        &mut self,
        entity: Entity<Self>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.handle_input(&self.focus, ElementInputHandler::new(bounds, entity), cx);
        let style = window.text_style();
        let value = &self.value.value;
        let theme = Theme::current(window, AppearanceMode::get(cx), SurfaceContext::default());
        let run = TextRun {
            len: value.len(),
            font: style.font(),
            color: theme.text,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window
            .text_system()
            .shape_line(value.clone().into(), px(14.), &[run], None);
        let focused = self.focus.is_focused(window);
        let cursor = line.x_for_index(self.value.cursor);
        // Only move when the caret leaves the visible portion of a long server name.
        self.left = if focused {
            self.left
                .min(cursor)
                .max(cursor + px(3.) - bounds.size.width)
        } else {
            px(0.)
        };
        let x = bounds.left() - self.left;
        let y = bounds.top();
        let height = bounds.size.height;
        if focused {
            let selected = self.value.selection();
            let a = line.x_for_index(selected.start);
            let b = line.x_for_index(selected.end);
            if !selected.is_empty() {
                window.paint_quad(fill(
                    Bounds::new(point(x + a, y), size(b - a, height)),
                    theme.accent.opacity(0.35),
                ));
            } else {
                window.paint_quad(fill(
                    Bounds::new(
                        point(x + cursor, y + px(2.)),
                        size(px(1.5), height - px(4.)),
                    ),
                    theme.accent,
                ));
            }
            if let Some(marked) = self.value.marked.as_ref() {
                let start = line.x_for_index(marked.start);
                let end = line.x_for_index(marked.end);
                window.paint_quad(fill(
                    Bounds::new(
                        point(x + start, y + height - px(1.)),
                        size(end - start, px(1.)),
                    ),
                    theme.accent,
                ));
            }
        }
        if line
            .paint(point(x, y), height, gpui::TextAlign::Left, None, window, cx)
            .is_ok()
        {
            self.line = Some((line, x));
        } else {
            self.line = None;
        }
    }
}

impl EntityInputHandler for Field {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let bytes = self.value.bytes(range);
        *actual = Some(self.value.to_utf16(bytes.clone()));
        self.value.value.get(bytes).map(str::to_owned)
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.value.to_utf16(self.value.selection()),
            reversed: self.value.reversed(),
        })
    }
    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.value.select_utf16(range);
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }
    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.value.value.encode_utf16().count())
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.value.marked.clone().map(|r| self.value.to_utf16(r))
    }
    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.value.marked = None;
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.value.replace(range, value, false, None) {
            self.changed(window, cx);
        }
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        value: &str,
        selection: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.value.replace(range, value, true, selection) {
            self.changed(window, cx);
        }
    }
    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let (line, x) = self.line.as_ref()?;
        if line.text.as_ref() != self.value.value {
            return None;
        }
        let bytes = self.value.bytes(range);
        Some(Bounds::from_corners(
            point(*x + line.x_for_index(bytes.start), bounds.top()),
            point(*x + line.x_for_index(bytes.end), bounds.bottom()),
        ))
    }
    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let (line, x) = self.line.as_ref()?;
        if line.text.as_ref() != self.value.value {
            return None;
        }
        let i = line.closest_index_for_x(p.x - *x);
        Some(self.value.to_utf16(0..i).end)
    }
}

impl Render for Field {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        let theme = Theme::current(window, AppearanceMode::get(cx), SurfaceContext::default());
        div()
            .id(("field", entity.entity_id()))
            .role(Role::TextInput)
            .aria_label(self.label)
            .aria_value(self.value.value.clone())
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .w_full()
            .h(px(36.))
            .flex()
            .items_center()
            .rounded(px(theme.metrics.control_radius))
            .bg(theme.control)
            .border_1()
            .border_color(theme.muted.opacity(0.20))
            .hover(move |style| style.border_color(theme.muted.opacity(0.53)))
            .focus(move |style| {
                style
                    .bg(theme.panel)
                    .border_color(theme.accent)
                    .shadow(vec![
                        gpui::BoxShadow::new(px(0.), px(0.), theme.accent.opacity(0.17))
                            .spread_radius(px(2.)),
                    ])
            })
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                    this.focus.focus(window, cx);
                    this.dragging = true;
                    this.select(event.position.x, event.modifiers.shift, window, cx);
                }),
            )
            .on_mouse_move(
                cx.listener(|this, event: &gpui::MouseMoveEvent, window, cx| {
                    if this.dragging {
                        this.select(event.position.x, true, window, cx);
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.dragging = false),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.dragging = false),
            )
            .px(px(9.))
            .child(
                div().w_full().overflow_hidden().child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, (), window, cx| {
                            entity.update(cx, |field, cx| {
                                field.paint(entity.clone(), bounds, window, cx)
                            });
                        },
                    )
                    .w_full()
                    .h(px(23.)),
                ),
            )
    }
}
