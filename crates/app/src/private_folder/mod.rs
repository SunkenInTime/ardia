#[cfg_attr(unix, path = "unix.rs")]
#[cfg_attr(not(unix), path = "non_unix.rs")]
mod platform;

pub use platform::ensure;

#[cfg(test)]
mod tests;
