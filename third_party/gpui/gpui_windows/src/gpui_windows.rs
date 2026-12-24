#![cfg(target_os = "windows")]

mod clipboard;
mod destination_list;
mod dialog;
mod direct_manipulation;
mod direct_write;
mod directx_atlas;
mod directx_devices;
mod directx_renderer;
mod dispatcher;
mod display;
mod events;
mod external_drag;
mod external_drop;
mod fast;
mod foreign_window_shade;
mod keyboard;
mod native_views;
mod platform;
mod system_notifications;
mod system_settings;
mod taskbar_icon;
mod taskbar_progress;
mod util;
mod vsync;
mod window;
mod window_frame;
mod window_icon;
mod wrapper;

pub(crate) use clipboard::*;
pub(crate) use destination_list::*;
pub(crate) use direct_write::*;
pub(crate) use directx_atlas::*;
pub(crate) use directx_devices::*;
pub(crate) use directx_renderer::FontInfo;
pub(crate) use directx_renderer::*;
pub(crate) use dispatcher::*;
pub(crate) use display::*;
pub(crate) use events::*;
pub(crate) use keyboard::*;
pub(crate) use native_views::*;
pub(crate) use platform::*;
pub(crate) use system_notifications::*;
pub(crate) use system_settings::*;
pub(crate) use util::*;
pub(crate) use vsync::*;
pub(crate) use window::*;
pub(crate) use wrapper::*;

pub use destination_list::{JumpListTask, set_jump_list_tasks};
pub use events::key_down_keystroke;
pub use platform::{WindowsPlatform, pre_translate_message};
pub use taskbar_icon::use_taskbar_icon_file;
pub use taskbar_progress::{TaskbarProgress, set_taskbar_progress};
pub use windows::Win32::UI::WindowsAndMessaging::MSG;

pub(crate) use windows::Win32::Foundation::HWND;
