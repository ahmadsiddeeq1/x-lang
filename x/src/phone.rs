// Phone numbers: E.164 storage, read with the app's region.

struct Region {
    code: &'static str,
    cc: &'static str,
    trunk: bool,
    national_len: &'static [usize],
    mobile_prefix: &'static [&'static str],
}

const REGIONS: [Region; 14] = [
    Region { code: "IQ", cc: "964", trunk: true, national_len: &[10, 9, 8], mobile_prefix: &["73", "74", "75", "76", "77", "78", "79"] },
    Region { code: "SA", cc: "966", trunk: true, national_len: &[9, 8], mobile_prefix: &["5"] },
    Region { code: "AE", cc: "971", trunk: true, national_len: &[9, 8], mobile_prefix: &["5"] },
    Region { code: "KW", cc: "965", trunk: false, national_len: &[8], mobile_prefix: &["5", "6", "9"] },
    Region { code: "QA", cc: "974", trunk: false, national_len: &[8], mobile_prefix: &["3", "5", "6", "7"] },
    Region { code: "BH", cc: "973", trunk: false, national_len: &[8], mobile_prefix: &["3", "6"] },
    Region { code: "OM", cc: "968", trunk: false, national_len: &[8], mobile_prefix: &["7", "9"] },
    Region { code: "JO", cc: "962", trunk: true, national_len: &[9, 8], mobile_prefix: &["77", "78", "79"] },
    Region { code: "EG", cc: "20", trunk: true, national_len: &[10, 9, 8], mobile_prefix: &["10", "11", "12", "15"] },
    Region { code: "SY", cc: "963", trunk: true, national_len: &[9, 8], mobile_prefix: &["9"] },
    Region { code: "LB", cc: "961", trunk: true, national_len: &[8, 7], mobile_prefix: &["3", "7", "8"] },
    Region { code: "TR", cc: "90", trunk: true, national_len: &[10], mobile_prefix: &["5"] },
    Region { code: "GB", cc: "44", trunk: true, national_len: &[10, 9], mobile_prefix: &["7"] },
    Region { code: "US", cc: "1", trunk: false, national_len: &[10], mobile_prefix: &[] },
];

fn region(code: &str) -> Option<&'static Region> {
    REGIONS.iter().find(|r| r.code.eq_ignore_ascii_case(code))
}

/// The regions whose phone numbers X reads.
pub fn region_codes() -> Vec<&'static str> {
    REGIONS.iter().map(|r| r.code).collect()
}

/// A made-up mobile number of the region in local form, for generated tests; `n` picks one of two.
pub fn sample(region_code: &str, n: usize) -> Option<String> {
    let r = region(region_code)?;
    let prefix = r.mobile_prefix.first().copied().unwrap_or("2");
    let tail = ["1234567890", "9876543210"][n % 2];
    let national = format!("{}{}", prefix, &tail[..r.national_len[0] - prefix.len()]);
    Some(if r.trunk { format!("0{}", national) } else { national })
}

/// Western digits from text with Arabic-Indic or Persian digits; keeps a leading '+'.
fn digits(s: &str) -> Option<(bool, String)> {
    let mut plus = false;
    let mut out = String::new();
    for (i, c) in s.trim().chars().enumerate() {
        let d = match c {
            '0'..='9' => Some(c),
            '\u{0660}'..='\u{0669}' => char::from_digit(c as u32 - 0x0660, 10),
            '\u{06F0}'..='\u{06F9}' => char::from_digit(c as u32 - 0x06F0, 10),
            _ => None,
        };
        match d {
            Some(d) => out.push(d),
            None => match c {
                '+' if i == 0 => plus = true,
                ' ' | '-' | '(' | ')' | '.' | '\u{200f}' | '\u{200e}' => {}
                _ => return None,
            },
        }
    }
    if out.is_empty() {
        None
    } else {
        Some((plus, out))
    }
}

/// E.164 form (+9647701234567), or None when the text isn't a phone number of the region.
pub fn normalize(s: &str, region_code: &str, mobile_only: bool) -> Option<String> {
    let (plus, mut d) = digits(s)?;
    let reg = region(region_code);
    let national: String;
    let cc: String;
    if plus || d.starts_with("00") {
        if d.starts_with("00") {
            d = d[2..].to_string();
        }
        match reg {
            Some(r) if d.starts_with(r.cc) => {
                cc = r.cc.to_string();
                national = d[r.cc.len()..].trim_start_matches('0').to_string();
            }
            _ => {
                if d.len() < 8 || d.len() > 15 {
                    return None;
                }
                return if mobile_only && reg.is_some() { None } else { Some(format!("+{}", d)) };
            }
        }
    } else {
        let r = reg?;
        if d.starts_with(r.cc) && d.len() > r.cc.len() + 7 && !r.national_len.contains(&d.trim_start_matches('0').len()) {
            cc = r.cc.to_string();
            national = d[r.cc.len()..].trim_start_matches('0').to_string();
        } else {
            cc = r.cc.to_string();
            national = if r.trunk { d.trim_start_matches('0').to_string() } else { d.clone() };
        }
    }
    let r = match reg {
        Some(r) => r,
        None => return Some(format!("+{}{}", cc, national)),
    };
    if !r.national_len.contains(&national.len()) {
        return None;
    }
    if mobile_only && !r.mobile_prefix.is_empty() {
        if !r.mobile_prefix.iter().any(|p| national.starts_with(p)) || national.len() != r.national_len[0] {
            return None;
        }
    }
    Some(format!("+{}{}", cc, national))
}

/// Local form for the region: +9647701234567 → 07701234567.
pub fn local(e164: &str, region_code: &str) -> String {
    if let Some(r) = region(region_code) {
        let p = format!("+{}", r.cc);
        if let Some(rest) = e164.strip_prefix(&p) {
            return if r.trunk { format!("0{}", rest) } else { rest.to_string() };
        }
    }
    e164.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn samples_are_mobile_numbers() {
        for code in region_codes() {
            let a = sample(code, 0).unwrap();
            let b = sample(code, 1).unwrap();
            assert!(normalize(&a, code, true).is_some(), "{} {}", code, a);
            assert!(normalize(&b, code, true).is_some(), "{} {}", code, b);
            assert_ne!(normalize(&a, code, true), normalize(&b, code, true));
        }
    }
    #[test]
    fn iraq() {
        assert_eq!(normalize("07701234567", "IQ", true).as_deref(), Some("+9647701234567"));
        assert_eq!(normalize("+964 770 123 4567", "IQ", true).as_deref(), Some("+9647701234567"));
        assert_eq!(normalize("009647701234567", "IQ", false).as_deref(), Some("+9647701234567"));
        assert_eq!(normalize("٠٧٧٠١٢٣٤٥٦٧", "IQ", true).as_deref(), Some("+9647701234567"));
        assert_eq!(normalize("9647701234567", "IQ", true).as_deref(), Some("+9647701234567"));
        assert_eq!(normalize("7701234567", "IQ", true).as_deref(), Some("+9647701234567"));
        assert_eq!(normalize("0123", "IQ", false), None);
        assert_eq!(normalize("017123456", "IQ", true), None);
        assert_eq!(local("+9647701234567", "IQ"), "07701234567");
    }
}
