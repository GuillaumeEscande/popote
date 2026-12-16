//! Small parsing helpers shared by adapters.

/// Parse an ISO 8601 duration (`PT1H30M`, `P0DT20M`) into minutes.
pub fn iso_duration_minutes(s: &str) -> Option<u32> {
    let s = s.trim().to_ascii_uppercase();
    let rest = s.strip_prefix('P')?;
    let (date, time) = match rest.split_once('T') {
        Some((d, t)) => (d, t),
        None => (rest, ""),
    };
    let mut minutes = 0f64;
    let mut num = String::new();
    for c in date.chars() {
        if c.is_ascii_digit() || c == '.' {
            num.push(c);
        } else {
            let v: f64 = num.parse().ok()?;
            num.clear();
            if c == 'D' {
                minutes += v * 1440.0;
            }
        }
    }
    for c in time.chars() {
        if c.is_ascii_digit() || c == '.' {
            num.push(c);
        } else {
            let v: f64 = num.parse().ok()?;
            num.clear();
            match c {
                'H' => minutes += v * 60.0,
                'M' => minutes += v,
                'S' => minutes += v / 60.0,
                _ => {}
            }
        }
    }
    (minutes > 0.0).then_some(minutes.round() as u32)
}

/// Parse a French human duration: "1 h 30", "40 min", "1h".
pub fn fr_duration_minutes(s: &str) -> Option<u32> {
    let s = s.to_lowercase().replace(' ', "");
    let mut total = 0u32;
    let mut num = String::new();
    let mut seen = false;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_ascii_digit() {
            num.push(c);
        } else if c == 'h' {
            total += num.parse::<u32>().ok()? * 60;
            num.clear();
            seen = true;
        } else if c == 'm' {
            total += num.parse::<u32>().ok()?;
            num.clear();
            seen = true;
            while chars.peek().is_some_and(|c| c.is_alphabetic()) {
                chars.next();
            }
        }
    }
    if !num.is_empty() && seen {
        total += num.parse::<u32>().ok()?; // "1h30"
    }
    (total > 0).then_some(total)
}

/// Collapse whitespace and trim.
pub fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso() {
        assert_eq!(iso_duration_minutes("PT1H30M"), Some(90));
        assert_eq!(iso_duration_minutes("PT20M"), Some(20));
        assert_eq!(iso_duration_minutes("P0DT0H0M"), None);
    }

    #[test]
    fn fr() {
        assert_eq!(fr_duration_minutes("1 h 30"), Some(90));
        assert_eq!(fr_duration_minutes("40 min"), Some(40));
        assert_eq!(fr_duration_minutes("2h"), Some(120));
    }
}
