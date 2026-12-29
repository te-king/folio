use super::*;
use crate::model::{END, FIRST, hour};
pub(super) fn paint(u: &mut Ui, r: Rect, data: &Calendar, blocks: &[Slot]) {
    let month = data.view == View::Month;
    let dates = data.days();
    let narrow = r.width() < 445.;
    let pad = if narrow { 5. } else { 14. };
    let hours = if month {
        0.
    } else if narrow {
        38.
    } else {
        64.
    };
    let head = if r.height() < 350. { 28. } else { 49. };
    let cols = if month { 7 } else { dates.len() };
    let rows = if month { 6 } else { usize::from(END - FIRST) };
    let body = Rect::new(r.x0 + pad + hours, r.y0 + head, r.x1 - pad, r.y1 - pad);
    let cw = body.width() / cols as f64;
    let rh = body.height() / rows as f64;
    for (i, &d) in dates.iter().take(cols).enumerate() {
        let b = rect(body.x0 + cw * i as f64, r.y0, cw, head);
        let format = if month {
            "%a"
        } else if cw < 74. {
            "%a %d"
        } else {
            "%a %-d"
        };
        u.centered(
            b,
            &d.strftime(format).to_string(),
            if cw < 76. { 11 } else { 15 },
            false,
            if !month && d == data.today {
                0xbf5351
            } else {
                INK
            },
        );
        if !month {
            u.button(b, &d.to_string(), Action::Day(d))
        }
    }
    for i in 0..rows {
        let y = body.y0 + rh * i as f64;
        if !month {
            u.centered(
                rect(r.x0 + pad, y - 10., hours - 4., 20.),
                &hour(FIRST + i as u8),
                if narrow { 10 } else { 12 },
                false,
                SOFT,
            )
        }
        for j in 0..cols {
            let Some(&date) = dates.get(if month { i * cols + j } else { j }) else {
                continue;
            };
            let b = rect(body.x0 + cw * j as f64, y, cw, rh);
            let hour = FIRST + i as u8;
            let free = blocks.iter().find(|s| {
                s.date == date && (month || (s.hour..s.hour + s.duration).contains(&hour))
            });
            if let Some(gap) = free {
                u.c.fill(b, 0., rgb(0xedf8f5));
                if !month {
                    u.c.fill(
                        rect(
                            b.x0 + 1.,
                            y + if hour == gap.hour { 2. } else { 0. },
                            2.,
                            rh - 2.,
                        ),
                        0.,
                        rgb(0x69ba9d),
                    )
                }
            }
            u.c.fill(rect(b.x0, y, cw, 1.), 0., rgb(LINE));
            u.c.fill(rect(b.x0, y, 1., rh), 0., rgb(LINE));
            if month {
                u.button(b, &date.to_string(), Action::Day(date));
                u.centered(
                    rect(b.x0, y, cw, rh.min(24.)),
                    &date.day().to_string(),
                    12,
                    date == data.today,
                    if date.month() != data.date.month() {
                        0x969cb6
                    } else {
                        INK
                    },
                );

                for (count, event) in data
                    .visible_events()
                    .filter(|e| e.slot.date == date && data.matches(e))
                    .enumerate()
                {
                    if count < 3 {
                        u.c.dot(
                            Point::new(b.center().x + count as f64 * 7., b.y1 - 6.),
                            2.7,
                            rgb(color(event.group)),
                        )
                    }
                    if count == 0 && rh > 52. && cw > 85. {
                        u.text(
                            rect(b.x0 + 5., y + 23., cw - 9., 18.),
                            &event.title,
                            11,
                            false,
                            INK,
                        )
                    }
                }
            } else {
                u.hit(
                    b,
                    Action::New(Slot {
                        date,
                        hour,
                        duration: 1,
                    }),
                )
            }
        }
    }
    if month {
        return;
    }
    for (id, e) in data.events.iter().enumerate() {
        if !data.visible[e.group as usize] || !data.matches(e) {
            continue;
        }
        let Some(j) = dates.iter().position(|d| *d == e.slot.date) else {
            continue;
        };
        let b = inset(
            rect(
                body.x0 + cw * j as f64,
                body.y0 + rh * f64::from(e.slot.hour - FIRST),
                cw,
                rh * f64::from(e.slot.duration),
            ),
            1.,
        );
        let fg = color(e.group);
        u.c.fill(b, 6., rgb(WHITE));
        u.c.fill(b, 6., rgba(fg, 64));
        u.c.fill(rect(b.x0, b.y0, 4., b.height()), 2., rgb(fg));
        u.button(
            b,
            &format!("{}, {}, {}", e.title, e.slot.date, e.slot.label()),
            Action::Inspect(id),
        );
        let size = if cw < 110. { 11 } else { 13 };
        let show_time = b.height() > 40. && cw > 112.;
        let h = if show_time {
            b.height() * 0.55
        } else {
            b.height()
        };
        let area = rect(b.x0 + 8., b.y0, b.width() - 11., h);
        if cw < 95.
            && h >= 32.
            && let Some((a, b)) = e.title.split_once(' ')
        {
            let lines = split(area, true, &[None, None]);
            u.text(lines[0], a, size, true, INK);
            u.text(lines[1], b, size, true, INK)
        } else {
            u.text(area, &e.title, size, true, INK)
        }
        if show_time {
            u.text(
                rect(b.x0 + 8., b.y0 + h - 3., b.width() - 10., b.height() - h),
                &e.slot.label(),
                11,
                false,
                SOFT,
            )
        }
    }
}
