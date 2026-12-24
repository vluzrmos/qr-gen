//! Software cameras that only exist in DirectShow (OBS Virtual Camera and similar).
//!
//! Media Foundation, used for physical webcams in [`crate::camera`], does not list them.

// `ISampleGrabber` keeps the method names of the Windows API.
#![allow(non_snake_case)]

use std::time::{Duration, Instant};

use windows::Win32::Foundation::{BOOL, E_FAIL};
use windows::Win32::Media::DirectShow::{
    CDEF_DEVMON_FILTER, IBaseFilter, ICaptureGraphBuilder2, ICreateDevEnum, IGraphBuilder,
    IMediaControl,
};
use windows::Win32::Media::MediaFoundation::{
    AM_MEDIA_TYPE, CLSID_CaptureGraphBuilder2, CLSID_FilterGraph, CLSID_SystemDeviceEnum,
    CLSID_VideoInputDeviceCategory, FORMAT_VideoInfo, MEDIASUBTYPE_RGB24, MEDIASUBTYPE_RGB32,
    MEDIATYPE_Video, PIN_CATEGORY_CAPTURE, VIDEOINFOHEADER,
};
use windows::Win32::System::Com::StructuredStorage::IPropertyBag;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IMoniker,
};
use windows::core::{BSTR, GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, PCWSTR, VARIANT, w};

use crate::camera::{CameraDevice, CameraError, CameraFrame};

const CLSID_SAMPLE_GRABBER: GUID = GUID::from_u128(0xc1f400a0_3f08_11d3_9f0b_006008039e37);
const CLSID_NULL_RENDERER: GUID = GUID::from_u128(0xc1f400a4_3f08_11d3_9f0b_006008039e37);

/// The graph is running but no sample has arrived yet.
const VFW_E_WRONG_STATE: HRESULT = HRESULT(0x8004_0227_u32 as i32);

const FRAME_INTERVAL: Duration = Duration::from_millis(33);
const FIRST_FRAME_TIMEOUT: Duration = Duration::from_secs(5);

/// Still shipped with Windows (qedit.dll), but no longer present in the SDK metadata.
#[windows_core::interface("6b652fff-11fe-4fce-92ad-0266b5d7c78f")]
unsafe trait ISampleGrabber: IUnknown {
    unsafe fn SetOneShot(&self, one_shot: BOOL) -> HRESULT;
    unsafe fn SetMediaType(&self, media_type: *const AM_MEDIA_TYPE) -> HRESULT;
    unsafe fn GetConnectedMediaType(&self, media_type: *mut AM_MEDIA_TYPE) -> HRESULT;
    unsafe fn SetBufferSamples(&self, buffer: BOOL) -> HRESULT;
    unsafe fn GetCurrentBuffer(&self, size: *mut i32, buffer: *mut u8) -> HRESULT;
}

/// Lists software cameras. Failures only mean there is nothing extra to offer.
///
/// # Safety
/// COM must be initialized on the calling thread.
pub unsafe fn enumerate() -> Vec<(CameraDevice, IMoniker)> {
    let mut devices = Vec::new();
    unsafe {
        let Ok(dev_enum) = CoCreateInstance::<_, ICreateDevEnum>(
            &CLSID_SystemDeviceEnum,
            None,
            CLSCTX_INPROC_SERVER,
        ) else {
            return devices;
        };
        let mut monikers = None;
        // Only software filters: physical cameras already come from Media Foundation.
        let created = dev_enum.CreateClassEnumerator(
            &CLSID_VideoInputDeviceCategory,
            &mut monikers,
            CDEF_DEVMON_FILTER,
        );
        let (Ok(()), Some(monikers)) = (created, monikers) else {
            return devices;
        };
        loop {
            let mut item = [None];
            if monikers.Next(&mut item, None).0 != 0 {
                break;
            }
            let Some(moniker) = item[0].take() else {
                break;
            };
            if let Some(device) = describe(&moniker) {
                devices.push((device, moniker));
            }
        }
    }
    devices
}

unsafe fn describe(moniker: &IMoniker) -> Option<CameraDevice> {
    unsafe {
        let bag: IPropertyBag = moniker.BindToStorage(None, None).ok()?;
        if read_property(&bag, w!("DevicePath")).is_some() {
            return None;
        }
        let name = read_property(&bag, w!("FriendlyName"))?;
        let display = moniker.GetDisplayName(None, None).ok()?;
        let link = display.to_string().ok();
        CoTaskMemFree(Some(display.0 as *const _));
        Some(CameraDevice { name, link: link? })
    }
}

unsafe fn read_property(bag: &IPropertyBag, name: PCWSTR) -> Option<String> {
    let mut value = VARIANT::default();
    unsafe {
        bag.Read(name, &mut value, None).ok()?;
    }
    let text = BSTR::try_from(&value).ok()?.to_string();
    (!text.trim().is_empty()).then_some(text)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PixelFormat {
    Bgrx,
    Bgr24,
    Nv12,
    I420,
    Yv12,
    Yuy2,
}

impl PixelFormat {
    fn from_subtype(subtype: &GUID) -> Option<Self> {
        if *subtype == MEDIASUBTYPE_RGB32 {
            return Some(Self::Bgrx);
        }
        if *subtype == MEDIASUBTYPE_RGB24 {
            return Some(Self::Bgr24);
        }
        // YUV subtypes are the FourCC followed by a fixed suffix.
        let suffix = GUID {
            data1: 0,
            ..*subtype
        };
        if suffix != GUID::from_u128(0x00000000_0000_0010_8000_00aa00389b71) {
            return None;
        }
        match &subtype.data1.to_le_bytes() {
            b"NV12" => Some(Self::Nv12),
            b"I420" | b"IYUV" => Some(Self::I420),
            b"YV12" => Some(Self::Yv12),
            b"YUY2" => Some(Self::Yuy2),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct ImageLayout {
    format: PixelFormat,
    width: usize,
    height: usize,
    /// Only meaningful for RGB; YUV images are always top-down.
    bottom_up: bool,
}

impl ImageLayout {
    fn row_len(&self) -> usize {
        match self.format {
            PixelFormat::Bgrx => self.width * 4,
            PixelFormat::Bgr24 => (self.width * 3).next_multiple_of(4),
            PixelFormat::Yuy2 => (self.width * 2).next_multiple_of(4),
            PixelFormat::Nv12 | PixelFormat::I420 | PixelFormat::Yv12 => self.width,
        }
    }

    fn byte_len(&self) -> usize {
        let main = self.row_len() * self.height;
        match self.format {
            PixelFormat::Nv12 | PixelFormat::I420 | PixelFormat::Yv12 => main + main / 2,
            _ => main,
        }
    }

    /// Converts to top-down BGRX. `data` must hold at least `byte_len()` bytes.
    fn to_bgrx(self, data: &[u8]) -> Vec<u8> {
        let (w, h, row_len) = (self.width, self.height, self.row_len());
        let mut out = vec![0u8; w * h * 4];
        let luma_len = w * h;
        let write_pair = yuv_pair_writer(h >= 720);
        for (y, dst) in out.chunks_exact_mut(w * 4).enumerate() {
            let rgb = matches!(self.format, PixelFormat::Bgrx | PixelFormat::Bgr24);
            let src_y = if rgb && self.bottom_up { h - 1 - y } else { y };
            let row = &data[src_y * row_len..][..row_len];
            // Two horizontal pixels share the same chroma in every supported YUV format.
            let pairs = dst.as_chunks_mut::<8>().0.iter_mut();
            match self.format {
                PixelFormat::Bgrx => dst.copy_from_slice(row),
                PixelFormat::Bgr24 => {
                    let pixels = dst.as_chunks_mut::<4>().0.iter_mut();
                    for (px, src) in pixels.zip(row.as_chunks::<3>().0) {
                        px[..3].copy_from_slice(src);
                    }
                }
                PixelFormat::Yuy2 => {
                    for (px, &[y0, u, y1, v]) in pairs.zip(row.as_chunks::<4>().0) {
                        write_pair(px, [y0, y1], u, v);
                    }
                }
                PixelFormat::Nv12 => {
                    let chroma = &data[luma_len + (y / 2) * w..][..w];
                    let luma = row.as_chunks::<2>().0;
                    for ((px, &luma), &[u, v]) in pairs.zip(luma).zip(chroma.as_chunks::<2>().0) {
                        write_pair(px, luma, u, v);
                    }
                }
                PixelFormat::I420 | PixelFormat::Yv12 => {
                    let first = &data[luma_len + (y / 2) * (w / 2)..][..w / 2];
                    let second = &data[luma_len + luma_len / 4 + (y / 2) * (w / 2)..][..w / 2];
                    let (us, vs) = match self.format {
                        PixelFormat::I420 => (first, second),
                        _ => (second, first),
                    };
                    let luma = row.as_chunks::<2>().0;
                    for ((px, &luma), (&u, &v)) in pairs.zip(luma).zip(us.iter().zip(vs)) {
                        write_pair(px, luma, u, v);
                    }
                }
            }
        }
        out
    }
}

/// Limited-range YUV to BGRX for two pixels, with BT.709 coefficients for HD and BT.601 otherwise.
fn yuv_pair_writer(hd: bool) -> impl Fn(&mut [u8; 8], [u8; 2], u8, u8) {
    let (rv, gu, gv, bu) = if hd {
        (459, 55, 136, 541)
    } else {
        (409, 100, 208, 516)
    };
    move |out, luma, u, v| {
        let (u, v) = (i32::from(u) - 128, i32::from(v) - 128);
        let (b, g, r) = (bu * u, -gu * u - gv * v, rv * v);
        for (px, y) in out.as_chunks_mut::<4>().0.iter_mut().zip(luma) {
            let c = 298 * (i32::from(y) - 16) + 128;
            let to_u8 = |n: i32| (n >> 8).clamp(0, 255) as u8;
            *px = [to_u8(c + b), to_u8(c + g), to_u8(c + r), 0];
        }
    }
}

/// A running DirectShow graph: camera -> sample grabber.
pub struct DShowCapture {
    control: IMediaControl,
    grabber: ISampleGrabber,
    layout: ImageLayout,
    buffer: Vec<u8>,
    started: Instant,
    last_poll: Instant,
    got_frame: bool,
}

impl DShowCapture {
    /// # Safety
    /// COM must be initialized on the calling thread.
    pub unsafe fn open(moniker: &IMoniker) -> Result<Self, CameraError> {
        unsafe {
            // Prefer the camera's own format: OBS stops delivering frames when the system inserts
            // its color converters. They are only used for formats not handled here.
            Self::open_as(moniker, None)
                .or_else(|_| Self::open_as(moniker, Some(MEDIASUBTYPE_RGB32)))
        }
    }

    unsafe fn open_as(moniker: &IMoniker, subtype: Option<GUID>) -> Result<Self, CameraError> {
        unsafe {
            let graph: IGraphBuilder =
                CoCreateInstance(&CLSID_FilterGraph, None, CLSCTX_INPROC_SERVER)?;
            let builder: ICaptureGraphBuilder2 =
                CoCreateInstance(&CLSID_CaptureGraphBuilder2, None, CLSCTX_INPROC_SERVER)?;
            builder.SetFiltergraph(&graph)?;

            let camera: IBaseFilter = moniker.BindToObject(None, None)?;
            let grabber_filter: IBaseFilter =
                CoCreateInstance(&CLSID_SAMPLE_GRABBER, None, CLSCTX_INPROC_SERVER)?;
            let sink: IBaseFilter =
                CoCreateInstance(&CLSID_NULL_RENDERER, None, CLSCTX_INPROC_SERVER)?;
            graph.AddFilter(&camera, w!("camera"))?;
            graph.AddFilter(&grabber_filter, w!("grabber"))?;
            graph.AddFilter(&sink, w!("sink"))?;

            let grabber: ISampleGrabber = grabber_filter.cast()?;
            // A zeroed subtype accepts anything.
            let wanted = AM_MEDIA_TYPE {
                majortype: MEDIATYPE_Video,
                subtype: subtype.unwrap_or_default(),
                ..std::mem::zeroed()
            };
            grabber.SetMediaType(&wanted).ok()?;
            grabber.SetOneShot(false.into()).ok()?;
            grabber.SetBufferSamples(true.into()).ok()?;
            builder.RenderStream(
                Some(&PIN_CATEGORY_CAPTURE),
                &MEDIATYPE_Video,
                &camera,
                &grabber_filter,
                &sink,
            )?;

            let layout = connected_layout(&grabber)?;
            let capture = Self {
                control: graph.cast()?,
                grabber,
                layout,
                buffer: Vec::new(),
                started: Instant::now(),
                last_poll: Instant::now(),
                got_frame: false,
            };
            capture.control.Run()?;
            Ok(capture)
        }
    }

    /// Waits one frame interval and returns the current image, or `None` before the first one.
    ///
    /// # Safety
    /// Must be called on the thread that opened the camera.
    pub unsafe fn next_frame(&mut self) -> Result<Option<CameraFrame>, CameraError> {
        // Discounts the time spent converting the previous frame.
        std::thread::sleep(FRAME_INTERVAL.saturating_sub(self.last_poll.elapsed()));
        self.last_poll = Instant::now();
        let mut size = 0i32;
        // Without a buffer, only the size of the current sample is returned.
        let result = unsafe {
            self.grabber
                .GetCurrentBuffer(&mut size, std::ptr::null_mut())
        };
        if result == VFW_E_WRONG_STATE
            && !self.got_frame
            && self.started.elapsed() < FIRST_FRAME_TIMEOUT
        {
            return Ok(None);
        }
        result.ok()?;
        let size_bytes = usize::try_from(size).unwrap_or(0);
        if size_bytes < self.layout.byte_len() {
            return Err(CameraError::Other(E_FAIL.0));
        }
        self.buffer.resize(size_bytes, 0);
        unsafe {
            self.grabber
                .GetCurrentBuffer(&mut size, self.buffer.as_mut_ptr())
                .ok()?;
        }
        self.got_frame = true;
        Ok(Some(CameraFrame {
            width: self.layout.width as u32,
            height: self.layout.height as u32,
            bgrx: self.layout.to_bgrx(&self.buffer),
        }))
    }
}

impl Drop for DShowCapture {
    fn drop(&mut self) {
        unsafe {
            let _ = self.control.Stop();
        }
    }
}

unsafe fn connected_layout(grabber: &ISampleGrabber) -> Result<ImageLayout, CameraError> {
    unsafe {
        let mut media_type: AM_MEDIA_TYPE = std::mem::zeroed();
        grabber.GetConnectedMediaType(&mut media_type).ok()?;
        let header = (media_type.formattype == FORMAT_VideoInfo
            && media_type.cbFormat as usize >= std::mem::size_of::<VIDEOINFOHEADER>()
            && !media_type.pbFormat.is_null())
        .then(|| std::ptr::read_unaligned(media_type.pbFormat as *const VIDEOINFOHEADER));
        CoTaskMemFree(Some(media_type.pbFormat as *const _));
        drop(std::mem::ManuallyDrop::take(&mut media_type.pUnk));

        let format = PixelFormat::from_subtype(&media_type.subtype);
        let (Some(header), Some(format)) = (header, format) else {
            return Err(CameraError::Other(E_FAIL.0));
        };
        let (width, height) = (
            header.bmiHeader.biWidth.unsigned_abs() as usize,
            header.bmiHeader.biHeight.unsigned_abs() as usize,
        );
        // Subsampled formats need even dimensions, which every real camera has.
        let valid = |n: usize| (2..=16_384).contains(&n) && n.is_multiple_of(2);
        if !valid(width) || !valid(height) {
            return Err(CameraError::Other(E_FAIL.0));
        }
        Ok(ImageLayout {
            format,
            width,
            height,
            bottom_up: header.bmiHeader.biHeight > 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 4x2 image: white, black, red, red on both rows (BT.601 limited range).
    const Y: [u8; 4] = [235, 16, 81, 81];

    fn assert_pixels(layout: ImageLayout, data: &[u8]) {
        assert_eq!(data.len(), layout.byte_len(), "{:?}", layout.format);
        let out = layout.to_bgrx(data);
        let expected = [[255, 255, 255], [0, 0, 0], [0, 0, 255], [0, 0, 255]];
        for (i, px) in out.chunks(4).enumerate() {
            for (got, want) in px.iter().zip(expected[i % 4]) {
                assert!(
                    got.abs_diff(want) <= 2,
                    "{:?} pixel {i}: {px:?}",
                    layout.format
                );
            }
        }
    }

    #[test]
    fn converts_every_supported_format() {
        let layout = |format| ImageLayout {
            format,
            width: 4,
            height: 2,
            bottom_up: false,
        };
        let luma = [Y, Y].concat();
        assert_pixels(
            layout(PixelFormat::Nv12),
            &[&luma[..], &[128, 128, 90, 240]].concat(),
        );
        assert_pixels(
            layout(PixelFormat::I420),
            &[&luma[..], &[128, 90, 128, 240]].concat(),
        );
        assert_pixels(
            layout(PixelFormat::Yv12),
            &[&luma[..], &[128, 240, 128, 90]].concat(),
        );
        assert_pixels(
            layout(PixelFormat::Yuy2),
            &[235, 128, 16, 128, 81, 90, 81, 240].repeat(2),
        );
        assert_pixels(
            layout(PixelFormat::Bgr24),
            &[255, 255, 255, 0, 0, 0, 0, 0, 255, 0, 0, 255].repeat(2),
        );
    }

    #[test]
    fn flips_bottom_up_rgb() {
        let layout = ImageLayout {
            format: PixelFormat::Bgrx,
            width: 2,
            height: 2,
            bottom_up: true,
        };
        let out = layout.to_bgrx(&[1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4]);
        assert_eq!(out, [3, 3, 3, 3, 4, 4, 4, 4, 1, 1, 1, 1, 2, 2, 2, 2]);
    }

    #[test]
    fn recognizes_native_subtypes() {
        let nv12 = GUID::from_u128(0x3231564e_0000_0010_8000_00aa00389b71);
        let mjpg = GUID::from_u128(0x47504a4d_0000_0010_8000_00aa00389b71);
        assert_eq!(PixelFormat::from_subtype(&nv12), Some(PixelFormat::Nv12));
        assert_eq!(PixelFormat::from_subtype(&mjpg), None);
        assert_eq!(
            PixelFormat::from_subtype(&MEDIASUBTYPE_RGB32),
            Some(PixelFormat::Bgrx)
        );
    }
}
