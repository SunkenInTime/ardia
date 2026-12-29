use ardia_crypto::{Backend, Crypto};

pub(crate) fn bytes<const N: usize>() -> Option<[u8; N]> {
    let mut out = [0; N];
    Backend::fill_random(&mut out).ok()?;
    Some(out)
}

pub(crate) fn hex<const N: usize>() -> Option<String> {
    bytes::<N>().map(|bytes| bytes.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    #[test]
    fn this_system_gives_random_bytes_that_never_repeat() {
        let seen: HashSet<[u8; 16]> = (0..1000)
            .map(|_| super::bytes().expect("this system has a random source"))
            .collect();
        assert_eq!(seen.len(), 1000);
        let spelled = super::hex::<20>().expect("this system has a random source");
        assert_eq!(spelled.len(), 40);
        assert!(spelled.bytes().all(|b| b.is_ascii_hexdigit()));
    }
}
