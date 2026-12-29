#[derive(Clone, Copy)]
pub struct Scale {
    first: f64,
    last: f64,
    unit: &'static str,
    lowest: Option<&'static str>,
}

impl Scale {
    pub const PERCENT: Self = Self::new(0.0, 100.0, "%");

    pub const fn new(first: f64, last: f64, unit: &'static str) -> Self {
        Self {
            first,
            last,
            unit,
            lowest: None,
        }
    }

    pub const fn lowest(mut self, word: &'static str) -> Self {
        self.lowest = Some(word);
        self
    }

    pub fn shown(&self, fraction: f32) -> String {
        let number = (self.first + f64::from(fraction) * (self.last - self.first)).round();
        match self.lowest {
            Some(word) if number <= self.first => word.to_owned(),
            _ => format!("{number:.0}{}", self.unit),
        }
    }

    pub fn fraction_in(&self, text: &str) -> Option<f64> {
        let lowest = self
            .lowest
            .is_some_and(|word| word.eq_ignore_ascii_case(text.trim()));
        let number = if lowest {
            self.first
        } else {
            number_in(text, self.unit)?
        };
        Some((number - self.first) / (self.last - self.first))
    }
}

pub fn number_in(text: &str, unit: &str) -> Option<f64> {
    let text = text.trim().to_lowercase();
    let number = text.strip_suffix(unit.trim()).unwrap_or(&text).trim_end();
    number
        .parse()
        .ok()
        .filter(|number: &f64| number.is_finite())
}

#[cfg(test)]
pub(super) fn assert_reads_back(
    shown: &str,
    read: Option<f64>,
    range: std::ops::RangeInclusive<f64>,
    show: &impl Fn(f64) -> String,
) {
    let again = read.filter(|read| range.contains(read)).map(show);
    assert_eq!(
        again.as_deref(),
        Some(shown),
        "a control shows {shown:?}, but reads that text as {read:?}"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCALES: [Scale; 5] = [
        Scale::PERCENT,
        Scale::new(75.0, 140.0, "%"),
        Scale::new(11.0, 20.0, " pt"),
        Scale::new(0.0, 12.0, " pt").lowest("None"),
        Scale::new(0.0, 100.0, " %").lowest("Off"),
    ];

    #[test]
    fn every_text_a_scale_shows_reads_back_as_the_same_place() {
        for scale in SCALES {
            for number in scale.first as i32..=scale.last as i32 {
                let place = (f64::from(number) - scale.first) / (scale.last - scale.first);
                let shown = scale.shown(place as f32);
                let unit = scale.unit.trim();
                for text in [
                    shown.clone(),
                    shown.to_uppercase(),
                    format!("  {shown} "),
                    format!("{number}"),
                    format!("{number}{unit}"),
                    format!("{number}  {unit}"),
                    format!("{number}.0 {unit}"),
                ] {
                    assert_eq!(scale.fraction_in(&text), Some(place), "{text:?}");
                }
            }
        }
    }

    #[test]
    fn text_that_is_no_amount_of_the_scale_is_not_read() {
        for scale in SCALES {
            for text in [
                "", " ", "loud", "NaN", "inf", "-inf", "infinity", "%", "pt", "5 em", "5 5",
                "1:00", "#00ff00", "50 %%",
            ] {
                assert_eq!(scale.fraction_in(text), None, "{text:?}");
            }
        }
        assert_eq!(Scale::new(11.0, 20.0, " pt").fraction_in("14 %"), None);
        assert_eq!(Scale::PERCENT.fraction_in("14 pt"), None);
        assert_eq!(Scale::PERCENT.fraction_in("Off"), None);
    }

    #[test]
    fn the_lowest_word_is_shown_only_at_the_lowest_number() {
        let frame = Scale::new(0.0, 12.0, " pt").lowest("None");
        assert_eq!(frame.shown(0.0), "None");
        assert_eq!(frame.shown(1.0 / 12.0), "1 pt");
        assert_eq!(
            Scale::new(0.0, 100.0, " %").lowest("Off").shown(0.5),
            "50 %"
        );
        assert_eq!(Scale::PERCENT.shown(0.0), "0%");
    }

    fn check(scale: Scale, fraction: f32, read: impl Fn(&str) -> Option<f64>) {
        let show = |fraction: f64| scale.shown(fraction as f32);
        let shown = scale.shown(fraction);
        assert_reads_back(&shown, read(&shown), 0.0..=1.0, &show);
    }

    #[test]
    fn a_control_that_reads_its_own_text_passes_between_two_texts_too() {
        for scale in SCALES {
            for thousandth in 0..=1000 {
                let read = |text: &str| scale.fraction_in(text);
                check(scale, thousandth as f32 / 1000.0, read);
            }
        }
    }

    #[test]
    #[should_panic(expected = "but reads that text as None")]
    fn a_control_that_cannot_read_its_own_text_fails_its_test() {
        check(Scale::PERCENT, 0.5, |text| number_in(text, "pt"));
    }

    #[test]
    #[should_panic(expected = "but reads that text as Some(50.0)")]
    fn a_control_that_reads_another_scale_fails_its_test() {
        check(Scale::PERCENT, 0.5, |text| number_in(text, "%"));
    }

    #[test]
    #[should_panic(expected = "but reads that text as Some(0.25)")]
    fn a_control_that_reads_another_place_on_its_scale_fails_its_test() {
        check(Scale::PERCENT, 0.75, |text| {
            Scale::PERCENT
                .fraction_in(text)
                .map(|fraction| 1.0 - fraction)
        });
    }
}
