#[cfg(windows)]
pub const ARDIA_APP_LIBRARY_NAME: &str = "ArdiaApp.dll";
#[cfg(not(windows))]
pub const ARDIA_APP_LIBRARY_NAME: &str = "libardia_app.so";
