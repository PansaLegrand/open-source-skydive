//! Scope-bound frame change signal. The stream never transports image data.
use crate::{Desktop, DisplaySurface, Scope, WindowInfo};

const LOST: &str = "Window tracking is unavailable or the capture scope changed.";
pub struct Changes {
    original: WindowInfo,
    source: platform::Source,
}
impl Changes {
    pub fn start(scope: Scope) -> Result<Self, &'static str> {
        let original = Desktop.resolve_window(scope)?;
        let source = platform::Source::open(scope).ok_or(LOST)?;
        let mut watch = Self { original, source };
        watch.changed()?;
        Ok(watch)
    }
    pub fn changed(&mut self) -> Result<bool, &'static str> {
        let status = self.source.take().ok_or(LOST)?;
        let next = Desktop.resolve_window(Scope::from(&self.original))?;
        if next.title != self.original.title
            || next.app_name != self.original.app_name
            || next.bounds != self.original.bounds
        {
            return Err(LOST);
        }
        Ok(status)
    }
}
#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use std::ffi::c_void;
    unsafe extern "C" {
        fn skydive_change_start(id: u32, pid: i32) -> *mut c_void;
        fn skydive_change_poll(raw: *mut c_void) -> i32;
        fn skydive_change_stop(raw: *mut c_void);
    }
    pub(super) struct Source(std::ptr::NonNull<c_void>);
    // SAFETY: Swift serializes its callbacks. Rust owns one retained instance
    // and can only poll or release it with exclusive access.
    unsafe impl Send for Source {}
    impl Source {
        pub(super) fn open(scope: Scope) -> Option<Self> {
            std::ptr::NonNull::new(unsafe {
                skydive_change_start(scope.id.try_into().ok()?, scope.pid.try_into().ok()?)
            })
            .map(Self)
        }
        pub(super) fn take(&mut self) -> Option<bool> {
            match unsafe { skydive_change_poll(self.0.as_ptr()) } {
                0 => Some(false),
                1 => Some(true),
                _ => None,
            }
        }
    }
    impl Drop for Source {
        fn drop(&mut self) {
            unsafe { skydive_change_stop(self.0.as_ptr()) }
        }
    }
}
#[cfg(windows)]
mod platform {
    use super::*;
    use ::windows::{
        core::Interface,
        Foundation::TypedEventHandler,
        Graphics::{
            Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession},
            DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
        },
        Win32::{
            Foundation::{HMODULE, HWND},
            Graphics::{
                Direct3D::D3D_DRIVER_TYPE_HARDWARE,
                Direct3D11::{
                    D3D11CreateDevice, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
                },
                Dxgi::IDXGIDevice,
            },
            System::WinRT::{
                Direct3D11::CreateDirect3D11DeviceFromDXGIDevice,
                Graphics::Capture::IGraphicsCaptureItemInterop, RoInitialize, RoUninitialize,
                RO_INIT_MULTITHREADED,
            },
        },
    };
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };
    pub(super) struct Source {
        active: Arc<AtomicBool>,
        changed: Arc<AtomicBool>,
        worker: std::thread::Thread,
    }
    impl Source {
        pub(super) fn open(scope: Scope) -> Option<Self> {
            let (tx, rx) = std::sync::mpsc::sync_channel(1);
            let active = Arc::new(AtomicBool::new(true));
            let alive = active.clone();
            let changed = Arc::new(AtomicBool::new(false));
            let signal = changed.clone();
            let worker = std::thread::Builder::new()
                .name("scoped-frame-pool".into())
                .spawn(move || {
                    // The MTA owns the frame pool, item, D3D device and session.
                    unsafe {
                        if RoInitialize(RO_INIT_MULTITHREADED).is_err() {
                            return;
                        }
                    }
                    let _ = run(scope, &alive, signal, tx);
                    alive.store(false, Ordering::Release);
                    unsafe {
                        RoUninitialize();
                    }
                })
                .ok()?;
            let source = Self {
                worker: worker.thread().clone(),
                active,
                changed,
            };
            rx.recv_timeout(std::time::Duration::from_secs(4)).ok()?;
            Some(source)
        }
        pub(super) fn take(&mut self) -> Option<bool> {
            self.active
                .load(Ordering::Acquire)
                .then(|| self.changed.swap(false, Ordering::AcqRel))
        }
    }
    impl Drop for Source {
        fn drop(&mut self) {
            self.active.store(false, Ordering::Release);
            self.worker.unpark();
        }
    }
    fn run(
        scope: Scope,
        alive: &AtomicBool,
        signal: Arc<AtomicBool>,
        ready: std::sync::mpsc::SyncSender<()>,
    ) -> Option<()> {
        if !GraphicsCaptureSession::IsSupported().ok()? {
            return None;
        }
        let factory =
            ::windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().ok()?;
        let hwnd = HWND(scope.id as u32 as i32 as isize as *mut _);
        Desktop.resolve_window(scope).ok()?;
        let item: GraphicsCaptureItem = unsafe { factory.CreateForWindow(hwnd).ok()? };
        let size = item.Size().ok()?;
        if size.Width < 2
            || size.Height < 2
            || i64::from(size.Width) * i64::from(size.Height) > 16_777_216
        {
            return None;
        }
        let mut device = None;
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&raw mut device),
                None,
                None,
            )
            .ok()?;
        }
        let dxgi: IDXGIDevice = device?.cast().ok()?;
        let d3d: IDirect3DDevice = unsafe {
            CreateDirect3D11DeviceFromDXGIDevice(&dxgi)
                .ok()?
                .cast()
                .ok()?
        };
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &d3d,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            2,
            size,
        )
        .ok()?;
        let session = pool.CreateCaptureSession(&item).ok()?;
        session.SetIsCursorCaptureEnabled(false).ok()?;
        let thread = std::thread::current();
        let token = pool
            .FrameArrived(&TypedEventHandler::new(move |_, _| {
                thread.unpark();
                Ok(())
            }))
            .ok()?;
        if !alive.load(Ordering::Acquire) || Desktop.resolve_window(scope).is_err() {
            return None;
        }
        session.StartCapture().ok()?;
        let _ = ready.send(());
        while alive.load(Ordering::Acquire) {
            std::thread::park_timeout(std::time::Duration::from_millis(250));
            if let Ok(frame) = pool.TryGetNextFrame() {
                let _ = frame.Close();
                signal.store(true, Ordering::Release);
            }
        }
        let _ = pool.RemoveFrameArrived(token);
        let _ = session.Close();
        let _ = pool.Close();
        Some(())
    }
}
#[cfg(not(any(windows, target_os = "macos")))]
mod platform {
    pub(super) struct Source;
    impl Source {
        pub(super) fn open(_: crate::Scope) -> Option<Self> {
            None
        }
        pub(super) fn take(&mut self) -> Option<bool> {
            None
        }
    }
}
