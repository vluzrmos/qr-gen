//! Live webcam capture + QR decoding through Media Foundation. Software cameras that only exist in
//! DirectShow, such as the one from OBS, are handled by [`crate::camera_dshow`].
//!
//! Everything runs on worker threads: the capture thread owns the device and publishes the latest
//! frame, a second thread decodes, and the window is only notified through `WM_CAMERA_EVENT`.
//! Frames never leave process memory.

use std::cmp::Reverse;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use image::GrayImage;
use windows::Win32::Media::MediaFoundation::{
    IMF2DBuffer, IMFActivate, IMFAttributes, IMFMediaBuffer, IMFMediaSource, IMFSourceReader,
    MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK, MF_MT_DEFAULT_STRIDE,
    MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
    MF_SOURCE_READER_ALL_STREAMS, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
    MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED,
    MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READERF_ERROR, MF_VERSION, MFCreateAttributes,
    MFCreateMediaType, MFCreateSourceReaderFromMediaSource, MFEnumDeviceSources, MFMediaType_Video,
    MFSTARTUP_LITE, MFShutdown, MFStartup, MFVideoFormat_RGB32,
};
use windows::Win32::System::Com::{
    COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize, IMoniker,
};
use windows::core::{GUID, Interface, PWSTR};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use crate::camera_dshow::{self, DShowCapture};
use crate::qr_read::decode_qr_from_gray;

/// Posted to the owner window whenever a frame or an event is waiting to be taken.
pub const WM_CAMERA_EVENT: u32 = WM_APP + 10;

const VIDEO_STREAM: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const ALL_STREAMS: u32 = MF_SOURCE_READER_ALL_STREAMS.0 as u32;
const TARGET_PIXELS: i64 = 1280 * 720;
/// Decoding every frame would keep a CPU core busy; this still feels instant.
const DECODE_INTERVAL: Duration = Duration::from_millis(120);
const PREVIOUS_SESSION_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CameraDevice {
    pub name: String,
    /// Stable device path, used to reopen the same camera.
    pub link: String,
}

/// Top-down 32-bit BGRX frame.
pub struct CameraFrame {
    pub width: u32,
    pub height: u32,
    pub bgrx: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraError {
    NotFound,
    Blocked,
    InUse,
    Disconnected,
    Other(i32),
}

impl CameraError {
    pub fn title(self) -> &'static str {
        match self {
            CameraError::NotFound => "Nenhuma câmera encontrada",
            CameraError::Blocked => "O Windows bloqueou o acesso à câmera",
            CameraError::InUse => "A câmera está em uso",
            CameraError::Disconnected => "A câmera foi desconectada",
            CameraError::Other(_) => "Não foi possível usar a câmera",
        }
    }

    pub fn message(self) -> String {
        match self {
            CameraError::NotFound => {
                "Conecte uma webcam ao computador e tente novamente.".to_string()
            }
            CameraError::Blocked => "Permita que aplicativos da área de trabalho usem a câmera em Privacidade e segurança. Depois, clique em Usar Câmera novamente.".to_string(),
            CameraError::InUse => {
                "Feche o outro aplicativo que está usando a câmera e tente novamente.".to_string()
            }
            CameraError::Disconnected => {
                "Verifique o cabo ou a conexão da câmera e tente novamente.".to_string()
            }
            CameraError::Other(code) => {
                format!("Reconecte a câmera e tente novamente. (Código 0x{code:08X})")
            }
        }
    }

    fn from_hresult(code: i32) -> Self {
        match code as u32 {
            // E_ACCESSDENIED
            0x8007_0005 => CameraError::Blocked,
            // ERROR_SHARING_VIOLATION, ERROR_BUSY, MF_E_HW_MFT_FAILED_START_STREAMING,
            // MF_E_VIDEO_RECORDING_DEVICE_PREEMPTED
            0x8007_0020 | 0x8007_00AA | 0xC00D_3704 | 0xC00D_3EA3 => CameraError::InUse,
            // ERROR_DEVICE_NOT_CONNECTED, MF_E_VIDEO_RECORDING_DEVICE_INVALIDATED
            0x8007_048F | 0xC00D_3EA2 => CameraError::Disconnected,
            _ => CameraError::Other(code),
        }
    }
}

impl From<windows::core::Error> for CameraError {
    fn from(e: windows::core::Error) -> Self {
        Self::from_hresult(e.code().0)
    }
}

pub enum CameraEvent {
    Devices {
        devices: Vec<CameraDevice>,
        active: usize,
    },
    Decoded(String),
    Failed(CameraError),
}

struct Shared {
    hwnd: isize,
    stop: AtomicBool,
    frame: Mutex<Option<CameraFrame>>,
    events: Mutex<Vec<CameraEvent>>,
}

impl Shared {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    fn notify(&self) {
        unsafe {
            PostMessageW(self.hwnd as HWND, WM_CAMERA_EVENT, 0, 0);
        }
    }

    fn push_event(&self, event: CameraEvent) {
        if let Ok(mut events) = self.events.lock() {
            events.push(event);
        }
        self.notify();
    }

    /// Replaces the pending frame. Only notifies when the previous one was already taken, so a
    /// busy window never accumulates messages.
    fn publish_frame(&self, frame: CameraFrame) {
        let was_empty = match self.frame.lock() {
            Ok(mut slot) => slot.replace(frame).is_none(),
            Err(_) => return,
        };
        if was_empty {
            self.notify();
        }
    }
}

/// A running camera. Dropping it (or calling [`CameraSession::stop`]) turns the device off.
pub struct CameraSession {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl CameraSession {
    /// Starts capturing in the background. `previous` is the thread returned by an earlier
    /// [`CameraSession::stop`]: the new one waits for it to release the device first.
    pub fn start(
        hwnd: HWND,
        preferred_link: Option<String>,
        previous: Option<JoinHandle<()>>,
    ) -> Self {
        let shared = Arc::new(Shared {
            hwnd: hwnd as isize,
            stop: AtomicBool::new(false),
            frame: Mutex::new(None),
            events: Mutex::new(Vec::new()),
        });
        let worker = Arc::clone(&shared);
        let thread = std::thread::spawn(move || {
            wait_for_previous(previous);
            if worker.stopped() {
                return;
            }
            if let Err(err) = run_session(&worker, preferred_link.as_deref()) {
                if !worker.stopped() {
                    worker.push_event(CameraEvent::Failed(err));
                }
            }
        });
        Self {
            shared,
            thread: Some(thread),
        }
    }

    pub fn take_frame(&self) -> Option<CameraFrame> {
        self.shared.frame.lock().ok().and_then(|mut f| f.take())
    }

    pub fn take_events(&self) -> Vec<CameraEvent> {
        self.shared
            .events
            .lock()
            .map(|mut e| std::mem::take(&mut *e))
            .unwrap_or_default()
    }

    /// Signals the capture thread to finish without blocking the caller.
    pub fn stop(mut self) -> Option<JoinHandle<()>> {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.thread.take()
    }
}

impl Drop for CameraSession {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
    }
}

fn wait_for_previous(previous: Option<JoinHandle<()>>) {
    if let Some(handle) = previous {
        let started = Instant::now();
        while !handle.is_finished() && started.elapsed() < PREVIOUS_SESSION_TIMEOUT {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

fn run_session(shared: &Arc<Shared>, preferred_link: Option<&str>) -> Result<(), CameraError> {
    unsafe {
        let com_ok = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let result = match MFStartup(MF_VERSION, MFSTARTUP_LITE) {
            Ok(()) => {
                let result = capture_loop(shared, preferred_link);
                let _ = MFShutdown();
                result
            }
            Err(e) => Err(e.into()),
        };
        if com_ok {
            CoUninitialize();
        }
        result
    }
}

/// How to open a listed camera.
enum DeviceHandle {
    MediaFoundation(IMFActivate),
    DirectShow(IMoniker),
}

enum FrameSource {
    // Declared in drop order: the reader must be released before the device is shut down.
    MediaFoundation {
        reader: IMFSourceReader,
        format: OutputFormat,
        _source: SourceGuard,
    },
    DirectShow(DShowCapture),
}

impl FrameSource {
    unsafe fn open(handle: DeviceHandle) -> Result<Self, CameraError> {
        unsafe {
            match handle {
                DeviceHandle::MediaFoundation(activate) => {
                    let source = SourceGuard(activate.ActivateObject::<IMFMediaSource>()?);
                    let reader = open_reader(&source.0)?;
                    let format = OutputFormat::current(&reader)?;
                    Ok(Self::MediaFoundation {
                        reader,
                        format,
                        _source: source,
                    })
                }
                DeviceHandle::DirectShow(moniker) => {
                    Ok(Self::DirectShow(DShowCapture::open(&moniker)?))
                }
            }
        }
    }

    /// Blocks until the next frame. `None` means the camera is still warming up.
    unsafe fn next_frame(&mut self) -> Result<Option<CameraFrame>, CameraError> {
        let (reader, format) = match self {
            Self::DirectShow(capture) => return unsafe { capture.next_frame() },
            Self::MediaFoundation { reader, format, .. } => (reader, format),
        };
        unsafe {
            let mut flags = 0u32;
            let mut sample = None;
            reader.ReadSample(
                VIDEO_STREAM,
                0,
                None,
                Some(&mut flags),
                None,
                Some(&mut sample),
            )?;
            if flags & (MF_SOURCE_READERF_ERROR.0 | MF_SOURCE_READERF_ENDOFSTREAM.0) as u32 != 0 {
                return Err(CameraError::Disconnected);
            }
            if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                *format = OutputFormat::current(reader)?;
            }
            match sample {
                Some(sample) => read_frame(&sample.ConvertToContiguousBuffer()?, *format).map(Some),
                None => Ok(None),
            }
        }
    }
}

/// Shuts the device down (and its LED off) on every exit path.
struct SourceGuard(IMFMediaSource);

impl Drop for SourceGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = self.0.Shutdown();
        }
    }
}

unsafe fn capture_loop(
    shared: &Arc<Shared>,
    preferred_link: Option<&str>,
) -> Result<(), CameraError> {
    unsafe {
        let mut found = enumerate_devices()?;
        if found.is_empty() {
            return Err(CameraError::NotFound);
        }
        let devices: Vec<CameraDevice> = found.iter().map(|(d, _)| d.clone()).collect();
        let active = select_device(&devices, preferred_link);
        shared.push_event(CameraEvent::Devices { devices, active });

        let mut source = FrameSource::open(found.swap_remove(active).1)?;

        let decoder_busy = Arc::new(AtomicBool::new(false));
        let (tx, rx) = sync_channel::<GrayImage>(1);
        let decoder = {
            let shared = Arc::clone(shared);
            let busy = Arc::clone(&decoder_busy);
            std::thread::spawn(move || {
                while let Ok(gray) = rx.recv() {
                    if shared.stopped() {
                        break;
                    }
                    if let Some(text) = decode_qr_from_gray(&gray) {
                        // Stop first so the camera turns off right after a successful read.
                        shared.stop.store(true, Ordering::SeqCst);
                        shared.push_event(CameraEvent::Decoded(text));
                        break;
                    }
                    busy.store(false, Ordering::SeqCst);
                }
            })
        };

        let mut last_decode: Option<Instant> = None;
        let result = loop {
            if shared.stopped() {
                break Ok(());
            }
            let frame = match source.next_frame() {
                Ok(Some(frame)) => frame,
                Ok(None) => continue,
                Err(e) => break Err(e),
            };
            let decode_due = last_decode.is_none_or(|t| t.elapsed() >= DECODE_INTERVAL);
            if decode_due && !decoder_busy.swap(true, Ordering::SeqCst) {
                last_decode = Some(Instant::now());
                let _ = tx.try_send(bgrx_to_gray(&frame));
            }
            if !shared.stopped() {
                shared.publish_frame(frame);
            }
        };

        drop(tx);
        drop(source);
        let _ = decoder.join();
        result
    }
}

/// Index of the preferred camera, or the first one when it is not connected.
fn select_device(devices: &[CameraDevice], preferred_link: Option<&str>) -> usize {
    preferred_link
        .and_then(|link| devices.iter().position(|d| d.link == link))
        .unwrap_or(0)
}

/// Physical webcams first, then software cameras.
unsafe fn enumerate_devices() -> Result<Vec<(CameraDevice, DeviceHandle)>, CameraError> {
    unsafe {
        let physical = enumerate_media_foundation()?
            .into_iter()
            .map(|(device, activate)| (device, DeviceHandle::MediaFoundation(activate)));
        let software = camera_dshow::enumerate()
            .into_iter()
            .map(|(device, moniker)| (device, DeviceHandle::DirectShow(moniker)));
        Ok(physical.chain(software).collect())
    }
}

unsafe fn enumerate_media_foundation() -> Result<Vec<(CameraDevice, IMFActivate)>, CameraError> {
    unsafe {
        let attrs = create_attributes()?;
        attrs.SetGUID(
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        )?;
        let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
        let mut count = 0u32;
        MFEnumDeviceSources(&attrs, &mut list, &mut count)?;
        if list.is_null() {
            return Ok(Vec::new());
        }

        let mut devices = Vec::with_capacity(count as usize);
        for i in 0..count as usize {
            // Takes ownership of each interface; only the array itself is freed below.
            if let Some(activate) = std::ptr::read(list.add(i)) {
                let device = CameraDevice {
                    name: read_string(&activate, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME)
                        .unwrap_or_else(|| format!("Câmera {}", i + 1)),
                    link: read_string(
                        &activate,
                        &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK,
                    )
                    .unwrap_or_default(),
                };
                devices.push((device, activate));
            }
        }
        CoTaskMemFree(Some(list as *const _));
        Ok(devices)
    }
}

unsafe fn create_attributes() -> Result<IMFAttributes, CameraError> {
    let mut attrs = None;
    unsafe {
        MFCreateAttributes(&mut attrs, 1)?;
    }
    attrs.ok_or(CameraError::Other(0))
}

unsafe fn read_string(activate: &IMFActivate, key: &GUID) -> Option<String> {
    unsafe {
        let mut value = PWSTR::null();
        let mut len = 0u32;
        activate
            .GetAllocatedString(key, &mut value, &mut len)
            .ok()?;
        let text = value.to_string().ok();
        CoTaskMemFree(Some(value.0 as *const _));
        text.filter(|t| !t.trim().is_empty())
    }
}

/// Opens the source converting whatever the camera delivers (MJPG, NV12, YUY2...) to RGB32.
unsafe fn open_reader(source: &IMFMediaSource) -> Result<IMFSourceReader, CameraError> {
    unsafe {
        let attrs = create_attributes()?;
        attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
        let reader = MFCreateSourceReaderFromMediaSource(source, &attrs)?;
        reader.SetStreamSelection(ALL_STREAMS, false)?;
        reader.SetStreamSelection(VIDEO_STREAM, true)?;

        let mut candidates = Vec::new();
        let mut index = 0;
        while let Ok(native) = reader.GetNativeMediaType(VIDEO_STREAM, index) {
            index += 1;
            let Ok(size) = native.GetUINT64(&MF_MT_FRAME_SIZE) else {
                continue;
            };
            let (w, h) = unpack_u64(size);
            let (num, den) = unpack_u64(native.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(0));
            candidates.push((
                format_rank(w, h, num.checked_div(den).unwrap_or(0)),
                size,
                native,
            ));
        }
        candidates.sort_by_key(|(rank, _, _)| *rank);

        let mut last_error = CameraError::Other(0);
        for (_, size, native) in &candidates {
            let output = MFCreateMediaType()?;
            output.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            output.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            output.SetUINT64(&MF_MT_FRAME_SIZE, *size)?;
            let applied = reader
                .SetCurrentMediaType(VIDEO_STREAM, None, native)
                .and_then(|()| reader.SetCurrentMediaType(VIDEO_STREAM, None, &output));
            match applied {
                Ok(()) => return Ok(reader),
                Err(e) => last_error = e.into(),
            }
        }
        Err(last_error)
    }
}

fn unpack_u64(v: u64) -> (u32, u32) {
    ((v >> 32) as u32, v as u32)
}

/// Lower is better: smooth enough, close to 720p (plenty for a QR Code and cheap to decode), and
/// about 30 fps.
fn format_rank(w: u32, h: u32, fps: u32) -> (bool, i64, bool, Reverse<u32>) {
    let distance = (i64::from(w) * i64::from(h) - TARGET_PIXELS).abs();
    (fps < 15, distance, fps > 31, Reverse(fps))
}

#[derive(Debug, Clone, Copy)]
struct OutputFormat {
    width: u32,
    height: u32,
    stride: i32,
}

impl OutputFormat {
    unsafe fn current(reader: &IMFSourceReader) -> Result<Self, CameraError> {
        unsafe {
            let media_type = reader.GetCurrentMediaType(VIDEO_STREAM)?;
            let (width, height) = unpack_u64(media_type.GetUINT64(&MF_MT_FRAME_SIZE)?);
            if width == 0 || height == 0 || width > 16_384 || height > 16_384 {
                return Err(CameraError::Other(0));
            }
            let stride = media_type
                .GetUINT32(&MF_MT_DEFAULT_STRIDE)
                .map(|s| s as i32)
                .unwrap_or(width as i32 * 4);
            Ok(Self {
                width,
                height,
                stride,
            })
        }
    }
}

unsafe fn read_frame(
    buffer: &IMFMediaBuffer,
    format: OutputFormat,
) -> Result<CameraFrame, CameraError> {
    unsafe {
        let mut data = std::ptr::null_mut();
        let mut len = 0u32;

        // `Lock2D` reports the real pitch, including bottom-up images (negative pitch).
        if let Ok(buffer_2d) = buffer.cast::<IMF2DBuffer>() {
            let mut pitch = 0i32;
            if buffer_2d.Lock2D(&mut data, &mut pitch).is_ok() {
                let valid = !data.is_null() && pitch.unsigned_abs() >= format.width * 4;
                let bgrx = if valid {
                    Some(copy_rows(data, pitch as isize, format.width, format.height))
                } else {
                    None
                };
                let _ = buffer_2d.Unlock2D();
                return into_frame(bgrx, format);
            }
        }

        buffer.Lock(&mut data, None, Some(&mut len))?;
        let abs_stride = format.stride.unsigned_abs() as usize;
        let rows = format.height as usize;
        let valid = !data.is_null()
            && abs_stride >= format.width as usize * 4
            && len as usize >= abs_stride * rows;
        let bgrx = if valid {
            let first_row = if format.stride < 0 {
                data.add(abs_stride * (rows - 1))
            } else {
                data
            };
            Some(copy_rows(
                first_row,
                format.stride as isize,
                format.width,
                format.height,
            ))
        } else {
            None
        };
        let _ = buffer.Unlock();
        into_frame(bgrx, format)
    }
}

fn into_frame(bgrx: Option<Vec<u8>>, format: OutputFormat) -> Result<CameraFrame, CameraError> {
    bgrx.map(|bgrx| CameraFrame {
        width: format.width,
        height: format.height,
        bgrx,
    })
    .ok_or(CameraError::Other(0))
}

/// Copies a locked image into tightly packed top-down rows.
///
/// # Safety
/// `first_row + pitch * y` must be readable for `width * 4` bytes for every `y < height`.
unsafe fn copy_rows(first_row: *const u8, pitch: isize, width: u32, height: u32) -> Vec<u8> {
    let row_len = width as usize * 4;
    let mut out = Vec::with_capacity(row_len * height as usize);
    for y in 0..height as isize {
        out.extend_from_slice(unsafe {
            std::slice::from_raw_parts(first_row.offset(pitch * y), row_len)
        });
    }
    out
}

fn bgrx_to_gray(frame: &CameraFrame) -> GrayImage {
    let mut gray = GrayImage::new(frame.width, frame.height);
    for (dst, src) in gray.iter_mut().zip(frame.bgrx.chunks_exact(4)) {
        let (b, g, r) = (src[0] as u32, src[1] as u32, src[2] as u32);
        *dst = ((77 * r + 150 * g + 29 * b) >> 8) as u8;
    }
    gray
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::qr_render::{GeneratedQr, QrStyle};

    #[test]
    fn prefers_smooth_720p_format() {
        let mut formats = [
            (2560, 1440, 30),
            (1280, 720, 10),
            (640, 480, 30),
            (1280, 720, 60),
            (1280, 720, 30),
            (1920, 1080, 30),
        ];
        formats.sort_by_key(|&(w, h, fps)| format_rank(w, h, fps));
        assert_eq!(formats[0], (1280, 720, 30));
        assert_eq!(formats[1], (1280, 720, 60));
        assert_eq!(formats[5], (1280, 720, 10));
    }

    #[test]
    fn reopens_preferred_camera_and_falls_back_to_first() {
        let devices = ["a", "b"].map(|link| CameraDevice {
            name: "Webcam".into(),
            link: link.into(),
        });
        assert_eq!(select_device(&devices, Some("b")), 1);
        assert_eq!(select_device(&devices, Some("desconectada")), 0);
        assert_eq!(select_device(&devices, None), 0);
    }

    #[test]
    fn maps_device_errors_to_user_facing_reasons() {
        let map = |code: u32| CameraError::from_hresult(code as i32);
        assert_eq!(map(0x8007_0005), CameraError::Blocked);
        assert_eq!(map(0xC00D_3EA3), CameraError::InUse);
        assert_eq!(map(0xC00D_3EA2), CameraError::Disconnected);
        assert!(map(0x8000_4005).message().contains("0x80004005"));
    }

    #[test]
    fn decodes_top_down_and_bottom_up_padded_frames() {
        let payload = "https://github.com/vluzrmos/qr-gen";
        let size = 300u32;
        let qr = GeneratedQr::generate(payload, QrStyle::default()).unwrap();
        let pixels = qr.render_bgra(size, false).unwrap();
        let row = size as usize * 4;
        let pitch = row + 32;

        for bottom_up in [false, true] {
            let mut locked = vec![0u8; pitch * size as usize];
            for y in 0..size as usize {
                let dst = if bottom_up { size as usize - 1 - y } else { y };
                locked[dst * pitch..][..row].copy_from_slice(&pixels[y * row..][..row]);
            }
            let bgrx = unsafe {
                if bottom_up {
                    let first = locked.as_ptr().add(pitch * (size as usize - 1));
                    copy_rows(first, -(pitch as isize), size, size)
                } else {
                    copy_rows(locked.as_ptr(), pitch as isize, size, size)
                }
            };
            assert_eq!(bgrx, pixels);
            let gray = bgrx_to_gray(&CameraFrame {
                width: size,
                height: size,
                bgrx,
            });
            assert_eq!(decode_qr_from_gray(&gray).as_deref(), Some(payload));
        }
    }

    #[test]
    fn coalesces_frames_and_stops_on_drop() {
        let session = CameraSession {
            shared: Arc::new(Shared {
                hwnd: 0,
                stop: AtomicBool::new(false),
                frame: Mutex::new(None),
                events: Mutex::new(Vec::new()),
            }),
            thread: None,
        };
        for width in 1..=3 {
            session.shared.publish_frame(CameraFrame {
                width,
                height: 1,
                bgrx: Vec::new(),
            });
        }
        assert_eq!(session.take_frame().map(|f| f.width), Some(3));
        assert!(session.take_frame().is_none());

        let shared = Arc::clone(&session.shared);
        drop(session);
        assert!(shared.stopped());
    }

    /// Needs a webcam: `cargo test real_camera -- --ignored --nocapture`.
    /// Opens the default camera twice and then every other one. Only prints measurements and the
    /// decoded text; no image is shown or saved.
    #[test]
    #[ignore = "turns on physical cameras"]
    fn real_cameras_deliver_frames_and_restart() {
        let mut previous = None;
        let mut links: Vec<Option<String>> = vec![None, None];
        let mut round = 0;
        while round < links.len() {
            let started = Instant::now();
            let session =
                CameraSession::start(std::ptr::null_mut(), links[round].clone(), previous.take());
            let mut first_frame = None;
            let mut frames = 0u32;
            let mut last = None;
            let mut decoded = false;
            while !decoded && started.elapsed() < Duration::from_secs(5) {
                for event in session.take_events() {
                    match event {
                        CameraEvent::Devices { devices, active } => {
                            println!(
                                "câmera {} de {}: {}",
                                active + 1,
                                devices.len(),
                                devices[active].name
                            );
                            if round == 0 {
                                links.extend(devices[1..].iter().map(|d| Some(d.link.clone())));
                            }
                        }
                        CameraEvent::Decoded(text) => {
                            println!("  QR Code lido em {:?}: {text}", started.elapsed());
                            decoded = true;
                        }
                        CameraEvent::Failed(e) => panic!("{}: {}", e.title(), e.message()),
                    }
                }
                if let Some(frame) = session.take_frame() {
                    first_frame.get_or_insert_with(Instant::now);
                    frames += 1;
                    last = Some(frame);
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            if let (Some(first), Some(frame)) = (first_frame, last) {
                println!(
                    "  {}x{}, {:.1} fps, 1º quadro em {:?}",
                    frame.width,
                    frame.height,
                    frames as f32 / first.elapsed().as_secs_f32(),
                    first - started,
                );
            } else {
                assert!(decoded, "nenhum quadro recebido");
            }
            let stopping = Instant::now();
            let handle = session.stop().unwrap();
            while !handle.is_finished() && stopping.elapsed() < Duration::from_secs(3) {
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(handle.is_finished(), "a câmera não desligou");
            println!("  desligou em {:?}", stopping.elapsed());
            previous = Some(handle);
            round += 1;
        }
    }
}
