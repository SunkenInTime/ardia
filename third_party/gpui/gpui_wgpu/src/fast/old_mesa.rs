pub(crate) fn try_last<T>(adapters: &mut [T], presents_nothing: impl FnMut(&T) -> bool) {
    adapters.sort_by_cached_key(presents_nothing);
}

pub(crate) fn presents_nothing(
    vulkan: bool,
    driver: &str,
    driver_info: &str,
    can_be_opaque: impl FnOnce() -> bool,
) -> bool {
    vulkan && is_old_llvmpipe(driver, driver_info) && !can_be_opaque()
}

fn is_old_llvmpipe(driver: &str, driver_info: &str) -> bool {
    driver == "llvmpipe" && mesa_version(driver_info).is_some_and(|version| version < [24, 0, 2])
}

fn mesa_version(driver_info: &str) -> Option<[u32; 3]> {
    let version = driver_info.strip_prefix("Mesa ")?;
    let end = version.find(|c: char| !c.is_ascii_digit() && c != '.');
    let mut parts = version[..end.unwrap_or(version.len())].split('.');
    let mut part = || parts.next()?.parse().ok();
    Some([part()?, part()?, part()?])
}

#[cfg(test)]
mod tests {
    use super::{is_old_llvmpipe, mesa_version, presents_nothing, try_last};

    #[test]
    fn only_old_software_vulkan_in_a_window_with_alpha_goes_behind_opengl() {
        let old = "Mesa 23.2.1-1ubuntu3.1~22.04.4 (LLVM 15.0.7)";
        let new = "Mesa 24.0.2";
        let order = |driver_info: &str, can_be_opaque: bool| {
            let mut adapters = ["vulkan", "opengl", "other"];
            try_last(&mut adapters, |adapter| {
                let vulkan = *adapter == "vulkan";
                presents_nothing(vulkan, "llvmpipe", driver_info, || can_be_opaque)
            });
            adapters
        };
        assert_eq!(order(old, false), ["opengl", "other", "vulkan"]);
        assert_eq!(order(old, true), ["vulkan", "opengl", "other"]);
        assert_eq!(order(new, false), ["vulkan", "opengl", "other"]);
        assert!(!presents_nothing(true, "radv", old, || false));
        presents_nothing(true, "llvmpipe", new, || panic!("asked a working driver"));
    }

    #[test]
    fn only_llvmpipe_before_mesa_24_0_2_is_old() {
        let ubuntu_22_04 = "Mesa 23.2.1-1ubuntu3.1~22.04.4 (LLVM 15.0.7)";
        assert!(is_old_llvmpipe("llvmpipe", ubuntu_22_04));
        assert!(is_old_llvmpipe("llvmpipe", "Mesa 24.0.1"));
        assert!(!is_old_llvmpipe("llvmpipe", "Mesa 24.0.2"));
        assert!(!is_old_llvmpipe("llvmpipe", "Mesa 25.2.8 (LLVM 20.1.2)"));
        assert!(!is_old_llvmpipe("llvmpipe", ""));
        assert!(!is_old_llvmpipe("radv", ubuntu_22_04));
    }

    #[test]
    fn mesa_versions_are_read_from_the_driver_info() {
        assert_eq!(mesa_version("Mesa 22.3.6 (LLVM 15.0.6)"), Some([22, 3, 6]));
        assert_eq!(mesa_version("Mesa 24.0.2"), Some([24, 0, 2]));
        assert_eq!(mesa_version("Mesa 24.0.0-rc2 (git-1234)"), Some([24, 0, 0]));
        assert_eq!(mesa_version("550.54.14"), None);
        assert_eq!(mesa_version("Mesa"), None);
    }
}
