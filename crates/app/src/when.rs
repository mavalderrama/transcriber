//! Dates as people say them, in this Mac's time.
use crate::i18n::tr;

#[derive(Clone, Copy)]
pub struct Local {
    pub year: i32,
    pub month: usize,
    pub day: i32,
    pub hour: i32,
    pub minute: i32,
    /// Days since an arbitrary one.
    number: i64,
}

pub fn now() -> u64 {
    std::time::SystemTime::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_secs())
}

pub fn local(seconds: u64) -> Local {
    let t = seconds as libc::time_t;
    // SAFETY: an all-zero tm is valid; the call reads the time and writes the struct.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        tm
    };
    Local {
        year: tm.tm_year + 1900,
        month: tm.tm_mon as usize,
        day: tm.tm_mday,
        hour: tm.tm_hour,
        minute: tm.tm_min,
        number: (seconds as i64 + tm.tm_gmtoff).div_euclid(86_400),
    }
}

const MONTHS: [(&str, &str); 12] = [
    ("enero", "January"),
    ("febrero", "February"),
    ("marzo", "March"),
    ("abril", "April"),
    ("mayo", "May"),
    ("junio", "June"),
    ("julio", "July"),
    ("agosto", "August"),
    ("septiembre", "September"),
    ("octubre", "October"),
    ("noviembre", "November"),
    ("diciembre", "December"),
];

fn month(m: usize) -> &'static str {
    tr(MONTHS[m % 12].0, MONTHS[m % 12].1)
}

/// The heading a transcript goes under in the library.
pub fn group(at: u64, now: u64) -> String {
    let (d, today) = (local(at), local(now));
    match today.number - d.number {
        ..=0 => tr("Hoy", "Today").into(),
        1 => tr("Ayer", "Yesterday").into(),
        2..=6 => tr("Últimos 7 días", "Last 7 days").into(),
        7..=30 => tr("Últimos 30 días", "Last 30 days").into(),
        _ => {
            let name = month(d.month);
            let name = name[..1].to_uppercase() + &name[1..];
            if d.year == today.year { name } else { format!("{name} {}", d.year) }
        }
    }
}

pub fn time(at: u64) -> String {
    let d = local(at);
    format!("{}:{:02}", d.hour, d.minute)
}

/// "Ayer, 13:40", "15 dic, 13:40"; with the year, if it's another.
pub fn short(at: u64, now: u64) -> String {
    let (d, today) = (local(at), local(now));
    let day = match today.number - d.number {
        ..=0 => tr("Hoy", "Today").into(),
        1 => tr("Ayer", "Yesterday").into(),
        _ => {
            let month = &month(d.month)[..3];
            let day = tr("{d} {m}", "{m} {d}").replace("{d}", &d.day.to_string()).replace("{m}", month);
            if d.year == today.year { day } else { format!("{day}{} {}", tr("", ","), d.year) }
        }
    };
    format!("{day}, {}", time(at))
}

/// "15 de diciembre, 13:40".
pub fn full(at: u64) -> String {
    let d = local(at);
    let day = match tr("es", "en") {
        "es" => format!("{} de {}", d.day, month(d.month)),
        _ => format!("{} {}", month(d.month), d.day),
    };
    format!("{day}, {}", time(at))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOON: u64 = 1_797_336_000; // mid-December 2026
    const DAY: u64 = 86_400;

    #[test]
    fn a_day_is_said_in_few_words() {
        let said = |at: u64| short(at, NOON).strip_suffix(&format!(", {}", time(at))).unwrap().to_owned();
        assert_eq!(said(NOON), tr("Hoy", "Today"));
        assert_eq!(said(NOON - DAY), tr("Ayer", "Yesterday"));
        let d = local(NOON - 2 * DAY).day;
        assert_eq!(said(NOON - 2 * DAY), tr("{} dic", "Dec {}").replace("{}", &d.to_string()));
        let d = local(NOON - 365 * DAY).day;
        assert_eq!(said(NOON - 365 * DAY), tr("{} dic 2025", "Dec {}, 2025").replace("{}", &d.to_string()));
        // a clock that was ahead
        assert_eq!(said(NOON + DAY), tr("Hoy", "Today"));
    }

    #[test]
    fn the_day_changes_at_midnight_here() {
        let d = local(NOON);
        let midnight = NOON - (d.hour * 3600 + d.minute * 60) as u64 - NOON % 60;
        assert_eq!(short(midnight, NOON), tr("Hoy, 0:00", "Today, 0:00"));
        assert_eq!(short(midnight - 60, NOON), tr("Ayer, 23:59", "Yesterday, 23:59"));
        assert_eq!(short(midnight - 60, midnight), tr("Ayer, 23:59", "Yesterday, 23:59"));
    }

    #[test]
    fn groups_go_back_in_time() {
        let noon = 1_797_336_000; // mid-December 2026
        let day = 86_400;
        let es = |back: u64| group(noon - back * day, noon);
        assert_eq!(es(0), tr("Hoy", "Today"));
        assert_eq!(es(1), tr("Ayer", "Yesterday"));
        assert_eq!(
            (es(3), es(20)),
            (tr("Últimos 7 días", "Last 7 days").into(), tr("Últimos 30 días", "Last 30 days").into())
        );
        assert!(es(60).starts_with(tr("Octubre", "October")) && es(700).ends_with("2025"));
    }
}
