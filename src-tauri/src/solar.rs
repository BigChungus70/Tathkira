use serde::Serialize;

const MS_PER_DAY: i64 = 86_400_000;

#[derive(Debug, Clone, Serialize)]
pub struct SolarEvent {
    pub mode: String,
    pub at_ms: i64,
    pub approximate: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct AthkarSchedule {
    pub morning: SolarEvent,
    pub evening: SolarEvent,
    pub current: SolarEvent,
}

fn floor_div(dividend: i64, divisor: i64) -> i64 {
    let quotient = dividend / divisor;
    let remainder = dividend % divisor;
    if remainder != 0 && ((remainder < 0) != (divisor < 0)) {
        quotient - 1
    } else {
        quotient
    }
}

fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let year = year - i32::from(month <= 2);
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month_prime = month as i32 + if month > 2 { -3 } else { 9 };
    let day_of_year = (153 * month_prime + 2) / 5 + day as i32 - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    i64::from(era * 146_097 + day_of_era - 719_468)
}

fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let days = days + 719_468;
    let era = if days >= 0 { days } else { days - 146_096 } / 146_097;
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year: i64 = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    (year as i32, month as u32, day as u32)
}

fn normalize_degrees(value: f64) -> f64 {
    value.rem_euclid(360.0)
}

fn normalize_signed_degrees(value: f64) -> f64 {
    let normalized = normalize_degrees(value);
    if normalized > 180.0 {
        normalized - 360.0
    } else {
        normalized
    }
}

fn solar_terms(julian_day: f64) -> (f64, f64) {
    let centuries = julian_day - 2_451_545.0;
    let mean_longitude = normalize_degrees(280.460 + 0.9856474 * centuries);
    let mean_anomaly = normalize_degrees(357.528 + 0.9856003 * centuries).to_radians();
    let ecliptic_longitude = normalize_degrees(
        mean_longitude + 1.915 * mean_anomaly.sin() + 0.020 * (2.0 * mean_anomaly).sin(),
    )
    .to_radians();
    let obliquity = (23.439 - 0.0000004 * centuries).to_radians();

    let declination = (obliquity.sin() * ecliptic_longitude.sin())
        .asin()
        .to_degrees();
    let right_ascension = (obliquity.cos() * ecliptic_longitude.sin())
        .atan2(ecliptic_longitude.cos())
        .to_degrees();
    let equation_of_time = 4.0
        * normalize_signed_degrees(mean_longitude - 0.0057173 - normalize_degrees(right_ascension));

    (declination, equation_of_time)
}

fn event_for_day(day: i64, mode: &str, latitude: f64, longitude: f64) -> SolarEvent {
    let (year, month, day_of_month) = civil_from_days(day);
    let julian_day = days_from_civil(year, month, day_of_month) as f64 + 2_440_587.5;
    let (declination, equation_of_time) = solar_terms(julian_day);

    let latitude_radians = latitude.to_radians();
    let declination_radians = declination.to_radians();
    let hour_angle_cosine = (90.833_f64.to_radians().cos()
        - latitude_radians.sin() * declination_radians.sin())
        / (latitude_radians.cos() * declination_radians.cos());
    let solar_noon = 720.0 - 4.0 * longitude - equation_of_time;

    let (minutes, approximate) =
        if !hour_angle_cosine.is_finite() || hour_angle_cosine > 1.0 || hour_angle_cosine < -1.0 {
            // Polar day/night has no sunrise or sunset. Solar noon ±6 hours keeps a
            // stable morning/evening slot without inventing a timezone lookup.
            (
                if mode == "morning" {
                    solar_noon - 360.0
                } else {
                    solar_noon + 360.0
                },
                true,
            )
        } else {
            let hour_angle = hour_angle_cosine.clamp(-1.0, 1.0).acos().to_degrees();
            (
                if mode == "morning" {
                    solar_noon - 4.0 * hour_angle
                } else {
                    solar_noon + 4.0 * hour_angle
                },
                false,
            )
        };

    SolarEvent {
        mode: mode.to_string(),
        at_ms: day * MS_PER_DAY + (minutes * 60_000.0).round() as i64,
        approximate,
    }
}

fn best_event(now_ms: i64, mode: &str, latitude: f64, longitude: f64, future: bool) -> SolarEvent {
    let today = floor_div(now_ms, MS_PER_DAY);
    let mut best: Option<SolarEvent> = None;

    for offset in -2..=2 {
        let event = event_for_day(today + offset, mode, latitude, longitude);
        let eligible = if future {
            event.at_ms > now_ms
        } else {
            event.at_ms <= now_ms
        };
        if !eligible {
            continue;
        }
        let replace = best.as_ref().is_none_or(|current| {
            if future {
                event.at_ms < current.at_ms
            } else {
                event.at_ms > current.at_ms
            }
        });
        if replace {
            best = Some(event);
        }
    }

    best.unwrap_or_else(|| {
        event_for_day(
            if future { today + 3 } else { today - 3 },
            mode,
            latitude,
            longitude,
        )
    })
}

fn current_event(now_ms: i64, latitude: f64, longitude: f64) -> SolarEvent {
    let morning = best_event(now_ms, "morning", latitude, longitude, false);
    let evening = best_event(now_ms, "evening", latitude, longitude, false);
    if morning.at_ms >= evening.at_ms {
        morning
    } else {
        evening
    }
}

pub fn last_event(now_ms: i64, mode: &str, latitude: f64, longitude: f64) -> SolarEvent {
    best_event(now_ms, mode, latitude, longitude, false)
}

pub fn schedule(now_ms: i64, latitude: f64, longitude: f64) -> AthkarSchedule {
    let morning = best_event(now_ms, "morning", latitude, longitude, true);
    let evening = best_event(now_ms, "evening", latitude, longitude, true);

    AthkarSchedule {
        morning,
        evening,
        current: current_event(now_ms, latitude, longitude),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makkah_solstice_events_are_reasonable() {
        let day = floor_div(1_782_000_000_000, MS_PER_DAY);
        let morning = event_for_day(day, "morning", 21.42664, 39.82563);
        let evening = event_for_day(day, "evening", 21.42664, 39.82563);

        println!(
            "morning={} evening={} hours={}",
            morning.at_ms,
            evening.at_ms,
            (evening.at_ms - morning.at_ms) / 3_600_000
        );
        assert!(evening.at_ms > morning.at_ms);
        assert!((evening.at_ms - morning.at_ms) / 3_600_000 >= 10);
        assert!((evening.at_ms - morning.at_ms) / 3_600_000 <= 15);
    }
}
