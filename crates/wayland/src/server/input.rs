//! One seat for all connections. Only the focus owner can send key events.
//! Pointer hover is independent except during drags and popup grabs.
use super::*;

impl Server {
    pub(super) fn sync_keyboard(&mut self) {
        let target = self
            .focused
            .and_then(|id| self.windows.get(&id))
            .and_then(|w| {
                w.popups
                    .keyboard(&w.tree)
                    .or_else(|| w.root().filter(|r| w.tree.mapped(r)).cloned())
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
    pub(super) fn focus(&mut self, next: Option<WindowId>) {
        if self.focused == next {
            return;
        }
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
        let pointer = self.seat.get_pointer().unwrap();
        for code in std::mem::take(&mut self.buttons) {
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
        if let Some(old) = self.focused.take()
            && let Some(w) = self.windows.get_mut(&old)
        {
            w.popups.dismiss(&mut w.tree);
            w.configure(false);
        }
        self.serials.clear();
        self.primary = None;
        self.focused = next;
        if let Some(id) = next
            && let Some(w) = self.windows.get(&id)
        {
            w.configure(true);
        }
        self.sync_keyboard();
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
        kind: WindowDrag,
    ) {
        let pointer = self.seat.get_pointer().unwrap();
        if let Some((pressed, token)) = self.primary
            && pressed == serial
            && pointer.has_grab(serial)
            && self.seat.owns(&seat)
            && self.buttons == [0x110]
            && let Some(id) = self.owner(top.wl_surface())
            && self.focused == Some(id)
            && self.hovering == Some(id)
            && let Some(surface) = pointer.current_focus()
            && belongs_to(surface, top.wl_surface())
        {
            self.primary = None;
            self.mailbox.publish(|c| c.drag = Some((id, token, kind)));
        }
    }

    pub(super) fn input(&mut self, id: WindowId, event: Input, press: Option<PressId>) {
        if !self.windows.get(&id).is_some_and(|w| w.visible) {
            return;
        }
        let serial = SERIAL_COUNTER.next_serial();
        let time = self.time();
        let pointer = self.seat.get_pointer().unwrap();
        let keyboard = self.seat.get_keyboard().unwrap();
        let focused = self.focused == Some(id);
        match event {
            Input::Focus(true) => self.focus(Some(id)),
            Input::Focus(false) if focused => self.focus(None),
            Input::Key { code, down } if focused => {
                let w = self.windows.get_mut(&id).unwrap();
                if code == 1 && down && w.popups.dismiss_top(&mut w.tree) {
                    self.sync_keyboard();
                    return;
                }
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
                self.hovering = Some(id);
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
            Input::Button { code, down } if focused => {
                if down {
                    if self.hovering != Some(id) || self.buttons.contains(&code) {
                        return;
                    }
                    let w = self.windows.get_mut(&id).unwrap();
                    if w.popups.outside_grab(pointer.current_focus().as_ref()) {
                        w.popups.dismiss(&mut w.tree);
                        self.sync_keyboard();
                        return;
                    }
                    self.buttons.push(code);
                } else if let Some(i) = self.buttons.iter().position(|&b| b == code) {
                    self.buttons.swap_remove(i);
                } else {
                    return;
                }
                if code == 0x110 {
                    self.primary = press.map(|token| (serial, token));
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
