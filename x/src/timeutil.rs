// Dates and times without a time zone database: UTC storage, fixed offsets per zone.

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn split_ms(t: i64) -> (i64, i64, i64, i64, i64, i64, i64) {
    let days = t.div_euclid(86_400_000);
    let rem = t.rem_euclid(86_400_000);
    let (y, mo, d) = civil_from_days(days);
    let h = rem / 3_600_000;
    let mi = (rem / 60_000) % 60;
    let s = (rem / 1000) % 60;
    let ms = rem % 1000;
    (y, mo, d, h, mi, s, ms)
}

/// Storage form, UTC: 2026-12-09 07:30:00.000
pub fn store_time(t: i64) -> String {
    let (y, mo, d, h, mi, s, ms) = split_ms(t);
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}", y, mo, d, h, mi, s, ms)
}

/// JSON form, UTC: 2026-12-09T07:30:00.000Z
pub fn iso_time(t: i64) -> String {
    let (y, mo, d, h, mi, s, ms) = split_ms(t);
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z", y, mo, d, h, mi, s, ms)
}

pub fn date_text(days: i64) -> String {
    let (y, m, d) = civil_from_days(days);
    format!("{:04}-{:02}-{:02}", y, m, d)
}

fn num(s: &str) -> Option<i64> {
    if s.is_empty() || !s.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

pub fn parse_date(s: &str) -> Option<i64> {
    let s = s.trim();
    let p: Vec<&str> = s.get(..10)?.split('-').collect();
    if p.len() != 3 || p[0].len() != 4 {
        return None;
    }
    let (y, m, d) = (num(p[0])?, num(p[1])?, num(p[2])?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    if s.len() > 10 {
        let rest = &s[10..];
        if !(rest.starts_with(' ') || rest.starts_with('T')) {
            return None;
        }
    }
    let days = days_from_civil(y, m, d);
    if civil_from_days(days) != (y, m, d) {
        return None;
    }
    Some(days)
}

/// Reads `2026-12-09`, `2026-12-09 07:30[:00[.000]]`, `2026-12-09T07:30:00Z` or with an offset `+03:00`.
/// Without a zone the time is read in `default_offset_min`.
pub fn parse_time(s: &str, default_offset_min: i64) -> Option<i64> {
    let (wall, off) = parse_parts(s)?;
    Some(wall - off.unwrap_or(default_offset_min) * 60_000)
}

/// Like `parse_time`, but a time without a zone is a wall-clock time in `zone`.
pub fn parse_time_in(s: &str, zone: &crate::tz::Zone) -> Option<i64> {
    let (wall, off) = parse_parts(s)?;
    Some(match off {
        Some(o) => wall - o * 60_000,
        None => zone.to_utc(wall),
    })
}

/// The written time as if it were UTC, and its offset in minutes when it says one.
fn parse_parts(s: &str) -> Option<(i64, Option<i64>)> {
    let s = s.trim();
    let days = parse_date(s)?;
    let mut rest = if s.len() > 10 { &s[11..] } else { "" };
    let mut offset = None;
    if rest.ends_with('Z') || rest.ends_with('z') {
        offset = Some(0);
        rest = &rest[..rest.len() - 1];
    } else if rest.len() > 6 {
        let tail = &rest[rest.len() - 6..];
        let b = tail.as_bytes();
        if (b[0] == b'+' || b[0] == b'-') && b[3] == b':' {
            let sign = if b[0] == b'-' { -1 } else { 1 };
            offset = Some(sign * (num(&tail[1..3])? * 60 + num(&tail[4..6])?));
            rest = &rest[..rest.len() - 6];
        }
    }
    let mut h = 0;
    let mut mi = 0;
    let mut sec = 0;
    let mut ms = 0;
    if !rest.is_empty() {
        let (hms, frac) = match rest.find('.') {
            Some(i) => (&rest[..i], &rest[i + 1..]),
            None => (rest, ""),
        };
        let parts: Vec<&str> = hms.split(':').collect();
        if parts.len() < 2 || parts.len() > 3 {
            return None;
        }
        h = num(parts[0])?;
        mi = num(parts[1])?;
        if parts.len() == 3 {
            sec = num(parts[2])?;
        }
        if !frac.is_empty() {
            let f: String = frac.chars().take(3).collect();
            let f = format!("{:0<3}", f);
            ms = num(&f)?;
        }
        if h > 23 || mi > 59 || sec > 60 {
            return None;
        }
    }
    Some((days * 86_400_000 + h * 3_600_000 + mi * 60_000 + sec * 1000 + ms, offset))
}

/// ISO weekday, 1 = Monday.
pub fn weekday(days: i64) -> i64 {
    (days + 3).rem_euclid(7) + 1
}

const DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const MONTHS: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// PHP date letters: d j D l N m n M F Y y H G h g i s A a.
pub fn format(t_local_ms: i64, pattern: &str) -> String {
    let (y, mo, d, h, mi, s, _) = split_ms(t_local_ms);
    let wd = weekday(t_local_ms.div_euclid(86_400_000));
    let mut out = String::new();
    let mut esc = false;
    for c in pattern.chars() {
        if esc {
            out.push(c);
            esc = false;
            continue;
        }
        match c {
            '\\' => esc = true,
            'd' => out.push_str(&format!("{:02}", d)),
            'j' => out.push_str(&d.to_string()),
            'D' => out.push_str(&DAYS[(wd - 1) as usize][..3]),
            'l' => out.push_str(DAYS[(wd - 1) as usize]),
            'N' => out.push_str(&wd.to_string()),
            'm' => out.push_str(&format!("{:02}", mo)),
            'n' => out.push_str(&mo.to_string()),
            'M' => out.push_str(&MONTHS[(mo - 1) as usize][..3]),
            'F' => out.push_str(MONTHS[(mo - 1) as usize]),
            'Y' => out.push_str(&y.to_string()),
            'y' => out.push_str(&format!("{:02}", y % 100)),
            'H' => out.push_str(&format!("{:02}", h)),
            'G' => out.push_str(&h.to_string()),
            'h' => out.push_str(&format!("{:02}", if h % 12 == 0 { 12 } else { h % 12 })),
            'g' => out.push_str(&(if h % 12 == 0 { 12 } else { h % 12 }).to_string()),
            'i' => out.push_str(&format!("{:02}", mi)),
            's' => out.push_str(&format!("{:02}", s)),
            'A' => out.push_str(if h < 12 { "AM" } else { "PM" }),
            'a' => out.push_str(if h < 12 { "am" } else { "pm" }),
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn civil_roundtrip() {
        for d in [-1000i64, 0, 1, 365, 20000, 20796] {
            let (y, m, dd) = civil_from_days(d);
            assert_eq!(days_from_civil(y, m, dd), d);
        }
        assert_eq!(date_text(days_from_civil(2026, 12, 9)), "2026-12-09");
        assert_eq!(weekday(days_from_civil(2026, 12, 9)), 3);
        let t = parse_time("2026-12-09T07:30:00Z", 0).unwrap();
        assert_eq!(iso_time(t), "2026-12-09T07:30:00.000Z");
        assert_eq!(parse_time("2026-12-09 10:30", 180).unwrap(), t);
    }
}
