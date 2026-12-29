use rustyard_core::config::Locale;

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

#[cfg(test)]
pub(super) fn day(stamp: &str) -> Option<String> {
    day_in(Locale::En, stamp)
}

pub(super) fn day_in(locale: Locale, stamp: &str) -> Option<String> {
    let date = stamp.get(..10)?;
    let number = |from: usize, to: usize| -> Option<usize> {
        let digits = &date.as_bytes()[from..to];
        digits
            .iter()
            .all(u8::is_ascii_digit)
            .then(|| digits.iter().fold(0, |n, d| n * 10 + usize::from(d - b'0')))
    };
    let dashes = [4, 7].iter().all(|i| date.as_bytes()[*i] == b'-');
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let name = MONTHS.get(month.checked_sub(1)?)?;
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let last = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    if !(dashes && (1..=last).contains(&day)) {
        return None;
    }
    Some(match locale {
        Locale::En => format!("{name} {day}, {year}"),
        Locale::Uk => {
            let months = [
                "січ.",
                "лют.",
                "бер.",
                "квіт.",
                "трав.",
                "черв.",
                "лип.",
                "серп.",
                "вер.",
                "жовт.",
                "лист.",
                "груд.",
            ];
            format!("{day} {} {year} р.", months[month - 1])
        }
        Locale::Ru => {
            let months = [
                "янв.",
                "февр.",
                "мар.",
                "апр.",
                "мая",
                "июня",
                "июля",
                "авг.",
                "сент.",
                "окт.",
                "нояб.",
                "дек.",
            ];
            format!("{day} {} {year} г.", months[month - 1])
        }
        Locale::Tr => {
            let months = [
                "Ocak", "Şubat", "Mart", "Nisan", "Mayıs", "Haziran", "Temmuz", "Ağustos", "Eylül", "Ekim", "Kasım",
                "Aralık",
            ];
            format!("{day} {} {year}", months[month - 1])
        }
        Locale::Vi => format!("{day} thg {month}, {year}"),
        Locale::ZhCn | Locale::Ja => format!("{year}年{month}月{day}日"),
    })
}

#[cfg(test)]
pub(super) fn in_text(s: &str) -> String {
    in_text_in(Locale::En, s)
}

pub(super) fn in_text_in(locale: Locale, s: &str) -> String {
    let in_word = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '/');
    let part_of_word = |c: char| in_word(c) || c == '.';
    let mut out = String::new();
    let mut rest = s;
    while let Some(c) = rest.chars().next() {
        let starts_word = !out.ends_with(part_of_word);
        let ends_word = || {
            let after = &rest[10..];
            !(after.starts_with(in_word) || after.strip_prefix('.').is_some_and(|s| s.starts_with(in_word)))
        };
        match day_in(locale, rest).filter(|_| starts_word && ends_word()) {
            Some(date) => {
                out.push_str(&date);
                rest = &rest[10..];
            }
            None => {
                out.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_date_reads_month_day_and_year() {
        assert_eq!(day("2026-12-21T09:30:00Z").as_deref(), Some("Dec 21, 2026"));
        assert_eq!(day("2026-01-05").as_deref(), Some("Jan 5, 2026"));
        assert_eq!(day("2024-02-29").as_deref(), Some("Feb 29, 2024"));
        assert_eq!(day("2000-02-29").as_deref(), Some("Feb 29, 2000"));
    }

    #[test]
    fn a_malformed_date_is_none() {
        for bad in [
            "",
            "yesterday",
            "2026-12",
            "2026-13-01",
            "2026-00-10",
            "2026-12-00",
            "2026-12-32",
            "2026-02-29",
            "2026-02-30",
            "2026-02-31",
            "2026-04-31",
            "1900-02-29",
            "2026/12/21",
            "2026-1é-21",
            "+026-12-21",
        ] {
            assert_eq!(day(bad), None, "{bad}");
        }
    }

    #[test]
    fn only_whole_dates_in_a_sentence_are_rewritten() {
        assert_eq!(
            in_text("Started on macOS (2026-12-18). Seen “2026-12-19”, checked 2026-12-20."),
            "Started on macOS (Dec 18, 2026). Seen “Dec 19, 2026”, checked Dec 20, 2026."
        );
        assert_eq!(in_text("released 2026-12-18."), "released Dec 18, 2026.");
        for same in [
            "tool-2026-12-18.zip",
            "v2026-12-18",
            "2026-12-18-nightly",
            "2026-12-18.tar",
            "é 2026-99-18",
        ] {
            assert_eq!(in_text(same), same);
        }
    }

    #[test]
    fn russian_dates_keep_validation_and_identifiers() {
        assert_eq!(day_in(Locale::Ru, "2026-12-21").as_deref(), Some("21 дек. 2026 г."));
        assert_eq!(day_in(Locale::Uk, "2026-01-21").as_deref(), Some("21 січ. 2026 р."));
        assert_eq!(day_in(Locale::Uk, "2026-09-21").as_deref(), Some("21 вер. 2026 р."));
        assert_eq!(day_in(Locale::Uk, "2026-11-21").as_deref(), Some("21 лист. 2026 р."));
        assert_eq!(day_in(Locale::Uk, "2026-12-21").as_deref(), Some("21 груд. 2026 р."));
        assert_eq!(day_in(Locale::Ru, "2024-02-29").as_deref(), Some("29 февр. 2024 г."));
        assert_eq!(day_in(Locale::Ru, "2026-02-29"), None);
        let data = "https://example.com/2026-12-21 v2026-12-21 2026-12-21T09:30:00Z";
        assert_eq!(in_text_in(Locale::Ru, data), data);
    }

    #[test]
    fn turkish_dates_keep_validation_and_identifiers() {
        assert_eq!(day_in(Locale::Tr, "2026-12-29").as_deref(), Some("29 Aralık 2026"));
        assert_eq!(day_in(Locale::Tr, "2026-01-05").as_deref(), Some("5 Ocak 2026"));
        assert_eq!(day_in(Locale::Tr, "2024-02-29").as_deref(), Some("29 Şubat 2024"));
        assert_eq!(day_in(Locale::Tr, "2026-02-29"), None);
        let data = "https://example.com/2026-12-21 v2026-12-21 2026-12-21T09:30:00Z";
        assert_eq!(in_text_in(Locale::Tr, data), data);
        assert_eq!(in_text_in(Locale::Tr, "Kontrol 2026-12-18."), "Kontrol 18 Aralık 2026.");
    }

    #[test]
    fn vietnamese_dates_keep_validation_and_identifiers() {
        assert_eq!(day_in(Locale::Vi, "2026-12-21").as_deref(), Some("21 thg 12, 2026"));
        assert_eq!(day_in(Locale::Vi, "2024-02-29").as_deref(), Some("29 thg 2, 2024"));
        assert_eq!(day_in(Locale::Vi, "2026-02-29"), None);
        let data = "https://example.com/2026-12-21 v2026-12-21 2026-12-21T09:30:00Z";
        assert_eq!(in_text_in(Locale::Vi, data), data);
    }

    #[test]
    fn dates_format_for_chinese_and_japanese() {
        assert_eq!(day_in(Locale::ZhCn, "2026-12-21").as_deref(), Some("2026年12月21日"));
        assert_eq!(day_in(Locale::Ja, "2026-01-05").as_deref(), Some("2026年1月5日"));
        assert_eq!(
            in_text_in(Locale::ZhCn, "发布于 2026-12-18。"),
            "发布于 2026年12月18日。"
        );
        assert_eq!(
            in_text_in(Locale::Ja, "確認日：2026-12-20。"),
            "確認日：2026年12月20日。"
        );
    }
}
