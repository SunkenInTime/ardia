use super::{Globals, WaylandClientStatePtr};
use anyhow::{Context as _, Result, bail, ensure};
use collections::{HashMap, HashSet};
use gpui::{
    DmaBufPlane, ExternalSurface, ExternalSurfaceBackoff, ExternalSurfaceHandle,
    ForegroundExecutor, Pixels, PlatformExternalSurface, Size, UnsupportedExternalSurface,
};
use gpui_util::ResultExt as _;
use std::{
    cell::RefCell,
    ffi::c_void,
    fs::File,
    io::{Seek as _, SeekFrom},
    os::fd::{AsFd as _, BorrowedFd},
    ptr::NonNull,
    rc::{Rc, Weak},
    sync::atomic::{AtomicU64, Ordering},
};
use wayland_client::{
    Connection, Dispatch, Proxy as _, QueueHandle, event_created_child,
    globals::GlobalList,
    protocol::{
        wl_buffer::{self, WlBuffer},
        wl_callback::{self, WlCallback},
        wl_compositor::WlCompositor,
        wl_registry::WlRegistry,
        wl_surface::WlSurface,
    },
};
use wayland_protocols::wp::{
    linux_dmabuf::zv1::client::{
        zwp_linux_buffer_params_v1::{self, Flags, ZwpLinuxBufferParamsV1},
        zwp_linux_dmabuf_v1::{self, ZwpLinuxDmabufV1},
    },
    viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter},
};

const DMABUF_VERSION: u32 = zwp_linux_dmabuf_v1::EVT_MODIFIER_SINCE;
const FOUR_BYTE_FORMATS: [&[u8; 4]; 8] = [
    b"AR24", b"XR24", b"AB24", b"XB24", b"AR30", b"XR30", b"AB30", b"XB30",
];

static LAST_HOST: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static HOSTS: RefCell<HashMap<u64, Weak<DmabufHost>>> = RefCell::default();
}

#[derive(Clone)]
pub struct DmabufGlobal {
    registry: WlRegistry,
    name: u32,
}

impl DmabufGlobal {
    pub(super) fn find(globals: &GlobalList) -> Option<Self> {
        let interface = ZwpLinuxDmabufV1::interface().name;
        let name = globals.contents().with_list(|list| {
            list.iter()
                .find(|global| global.interface == interface && global.version >= DMABUF_VERSION)
                .map(|global| global.name)
        })?;
        Some(Self {
            registry: globals.registry().clone(),
            name,
        })
    }
}

fn has_one_plane(modifier: u64) -> bool {
    const AMD_DCC: u64 = 1 << 13;
    const NVIDIA_BLOCK_LINEAR: u64 = 0x10;
    match (modifier >> 56, modifier & (u64::MAX >> 8)) {
        (0, layout) => layout == 0,
        (1, layout) => matches!(layout, 1 | 2 | 3 | 9),
        (2, layout) => layout & AMD_DCC == 0,
        (3, layout) => layout & NVIDIA_BLOCK_LINEAR != 0,
        _ => false,
    }
}

unsafe fn open_plane(surface: &ExternalSurface) -> Result<(File, DmaBufPlane)> {
    let ExternalSurfaceHandle::DmaBuf(plane) = surface.handle else {
        bail!(UnsupportedExternalSurface("Wayland requires a DMA-BUF"));
    };
    ensure!(
        plane.fd >= 0
            && FOUR_BYTE_FORMATS.contains(&&plane.fourcc.to_le_bytes())
            && has_one_plane(plane.modifier),
        "{plane:?} isn't an open buffer whose only plane has four-byte pixels"
    );
    let mut file = File::from(unsafe { BorrowedFd::borrow_raw(plane.fd) }.try_clone_to_owned()?);
    let bytes = file.seek(SeekFrom::End(0)).context("sizing a DMA-BUF")?;
    let [width, height] = [surface.size.width, surface.size.height].map(|side| side.0 as u64);
    let stride = u64::from(plane.stride);
    ensure!(
        stride >= width * 4 && u64::from(plane.offset) + stride * height <= bytes,
        "{surface:?} doesn't fit in its {bytes} bytes"
    );
    Ok((file, plane))
}

#[derive(Clone, Copy)]
struct HostId(u64);

struct Import {
    host: HostId,
    serial: u64,
    logical: Size<Pixels>,
}

struct ImportedBuffer;

#[derive(Default)]
struct Imports {
    formats: HashSet<(u32, u64)>,
    formats_known: bool,
    waiting: Option<(File, DmaBufPlane, ExternalSurface)>,
    backoff: ExternalSurfaceBackoff,
    issued: u64,
    settled: u64,
}

pub(super) struct DmabufHost {
    id: HostId,
    connection: Connection,
    qh: QueueHandle<WaylandClientStatePtr>,
    surface: WlSurface,
    view: NonNull<c_void>,
    viewport: WpViewport,
    dmabuf: ZwpLinuxDmabufV1,
    imports: RefCell<Imports>,
    executor: ForegroundExecutor,
}

impl DmabufHost {
    pub(super) fn new(globals: &Globals) -> Result<Rc<Self>> {
        let (Some(dmabuf), Some(viewporter), Some(_)) =
            (&globals.dmabuf, &globals.viewporter, &globals.subcompositor)
        else {
            bail!(UnsupportedExternalSurface(
                "this compositor can't show a DMA-BUF at a page's size"
            ));
        };
        Self::start(
            &globals.compositor,
            viewporter,
            dmabuf,
            &globals.qh,
            globals.executor.clone(),
        )
    }

    fn start(
        compositor: &WlCompositor,
        viewporter: &WpViewporter,
        global: &DmabufGlobal,
        qh: &QueueHandle<WaylandClientStatePtr>,
        executor: ForegroundExecutor,
    ) -> Result<Rc<Self>> {
        let backend = compositor.backend().upgrade();
        let connection = Connection::from_backend(backend.context("the connection closed")?);
        let id = HostId(LAST_HOST.fetch_add(1, Ordering::Relaxed));
        let surface = compositor.create_surface(qh, ());
        let view = NonNull::new(surface.id().as_ptr().cast()).context("no page surface")?;
        let dmabuf = global.registry.bind(global.name, DMABUF_VERSION, qh, id);
        connection.display().sync(qh, id);
        connection.flush().log_err();
        let host = Rc::new(Self {
            id,
            connection,
            qh: qh.clone(),
            viewport: viewporter.get_viewport(&surface, qh, ()),
            surface,
            view,
            dmabuf,
            imports: RefCell::default(),
            executor,
        });
        HOSTS.with_borrow_mut(|hosts| hosts.insert(id.0, Rc::downgrade(&host)));
        Ok(host)
    }

    fn of(id: HostId) -> Option<Rc<Self>> {
        HOSTS.with_borrow(|hosts| hosts.get(&id.0)?.upgrade())
    }

    fn formats_listed(&self) {
        let mut imports = self.imports.borrow_mut();
        imports.formats_known = true;
        if let Some((file, plane, surface)) = imports.waiting.take() {
            self.import(&mut imports, file, plane, surface).log_err();
        }
    }

    fn import(
        &self,
        imports: &mut Imports,
        file: File,
        plane: DmaBufPlane,
        surface: ExternalSurface,
    ) -> Result<()> {
        ensure!(
            imports.formats.contains(&(plane.fourcc, plane.modifier)),
            "the compositor can't show {plane:?}"
        );
        imports.issued += 1;
        let import = Import {
            host: self.id,
            serial: imports.issued,
            logical: surface.logical_size(),
        };
        let params = self.dmabuf.create_params(&self.qh, import);
        let [high, low] = [(plane.modifier >> 32) as u32, plane.modifier as u32];
        params.add(file.as_fd(), 0, plane.offset, plane.stride, high, low);
        let (width, height) = (surface.size.width.0, surface.size.height.0);
        params.create(width, height, plane.fourcc, Flags::empty());
        imports.waiting = Some((file, plane, surface));
        self.connection.flush().log_err();
        Ok(())
    }

    fn failed(self: &Rc<Self>, serial: u64) {
        let mut imports = self.imports.borrow_mut();
        if serial != imports.issued || serial <= imports.settled {
            return;
        }
        let delay = imports.backoff.next_delay();
        log::debug!("Retrying a rejected DMA-BUF import in {delay:?}");
        let clock = gpui::BackgroundExecutor::new(self.executor.dispatcher().clone());
        let host = Rc::downgrade(self);
        self.executor
            .spawn(async move {
                clock.timer(delay).await;
                let Some(host) = host.upgrade() else { return };
                let mut imports = host.imports.borrow_mut();
                if serial == imports.issued
                    && serial > imports.settled
                    && let Some((file, plane, surface)) = imports.waiting.take()
                {
                    host.import(&mut imports, file, plane, surface).log_err();
                }
            })
            .detach();
    }

    fn imported(&self, import: &Import, buffer: &WlBuffer) {
        let mut imports = self.imports.borrow_mut();
        if import.serial <= imports.settled {
            buffer.destroy();
            return;
        }
        imports.settled = import.serial;
        if import.serial == imports.issued {
            imports.waiting = None;
        }
        let [width, height] = [import.logical.width, import.logical.height]
            .map(|side| (side.as_f32().round() as i32).max(1));
        self.viewport.set_destination(width, height);
        self.surface.attach(Some(buffer), 0, 0);
        self.surface.damage(0, 0, i32::MAX, i32::MAX);
        self.surface.commit();
        self.connection.flush().log_err();
    }
}

unsafe impl PlatformExternalSurface for DmabufHost {
    fn native_view(&self) -> NonNull<c_void> {
        self.view
    }

    unsafe fn show(&self, surface: &ExternalSurface) -> Result<()> {
        let (file, plane) = unsafe { open_plane(surface) }?;
        let mut imports = self.imports.borrow_mut();
        if imports.formats_known {
            self.import(&mut imports, file, plane, *surface)?;
        } else {
            imports.waiting = Some((file, plane, *surface));
        }
        imports.backoff = ExternalSurfaceBackoff::default();
        Ok(())
    }

    fn clear(&self) {
        let mut imports = self.imports.borrow_mut();
        imports.waiting = None;
        imports.settled = imports.issued;
        self.surface.attach(None, 0, 0);
        self.surface.commit();
        self.connection.flush().log_err();
    }
}

impl Drop for DmabufHost {
    fn drop(&mut self) {
        HOSTS
            .try_with(|hosts| hosts.borrow_mut().remove(&self.id.0))
            .ok();
        self.viewport.destroy();
        self.surface.destroy();
        self.dmabuf.destroy();
        self.connection.flush().log_err();
    }
}

impl Dispatch<ZwpLinuxDmabufV1, HostId> for WaylandClientStatePtr {
    fn event(
        _: &mut Self,
        _: &ZwpLinuxDmabufV1,
        event: zwp_linux_dmabuf_v1::Event,
        id: &HostId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_linux_dmabuf_v1::Event::Modifier {
            format,
            modifier_hi,
            modifier_lo,
        } = event
            && let Some(host) = DmabufHost::of(*id)
        {
            let modifier = u64::from(modifier_hi) << 32 | u64::from(modifier_lo);
            host.imports.borrow_mut().formats.insert((format, modifier));
        }
    }
}

impl Dispatch<WlCallback, HostId> for WaylandClientStatePtr {
    fn event(
        _: &mut Self,
        _: &WlCallback,
        event: wl_callback::Event,
        id: &HostId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = event
            && let Some(host) = DmabufHost::of(*id)
        {
            host.formats_listed();
        }
    }
}

impl Dispatch<ZwpLinuxBufferParamsV1, Import> for WaylandClientStatePtr {
    fn event(
        _: &mut Self,
        params: &ZwpLinuxBufferParamsV1,
        event: zwp_linux_buffer_params_v1::Event,
        import: &Import,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        params.destroy();
        match event {
            zwp_linux_buffer_params_v1::Event::Created { buffer } => {
                match DmabufHost::of(import.host) {
                    Some(host) => host.imported(import, &buffer),
                    None => buffer.destroy(),
                }
            }
            zwp_linux_buffer_params_v1::Event::Failed => {
                if let Some(host) = DmabufHost::of(import.host) {
                    host.failed(import.serial);
                }
            }
            _ => {}
        }
    }

    event_created_child!(WaylandClientStatePtr, ZwpLinuxBufferParamsV1, [
        zwp_linux_buffer_params_v1::EVT_CREATED_OPCODE => (WlBuffer, ImportedBuffer),
    ]);
}

impl Dispatch<WlBuffer, ImportedBuffer> for WaylandClientStatePtr {
    fn event(
        _: &mut Self,
        buffer: &WlBuffer,
        event: wl_buffer::Event,
        _: &ImportedBuffer,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event {
            buffer.destroy();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{DevicePixels, ExternalSurfaceFrame, ExternalSurfaceSlot, size};
    use std::{
        io::{Read as _, Write as _},
        os::{fd::AsRawFd as _, unix::net::UnixStream},
    };
    use wayland_client::EventQueue;

    const XRGB: u32 = u32::from_le_bytes(*b"XR24");
    const TILED: u64 = 0x0100_0000_0000_0002;
    const COMPRESSED: u64 = 0x0100_0000_0000_0004;
    const FIRST_SERVER_ID: u32 = 0xff00_0000;

    struct RegistryOnly;

    wayland_client::delegate_noop!(RegistryOnly: ignore WlRegistry);

    struct Compositor {
        server: UnixStream,
        queue: EventQueue<WaylandClientStatePtr>,
        client: WaylandClientStatePtr,
        host: Rc<DmabufHost>,
        slot: ExternalSurfaceSlot,
        memory: File,
        params: Vec<u32>,
        buffers: u32,
        sync: u32,
    }

    impl Compositor {
        fn new() -> Self {
            Self::with_executor(ForegroundExecutor::new(std::sync::Arc::new(
                gpui::TestDispatcher::new(0),
            )))
        }

        fn with_executor(executor: ForegroundExecutor) -> Self {
            let (client, server) = UnixStream::pair().unwrap();
            server.set_nonblocking(true).unwrap();
            let connection = Connection::from_socket(client).unwrap();
            let registry_queue = connection.new_event_queue::<RegistryOnly>();
            let queue = connection.new_event_queue::<WaylandClientStatePtr>();
            let qh = queue.handle();
            let registry = connection
                .display()
                .get_registry(&registry_queue.handle(), ());
            let compositor: WlCompositor = registry.bind(1, 4, &qh, ());
            let viewporter: WpViewporter = registry.bind(2, 1, &qh, ());
            let global = DmabufGlobal { registry, name: 3 };
            let host = DmabufHost::start(&compositor, &viewporter, &global, &qh, executor).unwrap();
            let memory = tempfile::tempfile().unwrap();
            memory.set_len(800 * 4 * 600).unwrap();
            let mut compositor = Self {
                server,
                queue,
                client: WaylandClientStatePtr::disconnected(),
                slot: ExternalSurfaceSlot::new(host.clone()),
                host,
                memory,
                params: Vec::new(),
                buffers: 0,
                sync: 0,
            };
            compositor.sync = compositor
                .requests()
                .iter()
                .find(|(object, opcode, _)| (*object, *opcode) == (1, 0))
                .map(|(_, _, args)| args[0])
                .unwrap();
            compositor
        }

        fn listing_formats() -> Self {
            let mut compositor = Self::new();
            compositor.list_formats();
            compositor
        }

        fn list_formats(&mut self) {
            let dmabuf = self.host.dmabuf.id().protocol_id();
            for modifier in [TILED, COMPRESSED] {
                let [high, low] = [(modifier >> 32) as u32, modifier as u32];
                self.send(dmabuf, 1, &[XRGB, high, low]);
            }
            self.send(self.sync, 0, &[0]);
        }

        fn send(&mut self, object: u32, opcode: u32, args: &[u32]) {
            let length = (8 + args.len() * 4) as u32;
            let mut words = vec![object, length << 16 | opcode];
            words.extend(args);
            let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_ne_bytes()).collect();
            self.server.write_all(&bytes).unwrap();
            self.queue.blocking_dispatch(&mut self.client).unwrap();
        }

        fn requests(&mut self) -> Vec<(u32, u32, Vec<u32>)> {
            let mut bytes = Vec::new();
            self.server.read_to_end(&mut bytes).ok();
            let words: Vec<u32> = bytes
                .chunks_exact(4)
                .map(|word| u32::from_ne_bytes([word[0], word[1], word[2], word[3]]))
                .collect();
            let mut requests = Vec::new();
            let mut rest = words.as_slice();
            while let [object, header, ..] = *rest {
                let (request, after) = rest.split_at((header >> 16) as usize / 4);
                requests.push((object, header & 0xffff, request[2..].to_vec()));
                rest = after;
            }
            let dmabuf = self.host.dmabuf.id().protocol_id();
            self.params.extend(
                requests
                    .iter()
                    .filter(|(object, opcode, _)| (*object, *opcode) == (dmabuf, 1))
                    .map(|(_, _, args)| args[0]),
            );
            requests
        }

        fn changes(&mut self) -> (Vec<u32>, Vec<u32>) {
            self.host.connection.flush().unwrap();
            let surface = self.host.surface.id().protocol_id();
            let requests = self.requests();
            let attached = requests
                .iter()
                .filter(|(object, opcode, _)| (*object, *opcode) == (surface, 1))
                .map(|(_, _, args)| args[0])
                .collect();
            let destroyed = requests
                .iter()
                .filter(|(object, opcode, _)| *object >= FIRST_SERVER_ID && *opcode == 0)
                .map(|(object, _, _)| *object)
                .collect();
            (attached, destroyed)
        }

        fn attached(&mut self) -> Vec<u32> {
            self.changes().0
        }

        fn destroyed(&mut self, buffer: u32) -> bool {
            self.changes().1.contains(&buffer)
        }

        fn present(&mut self, generation: u64, sequence: u64) -> Result<bool> {
            self.present_as(generation, sequence, XRGB, TILED, 800 * 4)
        }

        fn present_as(
            &mut self,
            generation: u64,
            sequence: u64,
            fourcc: u32,
            modifier: u64,
            stride: u32,
        ) -> Result<bool> {
            let frame = ExternalSurfaceFrame {
                generation,
                sequence,
                surface: ExternalSurface {
                    handle: ExternalSurfaceHandle::DmaBuf(DmaBufPlane {
                        fd: self.memory.as_raw_fd(),
                        fourcc,
                        modifier,
                        stride,
                        offset: 0,
                    }),
                    size: size(DevicePixels(800), DevicePixels(600)),
                    scale: 2.,
                },
            };
            unsafe { self.slot.present(&frame) }
        }

        fn create_buffer(&mut self, import: usize) -> u32 {
            self.requests();
            let buffer = FIRST_SERVER_ID + self.buffers;
            self.buffers += 1;
            self.send(self.params[import], 0, &[buffer]);
            buffer
        }
    }

    #[test]
    fn a_buffer_is_shown_once_imported_and_destroyed_once_released() {
        let mut compositor = Compositor::listing_formats();
        assert!(compositor.present(1, 1).unwrap());
        assert!(
            compositor.attached().is_empty(),
            "nothing shows before the import"
        );
        let first = compositor.create_buffer(0);
        assert_eq!(compositor.attached(), [first]);

        assert!(compositor.present(1, 2).unwrap());
        assert!(compositor.present(1, 3).unwrap());
        let second = compositor.create_buffer(1);
        assert_eq!(
            compositor.attached(),
            [second],
            "a newer import on its way never holds back a finished one"
        );
        assert!(
            !compositor.destroyed(first),
            "the compositor still reads it"
        );
        compositor.send(first, 0, &[]);
        assert!(compositor.destroyed(first));
    }

    #[test]
    fn an_import_that_finishes_after_its_engine_was_replaced_never_shows() {
        for close in [false, true] {
            let mut compositor = Compositor::listing_formats();
            assert!(compositor.present(1, 1).unwrap());
            assert!(compositor.present(1, 2).unwrap());
            let shown = compositor.create_buffer(0);
            assert_eq!(compositor.attached(), [shown]);
            if close {
                compositor.slot.close();
            } else {
                compositor.slot.advance(2);
            }
            assert_eq!(compositor.attached(), [0], "the page is emptied at once");
            let late = compositor.create_buffer(1);
            assert!(compositor.destroyed(late));
            assert_eq!(compositor.present(2, 1).unwrap(), !close);
        }
    }

    #[test]
    fn an_idle_frame_survives_transient_import_failure() {
        let cx = gpui::TestAppContext::single();
        let mut compositor = Compositor::with_executor(cx.foreground_executor().clone());
        compositor.list_formats();
        assert!(compositor.present(1, 1).unwrap());
        compositor.memory = tempfile::tempfile().unwrap();
        for (index, delay) in [16, 32, 64].into_iter().enumerate() {
            compositor.requests();
            compositor.send(compositor.params[index], 1, &[]);
            cx.run_until_parked();
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(delay - 1));
            cx.run_until_parked();
            compositor.requests();
            assert_eq!(compositor.params.len(), index + 1);
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(1));
            cx.run_until_parked();
            compositor.requests();
            assert_eq!(compositor.params.len(), index + 2);
        }
        let buffer = compositor.create_buffer(3);
        assert_eq!(compositor.attached(), [buffer]);
        assert!(compositor.host.imports.borrow().waiting.is_none());
    }

    #[test]
    fn an_obsolete_import_never_retries_or_replaces_a_newer_buffer() {
        for fail_first in [false, true] {
            #[derive(Clone, Copy, PartialEq)]
            enum Action {
                NewFrame,
                Replace,
                Close,
            }
            for action in [Action::NewFrame, Action::Replace, Action::Close] {
                let cx = gpui::TestAppContext::single();
                let mut compositor = Compositor::with_executor(cx.foreground_executor().clone());
                compositor.list_formats();
                assert!(compositor.present(1, 1).unwrap());
                compositor.requests();
                if fail_first {
                    compositor.send(compositor.params[0], 1, &[]);
                    cx.run_until_parked();
                }
                match action {
                    Action::NewFrame => assert!(compositor.present(1, 2).unwrap()),
                    Action::Replace => compositor.slot.advance(2),
                    Action::Close => compositor.slot.close(),
                }
                if !fail_first {
                    compositor.send(compositor.params[0], 1, &[]);
                }
                cx.run_until_parked();
                cx.executor()
                    .advance_clock(std::time::Duration::from_secs(2));
                cx.run_until_parked();
                compositor.requests();
                assert_eq!(
                    compositor.params.len(),
                    1 + usize::from(action == Action::NewFrame)
                );
                if action == Action::NewFrame {
                    let buffer = compositor.create_buffer(1);
                    assert_eq!(compositor.attached(), [buffer]);
                } else {
                    assert!(compositor.host.imports.borrow().waiting.is_none());
                }
            }
        }
    }

    #[test]
    fn a_refused_import_leaves_the_shown_buffer() {
        let mut compositor = Compositor::listing_formats();
        assert!(compositor.present(1, 1).unwrap());
        let shown = compositor.create_buffer(0);
        assert_eq!(compositor.attached(), [shown]);
        assert!(compositor.present(1, 2).unwrap());
        compositor.requests();
        compositor.send(compositor.params[1], 1, &[]);
        assert!(compositor.attached().is_empty());
    }

    #[test]
    fn a_buffer_the_compositor_would_end_the_connection_for_is_never_sent() {
        let mut compositor = Compositor::listing_formats();
        let two_planes = u32::from_le_bytes(*b"NV12");
        for (sequence, fourcc, modifier, stride) in [
            (1, two_planes, TILED, 800 * 4),
            (2, XRGB, 0, 800 * 4),
            (3, XRGB, TILED, 800 * 4 + 1),
            (4, XRGB, TILED, 800 * 4 - 1),
            (5, XRGB, COMPRESSED, 800 * 4),
        ] {
            assert!(
                compositor
                    .present_as(1, sequence, fourcc, modifier, stride)
                    .is_err()
            );
        }
        compositor.requests();
        assert!(compositor.params.is_empty());
    }

    #[test]
    fn a_frame_from_before_the_formats_are_listed_waits_for_them() {
        let mut compositor = Compositor::new();
        assert!(compositor.present(1, 1).unwrap());
        assert!(compositor.present(1, 2).unwrap());
        compositor.requests();
        assert!(compositor.params.is_empty());
        compositor.list_formats();
        compositor.requests();
        assert_eq!(compositor.params.len(), 1, "only the newest frame is sent");

        let mut closed = Compositor::new();
        assert!(closed.present(1, 1).unwrap());
        closed.slot.close();
        closed.list_formats();
        closed.requests();
        assert!(closed.params.is_empty());
    }

    #[test]
    fn only_layouts_known_to_use_one_plane_are_accepted() {
        let vendor = |vendor: u64, layout: u64| vendor << 56 | layout;
        for one in [
            0,
            vendor(1, 1),
            vendor(1, 9),
            vendor(2, 0x0901),
            vendor(3, 0x14),
        ] {
            assert!(has_one_plane(one), "{one:#x}");
        }
        for more in [
            vendor(0, u64::MAX >> 8),
            vendor(1, 4),
            vendor(1, 6),
            vendor(2, 1 << 13 | 0x0901),
            vendor(3, 0x01),
            vendor(8, 1),
        ] {
            assert!(!has_one_plane(more), "{more:#x}");
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Step {
        Present,
        FinishOldest,
        FinishNewest,
        RefuseOldest,
        NewEngine,
        ListFormats,
    }

    fn walk(steps: &[Step], listed_first: bool) {
        let mut compositor = Compositor::new();
        if listed_first {
            compositor.list_formats();
        }
        let mut listed = listed_first;
        let (mut generation, mut sequence) = (1, 0);
        let (mut accepted, mut waiting) = (false, false);
        let mut imports = 0;
        let mut pending: Vec<usize> = Vec::new();
        let mut oldest_that_may_show = 0;
        let mut on_screen = None;
        let mut replaced = Vec::new();
        for step in steps {
            let (mut attached, mut destroyed) = (Vec::new(), Vec::new());
            let mut imported = false;
            match step {
                Step::Present => {
                    sequence += 1;
                    assert!(compositor.present(generation, sequence).unwrap());
                    accepted = true;
                    imported = listed;
                    waiting = !listed;
                }
                Step::ListFormats if !listed => {
                    compositor.list_formats();
                    listed = true;
                    imported = std::mem::take(&mut waiting);
                }
                Step::NewEngine => {
                    generation += 1;
                    compositor.slot.advance(generation);
                    if std::mem::take(&mut accepted) {
                        attached.push(0);
                        replaced.extend(on_screen.take());
                    }
                    waiting = false;
                    oldest_that_may_show = imports;
                }
                Step::RefuseOldest if !pending.is_empty() => {
                    let import = pending.remove(0);
                    compositor.send(compositor.params[import], 1, &[]);
                }
                Step::FinishOldest | Step::FinishNewest if !pending.is_empty() => {
                    let import = match step {
                        Step::FinishOldest => pending.remove(0),
                        _ => pending.pop().unwrap(),
                    };
                    let buffer = compositor.create_buffer(import);
                    if import >= oldest_that_may_show {
                        attached.push(buffer);
                        replaced.extend(on_screen.replace(buffer));
                        oldest_that_may_show = import + 1;
                    } else {
                        destroyed.push(buffer);
                    }
                }
                _ => {}
            }
            assert_eq!(
                compositor.changes(),
                (attached, destroyed),
                "{step:?} in {steps:?}, listed first: {listed_first}"
            );
            if imported {
                pending.push(imports);
                imports += 1;
            }
            assert_eq!(compositor.params.len(), imports, "{step:?} in {steps:?}");
        }
        for buffer in replaced {
            compositor.send(buffer, 0, &[]);
            assert_eq!(compositor.changes(), (Vec::new(), vec![buffer]));
        }
    }

    #[test]
    fn every_order_of_frames_imports_and_engines_shows_only_the_newest_finished_one() {
        let steps = [
            Step::Present,
            Step::FinishOldest,
            Step::FinishNewest,
            Step::RefuseOldest,
            Step::NewEngine,
            Step::ListFormats,
        ];
        for (kinds, length, listed_first) in [(5, 5, true), (6, 4, false)] {
            for run in 0..usize::pow(kinds, length) {
                let order: Vec<Step> = (0..length)
                    .map(|place| steps[run / usize::pow(kinds, place) % kinds])
                    .collect();
                walk(&order, listed_first);
            }
        }
    }
}
