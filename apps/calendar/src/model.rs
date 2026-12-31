//! Calendar data outlives all temporary interface layers.
use anyhow::{Result, ensure};
use jiff::ToSpan;
pub use jiff::civil::Date;
pub const FIRST: u8 = 9;
pub const END: u8 = 17;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Day,
    Week,
    Month,
}
impl View {
    pub fn name(self) -> &'static str {
        match self {
            Self::Day => "Day",
            Self::Week => "Week",
            Self::Month => "Month",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Work,
    Personal,
    Studio,
}
impl Group {
    pub const ALL: [Self; 3] = [Self::Work, Self::Personal, Self::Studio];
    pub fn name(self) -> &'static str {
        match self {
            Self::Work => "Work",
            Self::Personal => "Personal",
            Self::Studio => "Studio",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub date: Date,
    pub hour: u8,
    pub duration: u8,
}
impl Slot {
    /// A slot is a civil date, starting hour and duration, independent of view.
    pub fn key(self) -> u64 {
        let date = (u64::from(self.date.year() as u16) << 16)
            | (self.date.month() as u64) << 8
            | self.date.day() as u64;
        (date << 16) | u64::from(self.hour) << 8 | u64::from(self.duration)
    }
    fn overlaps(self, other: Self) -> bool {
        self.date == other.date
            && self.hour < other.hour + other.duration
            && other.hour < self.hour + self.duration
    }
    pub fn label(self) -> String {
        format!("{} – {}", hour(self.hour), hour(self.hour + self.duration))
    }
}
pub fn hour(h: u8) -> String {
    format!("{} {}", (h - 1) % 12 + 1, if h < 12 { "AM" } else { "PM" })
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventId(pub u64);
#[derive(Debug)]
pub struct Event {
    pub id: EventId,
    pub title: String,
    pub group: Group,
    pub slot: Slot,
}
impl Event {
    pub fn new(title: String, group: Group, slot: Slot) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = EventId(NEXT.fetch_add(1, Ordering::Relaxed));
        Self {
            id,
            title,
            group,
            slot,
        }
    }
}
pub struct Calendar {
    pub date: Date,
    pub today: Date,
    pub view: View,
    pub visible: [bool; 3],
    pub events: Vec<Event>,
    initial_events: Vec<EventId>,
    pub query: String,
}
fn monday(d: Date) -> Date {
    d - d.weekday().to_monday_zero_offset().days()
}
impl Calendar {
    pub fn example(today: Date) -> Self {
        let mut app = Self {
            date: today,
            today,
            view: View::Week,
            visible: [true, true, false],
            events: vec![],
            initial_events: vec![],
            query: String::new(),
        };
        for (offset, hour, title, group) in [
            (0_i32, 10, "Design review", Group::Personal),
            (2, 13, "Team sync", Group::Work),
            (1, 11, "Print proofs", Group::Studio),
        ] {
            app.events.push(Event::new(
                title.into(),
                group,
                Slot {
                    date: monday(today) + offset.days(),
                    hour,
                    duration: 1,
                },
            ));
        }
        app.initial_events = app.events.iter().map(|event| event.id).collect();
        app
    }

    /// Events are added and removed in memory. Removing a new event again
    /// restores the original collection, even after navigating to another date.
    pub fn has_event_changes(&self) -> bool {
        self.events
            .iter()
            .map(|event| event.id)
            .ne(self.initial_events.iter().copied())
    }

    pub fn event(&self, id: EventId) -> Option<&Event> {
        self.events.iter().find(|e| e.id == id)
    }
    pub fn remove(&mut self, id: EventId) {
        self.events.retain(|e| e.id != id);
    }
    pub fn navigate(&mut self, step: i32) {
        let span = match self.view {
            View::Day => step.days(),
            View::Week => step.weeks(),
            View::Month => step.months(),
        };
        if let Ok(date) = self.date.checked_add(span)
            && date.year() >= 1
        {
            self.date = date;
        }
    }
    pub fn days(&self) -> Vec<Date> {
        let (start, count) = match self.view {
            View::Day => (self.date, 1),
            View::Week => (monday(self.date), 5),
            View::Month => (monday(self.date.first_of_month()), 42),
        };
        // December 9999 ends partway through the last six-week grid.
        // Only real dates may be clicked or offered as free time.
        (0..count)
            .map_while(|i: i32| start.checked_add(i.days()).ok())
            .collect()
    }
    pub fn visible_events(&self) -> impl Iterator<Item = &Event> {
        self.events
            .iter()
            .filter(|e| self.visible[e.group as usize])
    }
    pub fn matches(&self, e: &Event) -> bool {
        self.query.is_empty() || e.title.to_lowercase().contains(&self.query.to_lowercase())
    }
    pub fn is_free(&self, slot: Slot) -> bool {
        !self.events.iter().any(|e| e.slot.overlaps(slot))
    }
    pub fn next_free_hour(&self) -> Option<Slot> {
        let days = self.days();
        let split = days.partition_point(|&day| day < self.date);
        days[split..]
            .iter()
            .chain(&days[..split])
            .find_map(|&date| {
                (FIRST..END)
                    .map(|hour| Slot {
                        date,
                        hour,
                        duration: 1,
                    })
                    .find(|s| self.is_free(*s))
            })
    }
    pub fn gaps(&self) -> Vec<Slot> {
        let mut free = vec![];
        for date in self.days() {
            if self.view == View::Month && date.month() != self.date.month() {
                continue;
            }
            let mut hour = FIRST;
            while hour + 2 <= END {
                let slot = Slot {
                    date,
                    hour,
                    duration: 2,
                };
                // Visibility controls drawing only. A hidden meeting still blocks time.
                if !self.is_free(slot) {
                    hour += 1
                } else {
                    free.push(slot);
                    hour += 2
                }
            }
        }
        free
    }
    pub fn add(&mut self, event: Event) -> Result<()> {
        let s = event.slot;
        ensure!(!event.title.trim().is_empty(), "Enter an event name");
        ensure!(
            (FIRST..END).contains(&s.hour) && s.duration > 0 && s.duration <= END - s.hour,
            "Outside calendar hours"
        );
        ensure!(
            self.is_free(s),
            "Time already booked, including hidden calendars"
        );
        self.visible[event.group as usize] = true;
        self.query.clear();
        self.date = s.date;
        if !self.days().contains(&s.date) {
            self.view = View::Day
        }
        self.events.push(event);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn session_changes_follow_event_identity() {
        let mut c = Calendar::example("2026-05-13".parse().unwrap());
        c.navigate(1);
        assert!(!c.has_event_changes());
        let event = Event::new("Walk".into(), Group::Personal, c.next_free_hour().unwrap());
        let id = event.id;
        c.add(event).unwrap();
        assert!(c.has_event_changes());
        c.remove(id);
        assert!(!c.has_event_changes());
        c.remove(c.events[0].id);
        assert!(c.has_event_changes());
    }

    #[test]
    fn hidden_appointments_still_block_gaps_and_bookings() {
        let mut c = Calendar::example("2026-05-13".parse().unwrap());
        let slot = c.events[2].slot;
        assert!(!c.visible[Group::Studio as usize]);
        assert_eq!(c.gaps().len(), 17);
        assert!(c.gaps().iter().all(|s| !s.overlaps(slot)));
        assert!(
            c.add(Event::new("Overlap".into(), Group::Work, slot))
                .is_err()
        );
        let gap = c.gaps()[0];
        c.add(Event::new("Read".into(), Group::Work, gap)).unwrap();
        assert!(!c.gaps().contains(&gap));
    }
    #[test]
    fn end_of_range_navigation_is_bounded() {
        let mut c = Calendar::example("9999-12-31".parse().unwrap());
        c.view = View::Month;
        c.navigate(1);
        assert_eq!(c.date, c.today);
        assert_eq!(c.days().last(), Some(&c.today));
    }
}
