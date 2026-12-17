use super::*;
use gpui::{Anchor, Bounds, ClickEvent, Pixels, ScrollHandle, anchored, point};
use std::cell::Cell;

use obs_multistream_destinations::{Encoding, wire::HardwareDevice};
use obs_multistream_i18n::{tr, trf};

/// The remaining backends delegate hardware choice to OBS.
fn supports_device_selection(encoder: Encoder) -> bool {
    matches!(encoder, Encoder::Auto | Encoder::Nvenc | Encoder::Vaapi)
}

/// The first row is Automatic. Hardware choices follow in host order.
/// Returns `None` when a saved hardware ID is absent from the current host observation.
fn selected_index(encoding: &Encoding, rows: &[HardwareDevice]) -> Option<usize> {
    match encoding.device.as_deref() {
        None => Some(0),
        Some(id) => rows
            .iter()
            .position(|device| device.id == id)
            .and_then(|pos| pos.checked_add(1)),
    }
}

struct DeviceMenu {
    epoch: u64,
    serial: u64,
    revision: u64,
    target_id: String,
    encoder: Encoder,
    device: Option<String>,
    active: Option<usize>,
    selected: Option<usize>,
    rows: Vec<HardwareDevice>,
    scroll: ScrollHandle,
}

impl DeviceMenu {
    /// Capture the current menu once so background discovery cannot remap a click.
    fn new(editor: &Editor) -> Option<Self> {
        if editor.pending() || editor.snapshot.probing {
            return None;
        }
        let target = editor.current()?;
        if target.platform == Platform::Chzzk && editor.active(&target.id) {
            return None;
        }
        let encoding = editor.editing_encoding().ok()?;
        if !supports_device_selection(encoding.encoder) {
            return None;
        }
        let rows = editor.device_choices();
        let selected = selected_index(&encoding, &rows);
        let scroll = ScrollHandle::new();
        if let Some(index) = selected {
            scroll.scroll_to_item(index);
        }
        Some(Self {
            epoch: editor.snapshot.epoch,
            serial: editor.snapshot.serial,
            revision: editor.snapshot.config.revision,
            target_id: target.id.clone(),
            encoder: encoding.encoder,
            device: encoding.device,
            active: selected,
            selected,
            rows,
            scroll,
        })
    }

    /// Verifies that snapshot metadata, destination, encoding, editability, and the exact device
    /// list (including order and names) still match what was captured when the menu opened.
    fn current(&self, editor: &Editor) -> bool {
        if editor.pending() || editor.snapshot.probing {
            return false;
        }
        if editor.snapshot.epoch != self.epoch
            || editor.snapshot.serial != self.serial
            || editor.snapshot.config.revision != self.revision
        {
            return false;
        }
        let Some(target) = editor.current() else {
            return false;
        };
        if target.id != self.target_id
            || (target.platform == Platform::Chzzk && editor.active(&target.id))
        {
            return false;
        }
        let Ok(encoding) = editor.editing_encoding() else {
            return false;
        };
        supports_device_selection(encoding.encoder)
            && encoding.encoder == self.encoder
            && encoding.device == self.device
            && editor.device_choices() == self.rows
    }

    /// Moves keyboard focus by `delta` with clamping at both ends (no wrapping).
    /// When no row is active (missing device ID), Down enters at row 0 and Up enters at row N.
    fn step(&mut self, delta: isize) {
        if delta == 0 {
            return;
        }
        let max_index = self.rows.len();
        let next = match self.active {
            None if delta > 0 => 0,
            None => max_index,
            Some(current) => current.saturating_add_signed(delta).min(max_index),
        };
        self.set_active(next);
    }

    /// Activates a row index clamped to valid menu bounds and scrolls it into view.
    fn set_active(&mut self, index: usize) {
        let clamped = index.min(self.rows.len());
        self.active = Some(clamped);
        self.scroll.scroll_to_item(clamped);
    }

    /// Revalidates the menu against live editor state before applying a row choice so a stale
    /// row index can never authorize a different device.
    fn choose(&self, editor: &mut Editor, index: usize) -> Result<(), String> {
        if !self.current(editor) {
            return Err(tr("settings.error.device_missing").into());
        }
        if index == 0 {
            return editor.select_device(None);
        }
        let Some(device) = index.checked_sub(1).and_then(|pos| self.rows.get(pos)) else {
            return Err(tr("settings.error.device_missing").into());
        };
        editor.select_device(Some(device))
    }
}

const ROW_HEIGHT: f32 = 43.;

pub(super) struct DevicePicker {
    trigger: FocusHandle,
    refresh: FocusHandle,
    list: FocusHandle,
    opening: usize,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    menu: Option<DeviceMenu>,
}

impl DevicePicker {
    pub(super) fn new(cx: &mut Context<Settings>) -> Self {
        Self {
            trigger: cx.focus_handle().tab_stop(true),
            refresh: cx.focus_handle().tab_stop(true),
            list: cx.focus_handle(),
            opening: 0,
            bounds: Rc::default(),
            menu: None,
        }
    }

    pub(super) fn is_open(&self) -> bool {
        self.menu.is_some()
    }

    pub(super) fn clear(&mut self) {
        self.menu = None;
    }
}

/// Presentation never falls back to an opaque ID or a driver node, including on device loss.
fn display_name(rows: &[HardwareDevice], index: usize) -> String {
    let Some(device) = index.checked_sub(1).and_then(|i| rows.get(i)) else {
        return tr("settings.gpu.automatic").into();
    };
    let lower = device.name.to_ascii_lowercase();
    let name = if lower.contains(&device.id)
        || lower.contains("/dev/")
        || lower.contains('\\')
        || lower
            .strip_prefix("renderd")
            .is_some_and(|suffix| suffix.bytes().all(|b| b.is_ascii_digit()))
        || lower.bytes().all(|c| c.is_ascii_digit())
    {
        tr("settings.gpu.unnamed")
    } else {
        device.name.as_str()
    };
    let same_model =
        |item: &&HardwareDevice| item.name == device.name && item.encoder == device.encoder;
    let count = rows.iter().filter(same_model).count();
    if count > 1 {
        // Display an ordinal among identical model names. It is not the driver's device index.
        let position = rows.iter().take(index).filter(same_model).count();
        format!("{position}/{count} · {name}")
    } else {
        name.to_owned()
    }
}

fn plain_title(label: String) -> Div {
    div()
        .w_full()
        .min_w(px(0.))
        .whitespace_nowrap()
        .text_ellipsis()
        .overflow_hidden()
        .child(label)
}

impl Settings {
    pub(super) fn open_devices(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.page != Page::Encoding
            || self.confirm.is_some()
            || self.transfer.is_some()
            || !self.invalid.is_empty()
        {
            return Err(tr("settings.error.device_busy").into());
        }
        self.devices.menu =
            Some(DeviceMenu::new(&self.editor).ok_or(tr("settings.error.device_busy"))?);
        // Key the menu subtree by opening, never by a hardware identifier. A delayed
        // pointer release must not be delivered to a row in a replacement inventory.
        self.devices.opening = self.devices.opening.wrapping_add(1);
        self.devices.list.focus(window, cx);
        cx.notify();
        Ok(())
    }

    /// Discovery or a refreshed profile may remove the focused trigger without a local click.
    pub(super) fn restore_device_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        if (self.devices.trigger.is_focused(window) || self.devices.refresh.is_focused(window))
            && (self.page != Page::Encoding
                || self.editor.pending()
                || self.editor.snapshot.probing
                || !self.invalid.is_empty()
                || self
                    .editor
                    .editing_encoding()
                    .is_ok_and(|e| !supports_device_selection(e.encoder))
                || self
                    .editor
                    .current()
                    .is_none_or(|t| t.platform == Platform::Chzzk && self.editor.active(&t.id)))
        {
            self.focus.focus(window, cx);
        }
    }

    pub(super) fn dismiss_devices(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.devices.clear();
        self.devices.trigger.focus(window, cx);
        cx.notify();
    }

    pub(super) fn check_devices(&mut self) {
        if self
            .devices
            .menu
            .as_ref()
            .is_some_and(|menu| !menu.current(&self.editor))
        {
            self.devices.clear();
            self.error = Some(tr("settings.gpu.changed").into());
        }
    }

    fn choose_gpu(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.devices.menu.take() else {
            return;
        };
        if self.page == Page::Encoding
            && self.invalid.is_empty()
            && self.confirm.is_none()
            && self.transfer.is_none()
        {
            self.error = menu.choose(&mut self.editor, index).err();
            if self.error.is_none() {
                self.editor.status.clear();
                self.clear_fields();
            }
        }
        self.devices.trigger.focus(window, cx);
        cx.notify();
    }

    pub(super) fn device_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.confirm.is_some() || self.transfer.is_some() || self.page != Page::Encoding {
            return false;
        }
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        if modifiers.modified()
            && !(key == "tab" && modifiers.shift && modifiers.number_of_modifiers() == 1)
        {
            if self.devices.is_open()
                && modifiers.secondary(cx)
                && matches!(key, "w" | "s" | "n" | "1" | "2" | "3" | "4")
            {
                self.dismiss_devices(window, cx);
            }
            return false;
        }
        if let Some(menu) = &mut self.devices.menu {
            match key {
                "up" => menu.step(-1),
                "down" => menu.step(1),
                "home" => menu.set_active(0),
                "end" => menu.set_active(menu.rows.len()),
                "enter" | "space" if !event.is_held => {
                    if let Some(index) = menu.active {
                        self.choose_gpu(index, window, cx);
                    }
                }
                "escape" => self.dismiss_devices(window, cx),
                "tab" => {
                    self.dismiss_devices(window, cx);
                    if event.keystroke.modifiers.shift {
                        window.focus_prev(cx);
                    } else {
                        window.focus_next(cx);
                    }
                }
                _ => {}
            }
        } else if self.devices.trigger.is_focused(window)
            && matches!(key, "down" | "up")
            && !event.is_held
        {
            self.dispatch(Action::OpenDevices, window, cx);
            if let Some(menu) = &mut self.devices.menu {
                menu.step(if key == "down" { 1 } else { -1 });
            }
        } else {
            return false;
        }
        window.prevent_default();
        cx.stop_propagation();
        cx.notify();
        true
    }

    pub(super) fn device_selector(
        &self,
        encoding: &Encoding,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let title = tr("settings.encoding.device");
        if !supports_device_selection(encoding.encoder) {
            let legacy = encoding.device.is_some();
            let message = if legacy {
                tr("settings.gpu.managed_legacy")
            } else {
                tr("settings.gpu.managed")
            };
            return components::labelled(
                title,
                caption(theme, message).when(legacy, |el| el.text_color(theme.warn)),
            );
        }
        let available = self.editor.device_choices();
        let selected = selected_index(encoding, &available);
        let busy = self.editor.snapshot.probing;
        let enabled = !busy && !self.editor.pending() && self.invalid.is_empty();
        let shown = selected.map_or_else(
            || {
                if busy {
                    tr("settings.gpu.checking")
                } else {
                    tr("settings.gpu.unavailable")
                }
                .to_owned()
            },
            |index| display_name(&available, index),
        );
        let open = self.devices.is_open();
        let label = trf("settings.gpu.current", &[("model", &shown)]);
        let chevron=gpui::svg().data(br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16"><path d="m3 6 5 5 5-5" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/></svg>"#)
            .size(px(15.)).flex_none().text_color(theme.muted);
        let trigger = components::control(cx, theme, Action::OpenDevices, label, enabled)
            .role(Role::ComboBox)
            .aria_expanded(open)
            .when(enabled, |el| {
                el.track_focus(&self.devices.trigger)
                    .hover(move |s| s.bg(theme.control_hover))
            })
            .flex_1()
            .min_w(px(0.))
            .h(px(36.))
            .px(px(11.))
            .bg(theme.control)
            .border_1()
            .border_color(if open {
                theme.accent
            } else {
                theme.muted.opacity(0.32)
            })
            .text_color(if enabled { theme.text } else { theme.muted })
            .child(plain_title(shown).flex_1())
            .child(chevron);
        let refresh = button(
            cx,
            theme,
            Action::RefreshDevices,
            if busy {
                tr("settings.gpu.checking")
            } else {
                tr("settings.gpu.refresh")
            },
            if enabled {
                Style::Normal
            } else {
                Style::Disabled
            },
        );
        let refresh = refresh.when(enabled, |el| el.track_focus(&self.devices.refresh));
        let anchor = self.devices.bounds.clone();
        let controls = row()
            .flex_nowrap()
            .w_full()
            .on_children_prepainted(move |bounds, _, _| {
                if let Some(trigger) = bounds.first() {
                    anchor.set(*trigger);
                }
            })
            .child(trigger)
            .child(refresh);
        let mut field = stack().gap(px(5.)).child(controls);
        if selected.is_none() && !busy {
            field = field.child(caption(theme, tr("settings.gpu.reselect")).text_color(theme.warn));
        } else if available.is_empty() && !busy {
            field = field.child(caption(theme, tr("settings.gpu.none")));
        }
        components::labelled(title, field)
    }

    pub(super) fn device_overlay(
        &self,
        body: Div,
        window: &Window,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(menu) = &self.devices.menu else {
            return body;
        };
        let bounds = self.devices.bounds.get();
        let viewport = window.viewport_size();
        let width = bounds
            .size
            .width
            .max(px(310.))
            .min(viewport.width - px(24.));
        let room = bounds.top().max(viewport.height - bounds.bottom()) - px(16.);
        let opening = self.devices.opening;
        let visible = ((room - px(10.)) / px(ROW_HEIGHT)).floor().clamp(2., 6.);
        let count = (menu.rows.len() + 1) as f32;
        let height = px(ROW_HEIGHT * count.min(visible) + 10.);
        let mut options = div()
            .id("gpu-options")
            .role(Role::ListBox)
            .aria_label(tr("settings.encoding.device"))
            .track_focus(&self.devices.list)
            .tab_stop(false)
            .size_full()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&menu.scroll);
        for index in 0..=menu.rows.len() {
            let name = display_name(&menu.rows, index);
            let backend = if index == 0 {
                tr("settings.gpu.default")
            } else {
                menu.rows
                    .get(index - 1)
                    .map_or("", |card| components::encoder_name(card.encoder))
            };
            let current = menu.selected == Some(index);
            let highlighted = menu.active == Some(index);
            let ink = if highlighted {
                theme.accent
            } else {
                theme.text
            };
            let entry = div()
                .id(("gpu-option", index))
                .role(Role::ListBoxOption)
                .aria_label(format!("{name} · {backend}"))
                .aria_selected(current)
                .when(highlighted, |el| {
                    el.aria_active_descendant().bg(theme.selected)
                })
                .flex()
                .flex_row()
                .items_center()
                .gap(px(9.))
                .flex_none()
                .rounded(px(theme.metrics.control_radius))
                .h(px(ROW_HEIGHT))
                .px(px(10.))
                .cursor_pointer()
                .when(!highlighted, |el| {
                    el.hover(move |s| s.bg(theme.control_hover))
                })
                .child(
                    stack()
                        .gap(px(0.))
                        .flex_1()
                        .min_w(px(0.))
                        .child(
                            plain_title(name)
                                .font_weight(FontWeight::MEDIUM)
                                .text_size(px(13.))
                                .line_height(px(18.))
                                .text_color(ink),
                        )
                        .child(
                            caption(theme, backend)
                                .text_size(px(12.))
                                .line_height(px(16.)),
                        ),
                )
                .child(div().size(px(17.)).flex_none().when(current, |el| {
                    el.child(Icon::Checked.glyph(17., theme.accent))
                }))
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    if this.devices.opening == opening
                        && !event.is_secondary()
                        && !event.is_middle_click()
                        && event.click_count() <= 1
                    {
                        this.choose_gpu(index, window, cx);
                    }
                }));
            options = options.child(entry);
        }
        let popup = div()
            .id(("gpu-popup", opening))
            .relative()
            .occlude()
            .w(width)
            .h(height)
            .bg(theme.panel)
            .p(px(4.))
            .rounded(px(theme.metrics.panel_radius))
            .border_1()
            .border_color(theme.panel_border)
            .shadow(theme.panel_shadows())
            .on_mouse_down_out(cx.listener(move |this, _, window, cx| {
                if this.devices.opening != opening {
                    return;
                }
                this.dismiss_devices(window, cx);
                window.prevent_default();
                cx.stop_propagation();
            }))
            .child(options)
            .when(count > visible, |popup| {
                let scroll = menu.scroll.clone();
                popup.child(
                    gpui::canvas(
                        |_, _, _| (),
                        move |mut bounds, _, window, _| {
                            let max = scroll.max_offset().y;
                            if max <= px(0.) {
                                return;
                            }
                            let length = bounds.size.height;
                            bounds.size.height = (length * (visible / count)).max(px(20.));
                            bounds.origin.y += (length - bounds.size.height)
                                * (-scroll.offset().y / max).clamp(0., 1.);
                            window.paint_quad(
                                gpui::fill(bounds, theme.muted.opacity(0.58)).corner_radii(px(1.5)),
                            );
                        },
                    )
                    .absolute()
                    .right(px(3.))
                    .top(px(7.))
                    .bottom(px(7.))
                    .w(px(3.)),
                )
            });
        let placement = anchored()
            .attach(bounds, Anchor::BottomLeft)
            .offset(point(px(0.), px(5.)))
            .snap_to_window_with_margin(px(8.))
            .child(popup);
        // A single overlay outside the scrolling editor keeps focus and pointer events in the menu.
        body.child(div().absolute().inset_0().occlude().child(placement))
    }
}

#[cfg(test)]
#[path = "../../../../../tests/settings/device_menu.rs"]
mod tests;
