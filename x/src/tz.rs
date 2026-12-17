//! Time zones, from `tz.txt` (made by `tools/gen_tz.py` from tzdata): each zone's current rule as a
//! POSIX TZ string, plus its explicit changes since 2015. Offsets are seconds east of UTC.

use crate::timeutil::days_from_civil;

const DATA: &str = include_str!("tz.txt");

#[derive(Debug, Clone, Copy, PartialEq)]
enum Day {
    /// Month, week (5 = last), weekday (0 = Sunday).
    M(i64, i64, i64),
    /// 1..365, February 29 never counted.
    J(i64),
    /// 0..365, February 29 counted.
    N(i64),
}

#[derive(Debug, Clone, PartialEq)]
struct Dst {
    off: i64,
    start: Day,
    /// Seconds after local midnight, in standard time.
    start_t: i64,
    end: Day,
    /// Seconds after local midnight, in daylight time.
    end_t: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Zone {
    pub name: String,
    std: i64,
    dst: Option<Dst>,
    /// (UTC seconds, offset after it), sorted.
    changes: Vec<(i64, i64)>,
}

impl Default for Zone {
    fn default() -> Zone {
        Zone::utc()
    }
}

impl Zone {
    pub fn utc() -> Zone {
        Zone { name: "UTC".into(), std: 0, dst: None, changes: vec![] }
    }

    /// The zone by its IANA name (`Asia/Baghdad`), or None.
    pub fn find(name: &str) -> Option<Zone> {
        if name.is_empty() || name == "UTC" {
            return Some(Zone::utc());
        }
        for line in DATA.lines() {
            if line.starts_with('#') {
                continue;
            }
            let (n, rest) = line.split_once(' ')?;
            if n != name {
                continue;
            }
            let (rule, changes) = match rest.split_once('|') {
                Some((r, c)) => (r, c),
                None => (rest, ""),
            };
            let (std, dst) = parse_rule(rule)?;
            let mut ch = Vec::new();
            for part in changes.split(',').filter(|p| !p.is_empty()) {
                let (t, off) = part.split_once(':')?;
                let t = i64::from_str_radix(t, 36).ok()? * 60;
                let off: i64 = off.parse().ok()?;
                ch.push((t, off * 60));
            }
            return Some(Zone { name: name.to_string(), std, dst, changes: ch });
        }
        None
    }

    /// Every zone name, for "did you mean" hints.
    pub fn names() -> impl Iterator<Item = &'static str> {
        DATA.lines().filter(|l| !l.starts_with('#')).filter_map(|l| l.split(' ').next())
    }

    /// The zone's offset in minutes when it is always the same (no daylight saving, no changes).
    pub fn fixed_min(&self) -> Option<i64> {
        if self.dst.is_none() && self.changes.is_empty() {
            Some(self.std / 60)
        } else {
            None
        }
    }

    /// The standard offset in minutes.
    pub fn std_min(&self) -> i64 {
        self.std / 60
    }

    /// The offset at a UTC time, in seconds.
    pub fn offset_at(&self, t: i64) -> i64 {
        if let (Some(first), Some(last)) = (self.changes.first(), self.changes.last()) {
            if t >= first.0 && t < last.0 {
                let i = self.changes.partition_point(|c| c.0 <= t);
                return self.changes[i - 1].1;
            }
        }
        self.rule_offset(t)
    }

    fn rule_offset(&self, t: i64) -> i64 {
        let d = match &self.dst {
            None => return self.std,
            Some(d) => d,
        };
        let days = (t + self.std).div_euclid(86_400);
        let y = crate::timeutil::civil_from_days(days).0;
        let start = day_of(d.start, y) * 86_400 + d.start_t - self.std;
        let end = day_of(d.end, y) * 86_400 + d.end_t - d.off;
        let in_dst = if start < end { t >= start && t < end } else { !(t >= end && t < start) };
        if in_dst {
            d.off
        } else {
            self.std
        }
    }

    /// The UTC time of a wall-clock time. A time that happens twice (when clocks go back) is the
    /// first; a time that doesn't happen (when clocks go forward) moves forward by the gap.
    pub fn local_to_utc(&self, local: i64) -> i64 {
        let before = self.offset_at(local - 86_400 - self.std);
        let after = self.offset_at(local + 86_400 - self.std);
        let mut best: Option<i64> = None;
        for o in [before, after] {
            let t = local - o;
            if self.offset_at(t) == o {
                best = Some(best.map_or(t, |b: i64| b.min(t)));
            }
        }
        best.unwrap_or(local - before)
    }

    /// The offset at `from` and each change after it until `to`: (UTC second, new offset), in seconds.
    pub fn transitions(&self, from: i64, to: i64) -> (i64, Vec<(i64, i64)>) {
        let first = self.offset_at(from);
        let mut out = Vec::new();
        let mut prev = first;
        let mut t = from;
        // clocks change at most a few times a year: step a day at a time, then find the second
        while t < to {
            let next = (t + 86_400).min(to);
            let o = self.offset_at(next);
            if o != prev {
                let (mut lo, mut hi) = (t, next);
                while hi - lo > 1 {
                    let mid = lo + (hi - lo) / 2;
                    if self.offset_at(mid) == prev {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                out.push((hi, o));
                prev = o;
            }
            t = next;
        }
        (first, out)
    }

    // milliseconds, as the runtime keeps times

    pub fn offset_ms(&self, utc_ms: i64) -> i64 {
        self.offset_at(utc_ms.div_euclid(1000)) * 1000
    }

    pub fn to_local(&self, utc_ms: i64) -> i64 {
        utc_ms + self.offset_ms(utc_ms)
    }

    pub fn to_utc(&self, local_ms: i64) -> i64 {
        let secs = local_ms.div_euclid(1000);
        let ms = local_ms.rem_euclid(1000);
        self.local_to_utc(secs) * 1000 + ms
    }

    /// The local date (days since 1970-01-01) of a UTC time.
    pub fn local_date(&self, utc_ms: i64) -> i64 {
        self.to_local(utc_ms).div_euclid(86_400_000)
    }

    /// The UTC time when a local date starts.
    pub fn date_start(&self, days: i64) -> i64 {
        self.to_utc(days * 86_400_000)
    }
}

fn is_leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

/// The day (since 1970-01-01) a rule names in a year.
fn day_of(d: Day, y: i64) -> i64 {
    let jan1 = days_from_civil(y, 1, 1);
    match d {
        Day::J(n) => jan1 + n - 1 + if is_leap(y) && n >= 60 { 1 } else { 0 },
        Day::N(n) => jan1 + n,
        Day::M(m, w, wd) => {
            let first = days_from_civil(y, m, 1);
            let first_wd = (first + 4).rem_euclid(7); // 1970-01-01 was a Thursday
            let mut day = first + (wd - first_wd).rem_euclid(7) + 7 * (w - 1);
            let next_month = if m == 12 { days_from_civil(y + 1, 1, 1) } else { days_from_civil(y, m + 1, 1) };
            while day >= next_month {
                day -= 7;
            }
            day
        }
    }
}

struct Rd<'a> {
    s: &'a [u8],
    i: usize,
}

impl<'a> Rd<'a> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn name(&mut self) -> Option<()> {
        if self.peek() == Some(b'<') {
            while self.peek()? != b'>' {
                self.i += 1;
            }
            self.i += 1;
            return Some(());
        }
        let start = self.i;
        while matches!(self.peek(), Some(c) if c.is_ascii_alphabetic()) {
            self.i += 1;
        }
        if self.i - start < 3 {
            return None;
        }
        Some(())
    }

    fn num(&mut self) -> Option<i64> {
        let start = self.i;
        while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
            self.i += 1;
        }
        std::str::from_utf8(&self.s[start..self.i]).ok()?.parse().ok()
    }

    /// `[+-]hh[:mm[:ss]]` in seconds.
    fn hms(&mut self) -> Option<i64> {
        let sign = match self.peek() {
            Some(b'-') => {
                self.i += 1;
                -1
            }
            Some(b'+') => {
                self.i += 1;
                1
            }
            _ => 1,
        };
        let mut secs = self.num()? * 3600;
        if self.peek() == Some(b':') {
            self.i += 1;
            secs += self.num()? * 60;
            if self.peek() == Some(b':') {
                self.i += 1;
                secs += self.num()?;
            }
        }
        Some(sign * secs)
    }

    fn day(&mut self) -> Option<Day> {
        match self.peek()? {
            b'M' => {
                self.i += 1;
                let m = self.num()?;
                if self.peek()? != b'.' {
                    return None;
                }
                self.i += 1;
                let w = self.num()?;
                if self.peek()? != b'.' {
                    return None;
                }
                self.i += 1;
                let d = self.num()?;
                Some(Day::M(m, w, d))
            }
            b'J' => {
                self.i += 1;
                Some(Day::J(self.num()?))
            }
            _ => Some(Day::N(self.num()?)),
        }
    }

    /// `day[/time]`; the time defaults to 02:00.
    fn when(&mut self) -> Option<(Day, i64)> {
        let d = self.day()?;
        let t = if self.peek() == Some(b'/') {
            self.i += 1;
            self.hms()?
        } else {
            7200
        };
        Some((d, t))
    }
}

/// A POSIX TZ string: `EST5EDT,M3.2.0,M11.1.0` or `<+03>-3`. Offsets there are west of UTC.
fn parse_rule(s: &str) -> Option<(i64, Option<Dst>)> {
    let mut r = Rd { s: s.as_bytes(), i: 0 };
    r.name()?;
    let std = -r.hms()?;
    if r.peek().is_none() {
        return Some((std, None));
    }
    r.name()?;
    let mut off = std + 3600;
    if matches!(r.peek(), Some(c) if c != b',') {
        off = -r.hms()?;
    }
    let (start, end) = if r.peek() == Some(b',') {
        r.i += 1;
        let a = r.when()?;
        if r.peek()? != b',' {
            return None;
        }
        r.i += 1;
        let b = r.when()?;
        (a, b)
    } else {
        ((Day::M(3, 2, 0), 7200), (Day::M(11, 1, 0), 7200))
    };
    Some((std, Some(Dst { off, start: start.0, start_t: start.1, end: end.0, end_t: end.1 })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeutil::parse_time;

    fn t(s: &str) -> i64 {
        parse_time(s, 0).unwrap() / 1000
    }

    #[test]
    fn fixed_zones() {
        let z = Zone::find("Asia/Baghdad").unwrap();
        assert_eq!(z.fixed_min(), Some(180));
        assert_eq!(z.offset_at(t("2026-07-01 12:00")), 10_800);
        assert_eq!(Zone::find("Asia/Tehran").unwrap().offset_at(t("2026-07-01 12:00")), 12_600);
        assert!(Zone::find("Asia/Bagdad").is_none());
    }

    #[test]
    fn new_york() {
        let z = Zone::find("America/New_York").unwrap();
        // 2026: DST from March 8 07:00 UTC to November 1 06:00 UTC
        assert_eq!(z.offset_at(t("2026-03-08 06:59")), -5 * 3600);
        assert_eq!(z.offset_at(t("2026-03-08 07:00")), -4 * 3600);
        assert_eq!(z.offset_at(t("2026-11-01 05:59")), -4 * 3600);
        assert_eq!(z.offset_at(t("2026-11-01 06:00")), -5 * 3600);
        // 02:30 doesn't happen on March 8: it moves forward to 03:30 EDT (07:30 UTC)
        assert_eq!(z.local_to_utc(t("2026-03-08 02:30")), t("2026-03-08 07:30"));
        // 01:30 happens twice on November 1: the first, in EDT (05:30 UTC)
        assert_eq!(z.local_to_utc(t("2026-11-01 01:30")), t("2026-11-01 05:30"));
        assert_eq!(z.local_to_utc(t("2026-07-04 12:00")), t("2026-07-04 16:00"));
        assert_eq!(z.local_to_utc(t("2026-12-25 12:00")), t("2026-12-25 17:00"));
    }

    #[test]
    fn southern_and_odd_zones() {
        let syd = Zone::find("Australia/Sydney").unwrap();
        assert_eq!(syd.offset_at(t("2026-01-15 00:00")), 11 * 3600);
        assert_eq!(syd.offset_at(t("2026-07-15 00:00")), 10 * 3600);
        let lon = Zone::find("Europe/London").unwrap();
        assert_eq!(lon.offset_at(t("2026-03-29 00:59")), 0);
        assert_eq!(lon.offset_at(t("2026-03-29 01:00")), 3600);
        assert_eq!(lon.offset_at(t("2026-10-25 00:59")), 3600);
        assert_eq!(lon.offset_at(t("2026-10-25 01:00")), 0);
        let cha = Zone::find("Pacific/Chatham").unwrap();
        assert_eq!(cha.offset_at(t("2026-01-15 00:00")), 13 * 3600 + 45 * 60);
        assert_eq!(cha.offset_at(t("2026-07-15 00:00")), 12 * 3600 + 45 * 60);
    }

    #[test]
    fn explicit_changes() {
        // Mexico City dropped daylight saving in 2022
        let mx = Zone::find("America/Mexico_City").unwrap();
        assert_eq!(mx.offset_at(t("2021-07-01 12:00")), -5 * 3600);
        assert_eq!(mx.offset_at(t("2023-07-01 12:00")), -6 * 3600);
        // Morocco is +01 outside Ramadan and +00 during it
        let ma = Zone::find("Africa/Casablanca").unwrap();
        assert_eq!(ma.offset_at(t("2025-01-15 12:00")), 3600);
        assert_eq!(ma.offset_at(t("2025-03-10 12:00")), 0);
    }
}
