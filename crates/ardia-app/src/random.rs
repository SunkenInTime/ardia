use ardia_crypto::{Backend, Crypto};

pub(crate) fn fill(bytes: &mut [u8]) -> bool {
    Backend::fill_random(bytes).is_ok()
}

pub(crate) fn hex(bytes: usize) -> Option<String> {
    let mut raw = vec![0u8; bytes];
    fill(&mut raw).then(|| raw.iter().map(|byte| format!("{byte:02x}")).collect())
}

#[cfg(test)]
mod tests {
    #[test]
    fn this_os_has_a_random_source() {
        let first = super::hex(20).expect("random bytes");
        let second = super::hex(20).expect("random bytes");
        assert_eq!(first.len(), 40);
        assert_ne!(first, second);
    }
}
