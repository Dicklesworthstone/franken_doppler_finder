//! Civil-time helpers (UTC, proleptic Gregorian) without external crates.

/// Days since 1970-01-01 for a civil date (Howard Hinnant's algorithm).
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Civil date for days since 1970-01-01.
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Unix seconds for a UTC civil date-time.
pub fn unix_from_utc(y: i64, mo: u32, d: u32, h: u32, mi: u32, s: f64) -> f64 {
    days_from_civil(y, mo, d) as f64 * 86_400.0 + h as f64 * 3600.0 + mi as f64 * 60.0 + s
}

/// Format unix seconds as `YYYY-MM-DDTHH:MM:SS(.sss)Z`.
pub fn iso_utc(t: f64) -> String {
    if !t.is_finite() {
        return "NaN".into();
    }
    let mut days = (t / 86_400.0).floor();
    // Round before splitting the clock: rounding seconds alone can produce 60
    // without carrying into the next minute, hour or civil date.
    let mut millis = ((t - days * 86_400.0) * 1000.0).round() as u64;
    if millis == 86_400_000 {
        days += 1.0;
        millis = 0;
    }
    let (y, m, d) = civil_from_days(days as i64);
    let h = millis / 3_600_000;
    let mi = millis / 60_000 % 60;
    let s = millis / 1000 % 60;
    let fraction = millis % 1000;
    if fraction == 0 {
        format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
    } else {
        format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}.{fraction:03}Z")
    }
}

/// `YYYY-MM-DD` of the UTC day containing `t`.
pub fn utc_date(t: f64) -> (i64, u32, u32) {
    civil_from_days((t / 86_400.0).floor() as i64)
}

/// Parse a civil date `YYYY-MM-DD` (also accepts `YYYY/MM/DD` and `YYYYMMDD`).
pub fn parse_date(s: &str) -> Result<(i64, u32, u32), String> {
    let t = s.trim();
    let parts: Vec<&str> = if t.contains('-') {
        t.split('-').collect()
    } else if t.contains('/') {
        t.split('/').collect()
    } else if t.len() == 8 && t.chars().all(|c| c.is_ascii_digit()) {
        vec![&t[0..4], &t[4..6], &t[6..8]]
    } else {
        return Err(format!("unrecognised date '{s}' (want YYYY-MM-DD)"));
    };
    if parts.len() != 3 {
        return Err(format!("unrecognised date '{s}' (want YYYY-MM-DD)"));
    }
    // "09/08/2026" is month-first in the US and day-first elsewhere: refuse rather than guess.
    if parts[0].len() != 4 || !parts[0].chars().all(|c| c.is_ascii_digit()) {
        return Err(format!(
            "unrecognised date '{s}': put the four-digit year first (YYYY-MM-DD, e.g. 2026-09-08)"
        ));
    }
    let y: i64 = parts[0].parse().map_err(|_| format!("bad year in '{s}'"))?;
    let m: u32 = parts[1]
        .parse()
        .map_err(|_| format!("bad month in '{s}'"))?;
    let d: u32 = parts[2].parse().map_err(|_| format!("bad day in '{s}'"))?;
    if !(1..=12).contains(&m) || d == 0 || d > days_in_month(y, m) {
        return Err(format!("invalid calendar date '{s}'"));
    }
    Ok((y, m, d))
}

pub fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 {
                29
            } else {
                28
            }
        }
    }
}

/// Parse an ISO-8601 instant. A missing zone designator means **UTC** (never local time).
/// Accepts `Z`, signed `HH`, `HHMM` or `HH:MM` offsets, fractional seconds, a space instead
/// of `T`, a date alone, and finite modern unix seconds. `24:00` means the following midnight.
pub fn parse_iso_utc(s: &str) -> Result<f64, String> {
    let t = s.trim();
    if let Ok(v) = t.parse::<f64>()
        && v.is_finite()
        && v > 1.0e8
    {
        return Ok(v);
    }
    let (date_part, rest) = match t.find(['T', 't', ' ']) {
        Some(i) if i + 1 < t.len() => (&t[..i], &t[i + 1..]),
        Some(_) => return Err(format!("missing time in '{s}'")),
        None => (t, ""),
    };
    let (y, mo, d) = parse_date(date_part)?;
    if rest.is_empty() {
        return Ok(unix_from_utc(y, mo, d, 0, 0, 0.0));
    }
    // split zone
    let (clock, offset_s) = if let Some(c) = rest.strip_suffix(['Z', 'z']) {
        (c, 0.0)
    } else if let Some(i) = rest.rfind(['+', '-']) {
        let (c, z) = (&rest[..i], &rest[i..]);
        let sign = if z.starts_with('-') { -1.0 } else { 1.0 };
        let bad_zone = || format!("bad zone offset in '{s}'");
        let pair = |a: u8, b: u8| {
            if a.is_ascii_digit() && b.is_ascii_digit() {
                Ok((a - b'0') * 10 + (b - b'0'))
            } else {
                Err(bad_zone())
            }
        };
        let (hh, mm) = match z.as_bytes()[1..] {
            [a, b] => (pair(a, b)?, 0),
            [a, b, c, d] | [a, b, b':', c, d] => (pair(a, b)?, pair(c, d)?),
            _ => return Err(bad_zone()),
        };
        if hh > 23 || mm > 59 {
            return Err(bad_zone());
        }
        (c, sign * (f64::from(hh) * 3600.0 + f64::from(mm) * 60.0))
    } else {
        (rest, 0.0)
    };
    let f: Vec<&str> = clock.split(':').collect();
    let decimal = |v: &str| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit());
    if f.is_empty() || f.len() > 3 || !f.iter().take(2).all(|v| decimal(v)) {
        return Err(format!("bad time in '{s}'"));
    }
    let h: u32 = f[0].parse().map_err(|_| format!("bad hour in '{s}'"))?;
    let mi: u32 = if f.len() > 1 {
        f[1].parse().map_err(|_| format!("bad minute in '{s}'"))?
    } else {
        0
    };
    let sec: f64 = if f.len() > 2 {
        let (whole, fraction) = f[2]
            .split_once('.')
            .map_or((f[2], None), |(w, p)| (w, Some(p)));
        if !decimal(whole) || fraction.is_some_and(|p| !decimal(p)) {
            return Err(format!("bad second in '{s}'"));
        }
        f[2].parse().map_err(|_| format!("bad second in '{s}'"))?
    } else {
        0.0
    };
    if h > 24 || mi > 59 || !(0.0..61.0).contains(&sec) || (h == 24 && (mi != 0 || sec != 0.0)) {
        return Err(format!("time out of range in '{s}'"));
    }
    Ok(unix_from_utc(y, mo, d, h, mi, sec) - offset_s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_roundtrip() {
        for z in [-1000i64, 0, 1, 20_000, 20_704] {
            let (y, m, d) = civil_from_days(z);
            assert_eq!(days_from_civil(y, m, d), z);
        }
        assert_eq!(days_from_civil(2026, 9, 8), 20_704);
    }

    #[test]
    fn iso_parse_defaults_to_utc() {
        let a = parse_iso_utc("2026-09-08T20:53:25Z").unwrap();
        let b = parse_iso_utc("2026-09-08T20:53:25").unwrap();
        let c = parse_iso_utc("2026-09-08T16:53:25-04:00").unwrap();
        let d = parse_iso_utc("2026-09-08 20:53:25.000+0000").unwrap();
        assert_eq!(a, b);
        assert_eq!(a, c);
        assert_eq!(a, d);
        assert_eq!(iso_utc(a), "2026-09-08T20:53:25Z");
        assert_eq!(
            parse_iso_utc("2026-09-08").unwrap(),
            unix_from_utc(2026, 9, 8, 0, 0, 0.0)
        );
    }

    #[test]
    fn iso_offsets_and_end_of_day_do_not_normalize_invalid_clocks() {
        let midnight = unix_from_utc(2024, 3, 1, 0, 0, 0.0);
        for (input, expected) in [
            ("2024-02-29T24:00:00.000Z", midnight),
            ("2024-02-29T24:00-04", midnight + 14_400.0),
            ("2024-03-01 05:30:00.25+0530", midnight + 0.25),
            ("2024-03-01T00:00:00-03:30", midnight + 12_600.0),
            ("2024-03-01t23:59:00+23:59", midnight),
            ("2016-12-31T23:59:60Z", unix_from_utc(2017, 1, 1, 0, 0, 0.0)),
            ("1709251200.25", midnight + 0.25),
        ] {
            assert_eq!(parse_iso_utc(input).unwrap(), expected, "{input}");
        }
        for zone in [
            "+0x4:00", "-04:60", "+24", "-2400", "+4:00", "+123", "+00::00", "+０４",
        ] {
            let text = format!("2024-02-29T12:00:00{zone}");
            assert!(parse_iso_utc(&text).is_err(), "{text}");
        }
        for input in [
            "2024-02-29T24:01Z",
            "2024-02-29T24:00:00.1-05",
            "2023-02-29T24:00:00Z",
            "inf",
            "1e999",
            "NaN",
        ] {
            assert!(parse_iso_utc(input).is_err(), "{input}");
        }
    }

    #[test]
    fn iso_offsets_preserve_the_instant_across_archive_days() {
        let midnight = unix_from_utc(2026, 9, 8, 0, 0, 0.0);
        for text in [
            "2026-09-08T00:00:00Z",
            "2026-09-08T05:30:00+05:30",
            "2026-09-08T05:30:00+0530",
            "2026-09-07T20:00:00-04",
            "2026-09-07T24:00:00Z",
            "2026-09-07T24:00Z",
            "2026-09-07T24Z",
        ] {
            let parsed = parse_iso_utc(text).unwrap();
            assert_eq!(parsed, midnight, "{text}");
            assert_eq!(utc_date(parsed), (2026, 9, 8), "{text}");
        }
        assert_eq!(parse_iso_utc(&midnight.to_string()).unwrap(), midnight);
        assert_eq!(
            parse_iso_utc("2026-09-08T00:00:00.125-03:30").unwrap(),
            midnight + 3.5 * 3600.0 + 0.125
        );
        // Keep the existing leap-second convention: map the extra second to
        // the following POSIX minute without treating 24:00:01 as end-of-day.
        assert_eq!(
            parse_iso_utc("2016-12-31T23:59:60Z").unwrap(),
            unix_from_utc(2017, 1, 1, 0, 0, 0.0)
        );
    }

    #[test]
    fn iso_rejects_malformed_clocks_instead_of_changing_the_archive_day() {
        for zone in [
            "+24:00",
            "+99:99",
            "-00:60",
            "+0460",
            "+4:00",
            "+004:00",
            "+04::00",
            "+04:00junk",
            "+ab04cd00",
            "+04:00:00",
            "+０４:００",
        ] {
            let text = format!("2026-09-08T00:00:00{zone}");
            assert!(parse_iso_utc(&text).is_err(), "accepted {text}");
        }
        for text in [
            "inf",
            "Infinity",
            "1e309",
            "NaN",
            "-inf",
            "2026-09-08T",
            "2026-09-08T24:01Z",
            "2026-09-08T24:00:01Z",
            "2026-09-08T24:00:00.001Z",
            "2026-09-08T25:00Z",
            "2026-09-08T20:53:2e1Z",
            "2026-09-08T20:53:.5Z",
            "2026-09-08T20:53:25.Z",
            "2026-09-08T20:53:NaNZ",
        ] {
            assert!(parse_iso_utc(text).is_err(), "accepted {text}");
        }
    }

    #[test]
    fn iso_rounding_carries_across_civil_boundaries() {
        for (input, expected) in [
            ("2026-09-08T20:53:59.9994Z", "2026-09-08T20:53:59.999Z"),
            ("2026-09-08T20:53:59.9996Z", "2026-09-08T20:54:00Z"),
            ("2026-09-08T20:59:59.9996Z", "2026-09-08T21:00:00Z"),
            ("2026-09-08T23:59:59.9996Z", "2026-09-09T00:00:00Z"),
            ("2026-09-30T23:59:59.9996Z", "2026-10-01T00:00:00Z"),
            ("2026-12-31T23:59:59.9996Z", "2027-01-01T00:00:00Z"),
            ("2024-02-28T23:59:59.9996Z", "2024-02-29T00:00:00Z"),
            ("2024-02-29T23:59:59.9996Z", "2024-03-01T00:00:00Z"),
            ("2026-02-28T23:59:59.9996Z", "2026-03-01T00:00:00Z"),
            ("1969-12-31T23:59:59.9996Z", "1970-01-01T00:00:00Z"),
            ("1969-12-30T23:59:59.9996Z", "1969-12-31T00:00:00Z"),
            ("1969-12-31T23:59:59.1234Z", "1969-12-31T23:59:59.123Z"),
            ("2026-09-08T20:53:25.1236Z", "2026-09-08T20:53:25.124Z"),
        ] {
            assert_eq!(iso_utc(parse_iso_utc(input).unwrap()), expected, "{input}");
        }
    }

    #[test]
    fn iso_roundtrip_stays_within_half_a_millisecond() {
        for date in ["1969-12-31", "1970-01-01", "2024-02-29", "2026-12-31"] {
            let midnight = parse_iso_utc(date).unwrap();
            for seconds in [-1.0, 0.0, 59.0, 3599.0, 86_399.0] {
                for fraction in [0.0, 0.0001, 0.0004, 0.0006, 0.1234, 0.1236, 0.9994, 0.9996] {
                    let t = midnight + seconds + fraction;
                    let text = iso_utc(t);
                    let parsed = parse_iso_utc(&text).unwrap();
                    assert!(
                        (parsed - t).abs() <= 0.0005,
                        "{t:.6} -> {text} -> {parsed:.6}"
                    );
                }
            }
        }
    }

    #[test]
    fn rejects_bad_dates() {
        assert!(parse_date("2026-02-30").is_err());
        assert!(parse_date("2026-13-01").is_err());
        assert!(parse_date("2024-02-29").is_ok());
        assert!(parse_date("2026/09/08").is_ok());
        assert!(parse_date("20260908").is_ok());
        // month- or day-first forms are ambiguous; "09/08/26" used to parse as 26 Aug of year 9
        for bad in ["09/08/26", "09/08/2026", "8-9-2026", "26-09-08"] {
            let e = parse_date(bad).unwrap_err();
            assert!(e.contains("four-digit year first"), "{bad}: {e}");
        }
    }
}
