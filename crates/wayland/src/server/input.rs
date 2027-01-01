//! One seat for all connections. Only the focus owner can send key events.
//! Pointer hover is independent except during drags and popup grabs.
use super::*;

impl Server {
    pub(super) fn sync_input(&mut self) {
        // A menu or subsurface can leave the input tree without its
        // toplevel losing focus. Preserve a grab on a still-visible
        // parent, including the press that just opened a menu.
        let owner = if self.buttons.is_empty() {
            self.hovering
        } else {
            self.focused
        };
        if let Some(id) = owner
            && let Some(window) = self.windows.get(&id)
            && (window.tree.dirty || self.pending.windows.contains_key(&id))
            && let Some(surface) = self.seat.get_pointer().unwrap().current_focus()
            && !window.tree.presented(&surface)
        {
            self.cancel_buttons();
            self.leave();
        }

        let target = self
            .focused
            .and_then(|id| self.windows.get(&id))
            .filter(|w| w.mapped())
            .and_then(|w| match w.x11() {
                Some(window) => Some(x11::Focus::X11(window.clone())),
                None => (w.popups.keyboard(&w.tree))
                    .or_else(|| w.root().cloned())
                    .map(x11::Focus::Wayland),
            });
        let keyboard = self.seat.get_keyboard().unwrap();
        if keyboard.current_focus() != target {
            keyboard.set_focus(self, target, SERIAL_COUNTER.next_serial());
        }
    }
    pub(super) fn leave(&mut self) {
        self.hovering = None;
        let pointer = self.seat.get_pointer().unwrap();
        let event = MotionEvent {
            location: pointer.current_location(),
            serial: SERIAL_COUNTER.next_serial(),
            time: self.time(),
        };
        pointer.motion(self, None, &event);
        pointer.frame(self);
    }
    pub(super) fn release_input(&mut self) {
        self.serials.clear();
        let time = self.time();
        let keyboard = self.seat.get_keyboard().unwrap();
        for key in keyboard.pressed_keys() {
            keyboard.input::<(), _>(
                self,
                key,
                KeyState::Released,
                SERIAL_COUNTER.next_serial(),
                time,
                |_, _, _| FilterResult::Forward,
            );
        }
        self.cancel_buttons();
    }

    fn cancel_buttons(&mut self) {
        if self.buttons.is_empty() {
            return;
        }
        self.primary = None;
        let pointer = self.seat.get_pointer().unwrap();
        let time = self.time();
        for (code, token) in std::mem::take(&mut self.buttons) {
            self.pending.cancelled_presses.insert(token);
            pointer.button(
                self,
                &ButtonEvent {
                    button: code,
                    state: ButtonState::Released,
                    serial: SERIAL_COUNTER.next_serial(),
                    time,
                },
            );
            pointer.frame(self);
        }
    }
    pub(super) fn focus(&mut self, next: Option<WindowId>) {
        if self.focused == next {
            return;
        }
        self.release_input();
        if let Some(old) = self.focused.take()
            && let Some(w) = self.windows.get_mut(&old)
        {
            w.popups.dismiss(&mut w.tree);
            w.configure(false);
        }
        self.focused = next;
        if let Some(id) = next
            && let Some(w) = self.windows.get(&id)
        {
            w.configure(true);
        }
        self.sync_input();
    }

    fn remember(&mut self, serial: Serial) {
        if self.serials.len() >= 8 {
            self.serials.pop_front();
        }
        self.serials.push_back(serial);
    }
    pub(super) fn window_drag(
        &mut self,
        top: ToplevelSurface,
        seat: WlSeat,
        serial: Serial,
        kind: Drag,
    ) {
        let pointer = self.seat.get_pointer().unwrap();
        if self.primary == Some(serial)
            && pointer.has_grab(serial)
            && self.seat.owns(&seat)
            && let Some(id) = self.toplevel_id(&top)
        {
            self.drag(id, kind);
        }
    }
    /// Let the host move or resize a window with the press that it just got.
    pub(super) fn drag(&mut self, id: WindowId, kind: Drag) {
        if self.primary.is_some()
            && self.buttons.len() == 1
            && let Some(&token) = self.buttons.get(&0x110)
            && self.focused == Some(id)
            && self.hovering == Some(id)
            && let Some(surface) = self.seat.get_pointer().unwrap().current_focus()
            && let Some(root) = self.windows[&id].root()
            && belongs_to(surface, root)
        {
            self.primary = None;
            self.pending.drag = Some((id, token, kind));
        }
    }

    fn accepts_press(&mut self, id: WindowId, code: u32) -> bool {
        if self.focused != Some(id) || self.hovering != Some(id) || self.buttons.contains_key(&code)
        {
            return false;
        }
        let target = self.seat.get_pointer().unwrap().current_focus();
        let window = self.windows.get_mut(&id).unwrap();
        if window.popups.outside_grab(target.as_ref()) {
            window.popups.dismiss(&mut window.tree);
            self.sync_input();
            return false;
        }
        target.is_some()
    }

    pub(super) fn input(&mut self, id: WindowId, event: Input, press: Option<PressId>) {
        if !self
            .windows
            .get(&id)
            .is_some_and(|w| w.visible && (matches!(event, Input::Focus(_)) || w.mapped()))
        {
            self.pending.cancelled_presses.extend(press);
            return;
        }
        let serial = SERIAL_COUNTER.next_serial();
        let time = self.time();
        let pointer = self.seat.get_pointer().unwrap();
        let focused = self.focused == Some(id);
        match event {
            Input::Focus(true) => self.focus(Some(id)),
            Input::Focus(false) if focused => self.focus(None),
            Input::Key { code, down } if focused => {
                let w = self.windows.get_mut(&id).unwrap();
                if code == 1 && down && w.popups.dismiss_top(&mut w.tree) {
                    self.sync_input();
                    return;
                }
                let keyboard = self.seat.get_keyboard().unwrap();
                let key = (code + 8).into();
                if !down && !keyboard.pressed_keys().contains(&key) {
                    return;
                }
                self.remember(serial);
                keyboard.input::<(), _>(
                    self,
                    key,
                    if down {
                        KeyState::Pressed
                    } else {
                        KeyState::Released
                    },
                    serial,
                    time,
                    |_, _, _| FilterResult::Forward,
                );
            }
            Input::Motion(x, y) => {
                if !focused && !self.buttons.is_empty() {
                    return;
                }
                if self.hovering.replace(id) != Some(id) {
                    self.raise_x11(id);
                }
                let target = self.windows[&id].tree.hit(x, y);
                pointer.motion(
                    self,
                    target,
                    &MotionEvent {
                        location: (x, y).into(),
                        serial,
                        time,
                    },
                );
                pointer.frame(self);
            }
            Input::Leave if self.hovering == Some(id) => self.leave(),
            Input::Button { code, down } => {
                if let Some(token) = press {
                    if !self.accepts_press(id, code) {
                        self.pending.cancelled_presses.insert(token);
                        return;
                    }
                    self.buttons.insert(code, token);
                } else if !focused || self.buttons.remove(&code).is_none() {
                    return;
                }
                if code == 0x110 {
                    self.primary = down.then_some(serial);
                }
                self.remember(serial);
                pointer.button(
                    self,
                    &ButtonEvent {
                        button: code,
                        state: if down {
                            ButtonState::Pressed
                        } else {
                            ButtonState::Released
                        },
                        serial,
                        time,
                    },
                );
                pointer.frame(self);
            }
            Input::Axis(x, y) if self.hovering == Some(id) => {
                let mut axis = AxisFrame::new(time).source(AxisSource::Wheel);
                if x != 0. {
                    axis = axis.value(Axis::Horizontal, x);
                }
                if y != 0. {
                    axis = axis.value(Axis::Vertical, y);
                }
                pointer.axis(self, axis);
                pointer.frame(self);
            }
            _ => {}
        }
    }
}
