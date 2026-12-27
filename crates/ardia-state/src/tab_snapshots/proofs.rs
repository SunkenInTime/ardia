use super::disk::{HEADER_LEN, parse};

#[kani::proof]
#[kani::unwind(8)]
fn any_snapshot_file_is_refused_or_read_whole_without_a_panic() {
    let bytes: [u8; HEADER_LEN + 3] = kani::any();
    let len: usize = kani::any();
    kani::assume(len <= bytes.len());
    let read = parse(&bytes[..len]);
    assert_eq!(read.is_some(), len > HEADER_LEN && bytes[..6] == *b"ARTSv1");
    if let Some((_, picture)) = read {
        assert_eq!(HEADER_LEN + picture.len(), len);
    }
}
