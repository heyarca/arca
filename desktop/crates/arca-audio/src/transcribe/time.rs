//! Fixed-format UTC timestamps for consent records and HTTP dates. No
//! calendar dependency: the day conversion is Howard Hinnant's civil-date
//! algorithm.

pub(crate) fn parse_http_date(value: &str) -> Option<i64> {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let parts: Vec<&str> = value.split(' ').filter(|part| !part.is_empty()).collect();
    let [_weekday, day, month, year, clock, "GMT"] = parts.as_slice() else {
        return None;
    };
    let day = day.parse::<i64>().ok()?;
    let month = MONTHS.iter().position(|name| *name == *month)? as i64 + 1;
    let year = year.parse::<i64>().ok()?;
    let mut clock = clock.split(':');
    let hour = clock.next()?.parse::<i64>().ok()?;
    let minute = clock.next()?.parse::<i64>().ok()?;
    let second = clock.next()?.parse::<i64>().ok()?;
    if clock.next().is_some()
        || !(0..24).contains(&hour)
        || !(0..60).contains(&minute)
        || !(0..60).contains(&second)
    {
        return None;
    }
    Some(days_from_civil(year, month, day) * 86_400 + hour * 3_600 + minute * 60 + second)
}

pub(crate) fn rfc3339(unix_seconds: i64) -> String {
    let days = unix_seconds.div_euclid(86_400);
    let seconds = unix_seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        year,
        month,
        day,
        seconds / 3_600,
        seconds % 3_600 / 60,
        seconds % 60
    )
}

pub(crate) fn unix_now() -> std::io::Result<i64> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, "clock before unix epoch")
        })?;
    i64::try_from(now.as_secs()).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "unix timestamp out of range",
        )
    })
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month_of_period = (month + 9) % 12;
    let day_of_year = (153 * month_of_period + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = if days >= 0 { days } else { days - 146_096 } / 146_097;
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_of_period = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_of_period + 2) / 5 + 1;
    let month = if month_of_period < 10 {
        month_of_period + 3
    } else {
        month_of_period - 9
    };
    (if month <= 2 { year + 1 } else { year }, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc3339_round_trips_known_instants() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(1_781_234_567), "2026-06-12T03:22:47Z");
        assert_eq!(
            parse_http_date("Fri, 12 Jun 2026 03:22:47 GMT"),
            Some(1_781_234_567)
        );
        assert_eq!(parse_http_date("Fri, 12 Jun 2026 03:22:47 UTC"), None);
        assert_eq!(parse_http_date("06 Nov 1994 08:49:37 GMT"), None);
    }
}
