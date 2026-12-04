//! Numbers, times and dates the way the Polish SoundCloud shows them.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const LOCALE: &str = "pl";

pub fn time(duration: Duration) -> String {
    let s = duration.as_secs();
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

/// 889, 3.587, 25,4K, 155K, 6,47M
pub fn count(n: u64) -> String {
    let (value, unit) = match n {
        0..1_000 => return n.to_string(),
        1_000..10_000 => return format!("{}.{:03}", n / 1000, n % 1000),
        10_000..1_000_000 => (n as f64 / 1e3, "K"),
        _ => (n as f64 / 1e6, "M"),
    };
    // Three significant digits, cut rather than rounded.
    let decimals: usize = if value >= 100. {
        0
    } else if value >= 10. {
        1
    } else {
        2
    };
    let scale = 10f64.powi(decimals as i32);
    let text = format!("{:.decimals$}", (value * scale + 1e-6).floor() / scale);
    let text = if decimals > 0 { text.trim_end_matches('0').trim_end_matches('.') } else { &text };
    text.replace('.', ",") + unit
}

/// 1 odtworzenie, 3 odtworzenia, 568 odtworzeń
pub fn plays(n: u64) -> String {
    format!("{} {}", count(n), plural(n, ["odtworzenie", "odtworzenia", "odtworzeń"]))
}

fn plural(n: u64, [one, few, many]: [&'static str; 3]) -> &'static str {
    match (n, n % 10, n % 100) {
        (1, ..) => one,
        (_, 2..=4, rest) if !(12..=14).contains(&rest) => few,
        _ => many,
    }
}

/// How long ago an ISO 8601 UTC timestamp was.
pub fn ago(timestamp: &str) -> Option<String> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs() as i64;
    Some(elapsed(now - unix_time(timestamp)?))
}

fn elapsed(seconds: i64) -> String {
    let units = [
        (365 * 86400, ["rok", "lata", "lat"]),
        (30 * 86400, ["miesiąc", "miesiące", "miesięcy"]),
        (86400, ["dzień", "dni", "dni"]),
        (3600, ["godzina", "godziny", "godzin"]),
        (60, ["minuta", "minuty", "minut"]),
    ];
    let found = units.into_iter().find(|(size, _)| seconds >= *size);
    found.map_or("przed chwilą".into(), |(size, words)| {
        let n = seconds / size;
        format!("{n} {} temu", plural(n as u64, words))
    })
}

fn unix_time(timestamp: &str) -> Option<i64> {
    let mut parts = timestamp.split(['-', 'T', ':', 'Z']).map(|p| p.parse::<i64>().ok());
    let mut next = || parts.next().flatten();
    let (y, m, d, h, min, s) = (next()?, next()?, next()?, next()?, next()?, next()?);
    // Days since 1970, counting years from March so that leap days come last.
    let (y, m) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) };
    let days = y * 365 + y / 4 - y / 100 + y / 400 + (m * 153 + 2) / 5 + d - 1 - 719_468;
    Some(days * 86400 + h * 3600 + min * 60 + s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_like_the_site() {
        let cases = [
            (889, "889"),
            (3_587, "3.587"),
            (25_400, "25,4K"),
            (155_000, "155K"),
            (6_470_000, "6,47M"),
            (11_900_000, "11,9M"),
            (2_000_000, "2M"),
            (200_000_000, "200M"),
        ];
        for (n, text) in cases {
            assert_eq!(count(n), text);
        }
    }

    #[test]
    fn dates() {
        assert_eq!(unix_time("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(unix_time("2026-11-27T03:53:28Z"), Some(1_795_751_608));
        assert_eq!(unix_time("soon"), None);
        assert_eq!(elapsed(2 * 365 * 86400), "2 lata temu");
        assert_eq!(elapsed(6 * 365 * 86400), "6 lat temu");
        assert_eq!(elapsed(31 * 86400), "1 miesiąc temu");
        assert_eq!(elapsed(22 * 60), "22 minuty temu");
    }
}
