use std::time::Duration;

const LENGTH: usize = 256;
const PAUSES_MS: [u64; 4] = [1, 2, 4, 8];

pub(crate) fn text_of(name: &str) -> String {
    let mut text = format!("{name}\r\n");
    let missing = text.len().next_multiple_of(LENGTH) - text.len();
    text.push_str(&" ".repeat(missing));
    text
}

pub(crate) fn read_whole(
    mut read: impl FnMut() -> Option<Vec<u8>>,
    mut pause: impl FnMut(Duration),
) -> Option<String> {
    for wait in PAUSES_MS {
        let bytes = read()?;
        if let Some(name) = name_in(&bytes).filter(|_| bytes.contains(&b'\n')) {
            return Some(name);
        }
        pause(Duration::from_millis(wait));
    }
    name_in(&read()?)
}

fn name_in(bytes: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?;
    let (name, rest) = text.split_once('\n').unwrap_or((text, ""));
    let name = name.trim();
    let alone = rest.chars().all(|c| c.is_whitespace() || c == '\0');
    (alone && !name.is_empty() && !name.contains(['\r', '\0'])).then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn earlier_text_of(name: &str) -> String {
        format!("{name}\r\n")
    }

    fn with_the_length_of(text: &str, other: &str) -> Vec<u8> {
        let mut seen = text.as_bytes().to_vec();
        seen.resize(other.len(), 0);
        seen
    }

    fn names() -> impl Iterator<Item = String> {
        [1, 5, 40, 64, 90, 200, 254, 255, 300, 600]
            .into_iter()
            .map(|length| "0123456789".repeat(60)[..length].to_owned())
    }

    #[test]
    fn a_change_never_shows_a_name_that_was_not_written() {
        for old in names() {
            for new in names() {
                for before in [text_of(&old), earlier_text_of(&old)] {
                    let after = text_of(&new);
                    for half in [
                        with_the_length_of(&before, &after),
                        with_the_length_of(&after, &before),
                    ] {
                        let mut looks = [half, after.clone().into_bytes()].into_iter();
                        let read = read_whole(|| looks.next(), |_| {});
                        let read = read.expect("a name");
                        assert!(read == old || read == new, "{old} to {new}: {read}");
                    }
                }
            }
        }
    }

    #[test]
    fn every_name_ardia_makes_gives_a_file_of_one_length() {
        for length in 1..=61 {
            let name = "9".repeat(length);
            let text = text_of(&name);
            assert_eq!(text.len(), LENGTH);
            assert_eq!(text.lines().next(), Some(name.as_str()));
            assert_eq!(text.trim(), name, "an earlier Ardia reads it, too");
        }
    }

    #[test]
    fn a_file_without_a_line_end_is_read_again_and_then_taken_as_it_is() {
        let (mut reads, mut waited) = (0, Duration::ZERO);
        let read = read_whole(
            || {
                reads += 1;
                Some(b"1.0.0".to_vec())
            },
            |wait| waited += wait,
        );
        assert_eq!(read.as_deref(), Some("1.0.0"));
        assert_eq!((reads, waited), (5, Duration::from_millis(15)));
        for refused in ["", "\r\n", "a\nb", "a\0b\r\n", "a\rb\r\n"] {
            let read = read_whole(|| Some(refused.into()), |_| {});
            assert_eq!(read, None, "{refused:?}");
        }
        assert_eq!(read_whole(|| None, |_| panic!("there is no file")), None);
    }
}
