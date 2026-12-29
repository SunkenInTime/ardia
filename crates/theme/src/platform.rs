pub(crate) const MONO_FAMILY: &str = mono_family(cfg!(target_os = "macos"), cfg!(windows));

const fn mono_family(mac: bool, windows: bool) -> &'static str {
    if mac {
        "Menlo"
    } else if windows {
        "Consolas"
    } else {
        "monospace"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_os_keeps_its_own_monospace_font() {
        assert_eq!(mono_family(true, false), "Menlo");
        assert_eq!(mono_family(false, true), "Consolas");
        assert_eq!(mono_family(false, false), "monospace");
    }
}
