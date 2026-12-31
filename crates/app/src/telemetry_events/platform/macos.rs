use mach2::kern_return::KERN_SUCCESS;
use mach2::task::task_info;
use mach2::task_info::{TASK_VM_INFO, task_vm_info};
use mach2::traps::mach_task_self;
use objc2_metal::{MTLCreateSystemDefaultDevice, MTLDevice};

use crate::telemetry_events::platform::{GpuWakeups, Graphics};
use crate::telemetry_events::thermal_label;

pub(crate) use crate::update_prewarm::last_run_for_current_build as update_prewarm;

type DisplayId = u32;

const LAUNCHD: libc::pid_t = 1;
const MAX_PROCESSES: usize = 16_384;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGGetActiveDisplayList(max: u32, displays: *mut DisplayId, count: *mut u32) -> i32;
    fn CGDisplayCopyDisplayMode(display: DisplayId) -> *mut std::ffi::c_void;
    fn CGDisplayModeGetWidth(mode: *mut std::ffi::c_void) -> usize;
    fn CGDisplayModeGetPixelWidth(mode: *mut std::ffi::c_void) -> usize;
    fn CGDisplayModeRelease(mode: *mut std::ffi::c_void);
}

pub(crate) fn chip() -> Option<String> {
    let name = c"machdep.cpu.brand_string";
    let mut size = 0usize;
    if unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            std::ptr::null_mut(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    } != 0
        || size == 0
    {
        return None;
    }
    let mut buffer = vec![0u8; size];
    if unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            buffer.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    } != 0
    {
        return None;
    }
    let text = String::from_utf8_lossy(&buffer[..size])
        .trim_end_matches('\0')
        .trim()
        .to_owned();
    Some(text).filter(|t| !t.is_empty())
}

pub(crate) fn pressure_level() -> Option<i64> {
    let name = c"kern.memorystatus_vm_pressure_level";
    let mut value: i32 = 0;
    let mut size = std::mem::size_of::<i32>();
    let ok = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            (&mut value as *mut i32).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    } == 0;
    ok.then_some(i64::from(value))
}

#[allow(deprecated)]
pub fn running_image_uuid() -> Option<String> {
    const LC_UUID: u32 = 0x1b;
    const HEADER_64: usize = 32;
    let header = unsafe { libc::_dyld_get_image_header(0) };
    if header.is_null() {
        return None;
    }
    let commands = unsafe { (*header).ncmds };
    let mut at = unsafe { header.cast::<u8>().add(HEADER_64) };
    for _ in 0..commands {
        let (cmd, size) = unsafe {
            (
                at.cast::<u32>().read_unaligned(),
                at.cast::<u32>().add(1).read_unaligned(),
            )
        };
        if cmd == LC_UUID {
            let mut bytes = [0u8; 16];
            unsafe { std::ptr::copy_nonoverlapping(at.add(8), bytes.as_mut_ptr(), 16) };
            return Some(uuid::Uuid::from_bytes(bytes).hyphenated().to_string());
        }
        if size == 0 {
            return None;
        }
        at = unsafe { at.add(size as usize) };
    }
    None
}

pub(crate) fn thermal_state() -> Option<&'static str> {
    use objc2::runtime::AnyObject;
    let info: *mut AnyObject =
        unsafe { objc2::msg_send![objc2::class!(NSProcessInfo), processInfo] };
    if info.is_null() {
        return None;
    }
    let state: isize = unsafe { objc2::msg_send![info, thermalState] };
    thermal_label(state)
}

pub(crate) fn graphics() -> Option<Graphics> {
    let gpu = MTLCreateSystemDefaultDevice().map(|device| device.name().to_string());
    let (displays, scale) = displays();
    Some(Graphics {
        gpu,
        displays,
        scale,
    })
}

fn displays() -> (u32, f64) {
    let mut count = 0u32;
    unsafe { CGGetActiveDisplayList(0, std::ptr::null_mut(), &mut count) };
    let mut ids = vec![0u32; count as usize];
    unsafe { CGGetActiveDisplayList(count, ids.as_mut_ptr(), &mut count) };
    let scale = ids
        .iter()
        .take(count as usize)
        .filter_map(|id| {
            let mode = unsafe { CGDisplayCopyDisplayMode(*id) };
            if mode.is_null() {
                return None;
            }
            let width = unsafe { CGDisplayModeGetWidth(mode) };
            let pixels = unsafe { CGDisplayModeGetPixelWidth(mode) };
            unsafe { CGDisplayModeRelease(mode) };
            (width > 0).then(|| pixels as f64 / width as f64)
        })
        .fold(0.0, f64::max);
    (count, scale)
}

fn rusage(pid: libc::pid_t) -> Option<libc::rusage_info_v4> {
    let mut info: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
    let read = unsafe {
        libc::proc_pid_rusage(
            pid,
            libc::RUSAGE_INFO_V4,
            (&mut info as *mut libc::rusage_info_v4).cast(),
        )
    };
    (read == 0).then_some(info)
}

fn wakeups_in(info: &libc::rusage_info_v4) -> u64 {
    info.ri_pkg_idle_wkups
        .saturating_add(info.ri_interrupt_wkups)
}

pub(crate) fn wakeups() -> Option<u64> {
    rusage(unsafe { libc::getpid() }).map(|info| wakeups_in(&info))
}

pub(crate) fn gpu_process_wakeups() -> Option<GpuWakeups> {
    let (pid, _) = crate::child_cpu::gpu_processes().into_iter().next()?;
    let info = rusage(pid)?;
    Some(GpuWakeups {
        started: info.ri_proc_start_abstime,
        wakeups: wakeups_in(&info),
    })
}

pub(crate) fn main_graphics_bytes() -> Option<u64> {
    let mut info = task_vm_info::default();
    let mut count = (size_of::<task_vm_info>() / size_of::<u32>()) as u32;
    let read = unsafe {
        task_info(
            mach_task_self(),
            TASK_VM_INFO,
            (&raw mut info).cast(),
            &raw mut count,
        )
    };
    let through_graphics = std::mem::offset_of!(task_vm_info, ledger_tag_neural_footprint);
    if read != KERN_SUCCESS || (count as usize) * size_of::<u32>() < through_graphics {
        return None;
    }
    let bytes = [
        info.ledger_purgeable_nonvolatile,
        info.ledger_purgeable_novolatile_compressed,
        info.ledger_tag_graphics_footprint,
        info.ledger_tag_graphics_footprint_compressed,
    ];
    Some(bytes.iter().filter_map(|b| u64::try_from(*b).ok()).sum())
}

pub(crate) fn webkit_helper_bytes() -> Option<u64> {
    let responsible_for = crate::platform::calendar::responsible_pid_reader()?;
    let me = unsafe { libc::getpid() };
    if unsafe { responsible_for(me) } != me {
        return None;
    }
    let services = crate::platform::child_cpu::children_up_to(LAUNCHD, MAX_PROCESSES);
    if services.is_empty() {
        return None;
    }
    services
        .into_iter()
        .filter(|pid| is_webkit_helper(*pid) && unsafe { responsible_for(*pid) } == me)
        .map(|pid| rusage(pid).map(|info| info.ri_phys_footprint))
        .sum()
}

fn is_webkit_helper(pid: libc::pid_t) -> bool {
    let mut name = [0u8; 64];
    let read = unsafe { libc::proc_name(pid, name.as_mut_ptr().cast(), name.len() as u32) };
    read > 0 && name.starts_with(b"com.apple.WebKit.")
}

#[test]
fn freeze_mappings_match_the_old_tables() {
    use crate::telemetry_events::tabs_floor;

    assert_eq!(tabs_floor(0), 0);
    assert_eq!(tabs_floor(24), 10);
    assert_eq!(tabs_floor(2000), 1000);
    assert_eq!(thermal_label(2), Some("serious"));
    assert_eq!(thermal_label(9), None);
    assert!(running_image_uuid().is_some_and(|id| id.len() == 36));
}

#[test]
fn hardware_props_include_graphics_and_display_scale() {
    let props = crate::telemetry_events::hardware_props();
    assert!(props.contains_key("gpu"));
    assert!(props.contains_key("displays"));
    assert!(props.contains_key("max_scale"));
}

#[test]
fn a_window_surface_counts_as_graphics_memory() {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2_foundation::{NSDictionary, NSNumber, NSString, ns_string};

    #[link(name = "IOSurface", kind = "framework")]
    unsafe extern "C" {
        fn IOSurfaceCreate(properties: *const AnyObject) -> *mut std::ffi::c_void;
        fn IOSurfaceLock(surface: *mut std::ffi::c_void, options: u32, seed: *mut u32) -> i32;
        fn IOSurfaceUnlock(surface: *mut std::ffi::c_void, options: u32, seed: *mut u32) -> i32;
        fn IOSurfaceGetBaseAddress(surface: *mut std::ffi::c_void) -> *mut u8;
        fn IOSurfaceGetAllocSize(surface: *mut std::ffi::c_void) -> usize;
    }

    let keys: [&NSString; 3] = [
        ns_string!("IOSurfaceWidth"),
        ns_string!("IOSurfaceHeight"),
        ns_string!("IOSurfaceBytesPerElement"),
    ];
    let sizes = [8192, 4096, 4].map(NSNumber::new_i32);
    let properties = NSDictionary::from_retained_objects(&keys, &sizes);
    let before = main_graphics_bytes().expect("the task's own ledgers");
    let after = unsafe {
        let surface = IOSurfaceCreate((&raw const *properties).cast());
        assert!(!surface.is_null());
        assert_eq!(IOSurfaceLock(surface, 0, std::ptr::null_mut()), 0);
        let size = IOSurfaceGetAllocSize(surface);
        IOSurfaceGetBaseAddress(surface).write_bytes(1, size);
        IOSurfaceUnlock(surface, 0, std::ptr::null_mut());
        let after = main_graphics_bytes().expect("the task's own ledgers");
        drop(Retained::from_raw(surface.cast::<AnyObject>()));
        after
    };
    assert!(
        after >= before + (64 << 20),
        "a 128 MB surface moved graphics memory from {before} to {after}"
    );
}
