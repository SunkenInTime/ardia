const NAME_LIMIT: usize = 255;

fn fnv(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .copied()
        .fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        })
}

pub fn content_tag(bytes: &[u8]) -> String {
    format!("{:016x}", fnv(bytes))
}

fn prefix_within(text: &str, bytes: usize) -> &str {
    let mut end = text.len().min(bytes);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

pub fn kept_name(name: &str, tag: &str) -> String {
    let suffix = format!(".{}.kept", prefix_within(tag, 16));
    let full = format!("{name}{suffix}");
    if full.len() <= NAME_LIMIT {
        return full;
    }
    let tag = format!(".{:016x}{suffix}", fnv(name.as_bytes()));
    let cut = prefix_within(name, NAME_LIMIT - tag.len());
    format!("{cut}{tag}")
}
