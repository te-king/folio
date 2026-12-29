//! Calendar data outlives all temporary interface layers.
use anyhow::{Result, ensure};
use chrono::{Datelike, Duration, Months, NaiveDate};
pub type Date = NaiveDate;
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
#[derive(Clone, Debug)]
pub struct Event {
    pub title: String,
    pub group: Group,
    pub slot: Slot,
}
pub struct Calendar {
    pub date: Date,
    pub today: Date,
    pub view: View,
    pub visible: [bool; 3],
    pub events: Vec<Event>,
    pub query: String,
}
fn monday(d: Date) -> Date {
    d - Duration::days(d.weekday().num_days_from_monday().into())
}
impl Calendar {
    pub fn example(today: Date) -> Self {
        let mut app = Self {
            date: today,
            today,
            view: View::Week,
            visible: [true, true, false],
            events: vec![],
            query: String::new(),
        };
        for (offset, hour, title, group) in [
            (0, 10, "Design review", Group::Personal),
            (2, 13, "Team sync", Group::Work),
            (1, 11, "Print proofs", Group::Studio),
        ] {
            app.events.push(Event {
                slot: Slot {
                    date: monday(today) + Duration::days(offset),
                    hour,
                    duration: 1,
                },
                group,
                title: title.into(),
            })
        }
        app
    }
    pub fn navigate(&mut self, step: i32) {
        let next = match self.view {
            View::Day | View::Week => self.date.checked_add_signed(Duration::days(
                i64::from(step) * if self.view == View::Day { 1 } else { 7 },
            )),
            View::Month => {
                if step < 0 {
                    self.date.checked_sub_months(Months::new(1))
                } else {
                    self.date.checked_add_months(Months::new(1))
                }
            }
        };
        if let Some(d) = next.filter(|d| (1..=9999).contains(&d.year())) {
            self.date = d
        }
    }
    pub fn days(&self) -> Vec<Date> {
        let (d, n) = match self.view {
            View::Day => (self.date, 1),
            View::Week => (monday(self.date), 5),
            View::Month => (monday(self.date.with_day(1).unwrap()), 42),
        };
        (0..n).map(|i| d + Duration::days(i)).collect()
    }
    pub fn visible_events(&self) -> impl Iterator<Item = &Event> {
        self.events
            .iter()
            .filter(|e| self.visible[e.group as usize])
    }
    pub fn matches(&self, e: &Event) -> bool {
        e.title.to_lowercase().contains(&self.query.to_lowercase())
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
                if self.events.iter().any(|e| e.slot.overlaps(slot)) {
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
            !self.events.iter().any(|e| e.slot.overlaps(s)),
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
