pub use import_readers::dpapi::{protect, unprotect};
use zeroize::Zeroizing;

use super::sealed_folder::Sealer;

pub struct Dpapi;

impl Sealer for Dpapi {
    fn seal(&self, plain: &[u8], entropy: &str) -> Result<Vec<u8>, String> {
        protect(plain, Some(entropy.as_bytes()), "Ardia secret")
    }

    fn open(&self, sealed: &[u8], entropy: &str) -> Option<Zeroizing<Vec<u8>>> {
        unprotect(sealed, Some(entropy.as_bytes()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpapi_binds_a_secret_to_its_entropy_and_this_user() {
        let sealed = protect(b"token", Some(b"purpose/a"), "Ardia test").unwrap();
        assert_ne!(sealed.as_slice(), b"token");
        assert_eq!(
            unprotect(&sealed, Some(b"purpose/a")).unwrap().as_slice(),
            b"token"
        );
        assert!(unprotect(&sealed, Some(b"purpose/b")).is_none());
        assert!(unprotect(&sealed, None).is_none());
        assert!(unprotect(b"not sealed", None).is_none());
        assert!(unprotect(&[], None).is_none());
        let unbound = protect(b"key", None, "Ardia test").unwrap();
        assert_eq!(unprotect(&unbound, None).unwrap().as_slice(), b"key");
    }
}
