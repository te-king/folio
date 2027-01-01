//! The dock clock shows local time and changes on the minute.
use jiff::ZonedDateTime;
use std::{thread, time::Duration};

pub fn label(now: &ZonedDateTime) -> String {
    now.strftime("%a %H:%M").to_string()
}

fn until_next_minute(now: &ZonedDateTime) -> Duration {
    let elapsed = Duration::new(now.second() as u64, now.subsec_nanosecond() as u32);
    Duration::from_secs(60).saturating_sub(elapsed)
}

/// Call `tick` after each minute boundary until it returns false.
pub fn start(mut tick: impl FnMut() -> bool + Send + 'static) {
    thread::spawn(move || {
        loop {
            thread::sleep(until_next_minute(&ZonedDateTime::now()));
            if !tick() {
                break;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_is_local_time_and_ticks_land_on_the_minute() {
        let now: ZonedDateTime = "2027-03-01T09:04:12.25+00:00[UTC]".parse().unwrap();
        assert_eq!(label(&now), "Mon 09:04");
        let wait = until_next_minute(&now);
        assert_eq!(wait, Duration::from_millis(47_750));
        let start: ZonedDateTime = "2027-03-01T09:05:00+00:00[UTC]".parse().unwrap();
        assert_eq!(until_next_minute(&start), Duration::from_secs(60));
    }
}
