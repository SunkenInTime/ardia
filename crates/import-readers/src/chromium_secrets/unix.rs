use zeroize::Zeroizing;

pub(super) fn dpapi_open(_value: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    None
}
