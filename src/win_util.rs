use std::ffi::{OsStr, c_void};
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_TRANSITIONS_FORCEDISABLED, DwmFlush, DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, SelectObject,
};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows_sys::Win32::UI::Controls::EM_GETSEL;
use windows_sys::Win32::UI::Controls::Dialogs::{
    CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW, ChooseColorW,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, DI_NORMAL, DrawIconEx, GetSystemMetrics, GetWindowTextLengthW,
    GetWindowTextW, HICON, ICONINFO, IMAGE_ICON, LR_DEFAULTCOLOR, LoadImageW, MB_ICONERROR, MB_OK,
    MB_SETFOREGROUND, MessageBoxW, SM_CXICON, SM_CXSMICON, SW_HIDE, SW_SHOWNORMAL, SendMessageW,
    SetWindowTextW, ShowWindow,
};

const CF_UNICODETEXT: u32 = 13;

pub fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

pub fn normalize_crlf(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 16);
    let mut prev_cr = false;
    for ch in s.chars() {
        if ch == '\n' && !prev_cr {
            out.push('\r');
        }
        out.push(ch);
        prev_cr = ch == '\r';
    }
    out
}

pub fn edit_text(edit: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(edit).max(0) as usize;
        let mut buf = vec![0u16; len + 1];
        let copied = GetWindowTextW(edit, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
        String::from_utf16_lossy(&buf[..copied])
    }
}

pub fn selected_edit_text(edit: HWND) -> Option<String> {
    let (mut start, mut end) = (0u32, 0u32);
    unsafe {
        SendMessageW(
            edit,
            EM_GETSEL,
            &mut start as *mut u32 as WPARAM,
            &mut end as *mut u32 as LPARAM,
        );
    }
    // Positions are in UTF-16 units
    let text: Vec<u16> = edit_text(edit).encode_utf16().collect();
    let selection = text.get(start as usize..(end as usize).min(text.len()))?;
    (!selection.is_empty()).then(|| strip_cr(&String::from_utf16_lossy(selection)))
}

pub fn strip_cr(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "")
}

pub fn set_edit_text(edit: HWND, text: &str) {
    let text = to_wide(text);
    unsafe { SetWindowTextW(edit, text.as_ptr()) };
}

/// Plain message box, for errors that may come from the drawing code itself.
pub fn show_error_message(title: &str, text: &str) {
    let (title, text) = (to_wide(title), to_wide(text));
    unsafe {
        MessageBoxW(
            null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
        );
    }
}

/// Application icon at the given size. The caller destroys it.
pub fn load_app_icon(width: i32, height: i32) -> HICON {
    unsafe {
        LoadImageW(
            GetModuleHandleW(null()),
            std::ptr::without_provenance(1), // icon resource id set in build.rs
            IMAGE_ICON,
            width,
            height,
            LR_DEFAULTCOLOR,
        ) as HICON
    }
}

/// Icons for a window class, as `(hIcon, hIconSm)`.
///
/// They belong to the class for the whole process lifetime, so they must not be destroyed when a
/// window closes: the next window of the same class would show a generic icon.
pub fn window_class_icons() -> (HICON, HICON) {
    let (big, small) = unsafe {
        (
            GetSystemMetrics(SM_CXICON).max(32),
            GetSystemMetrics(SM_CXSMICON).max(16),
        )
    };
    (load_app_icon(big, big), load_app_icon(small, small))
}

pub fn copy_text_to_clipboard(text: &str) -> Result<(), String> {
    let wide = to_wide(text);
    let byte_len = wide.len() * std::mem::size_of::<u16>();

    unsafe {
        if OpenClipboard(null_mut()) == 0 {
            return Err("Não foi possível abrir a área de transferência.".into());
        }

        EmptyClipboard();

        let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len);
        if hmem.is_null() {
            CloseClipboard();
            return Err("Falha ao alocar memória para a área de transferência.".into());
        }

        let ptr = GlobalLock(hmem) as *mut u16;
        if ptr.is_null() {
            CloseClipboard();
            return Err("Falha ao bloquear memória para a área de transferência.".into());
        }

        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
        GlobalUnlock(hmem);

        if SetClipboardData(CF_UNICODETEXT, hmem).is_null() {
            CloseClipboard();
            return Err("Falha ao definir dados na área de transferência.".into());
        }

        CloseClipboard();
    }

    Ok(())
}

pub fn open_url(url: &str) {
    let op = to_wide("open");
    let target = to_wide(url);
    unsafe {
        ShellExecuteW(
            null_mut(),
            op.as_ptr(),
            target.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        );
    }
}

/// Modern COM `IFileSaveDialog` (Vista+/Win10/Win11) — fully compatible with OneDrive,
/// Google Drive, and other cloud-synced folders where legacy `GetSaveFileNameW` fails.
pub fn modern_save_file_dialog(
    owner: HWND,
    title: &str,
    default_name: &str,
    default_ext: &str,
    filters: &[(&str, &str)],
) -> Option<PathBuf> {
    use windows::Win32::Foundation::HWND as WinHwnd;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{
        FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_OVERWRITEPROMPT,
        FOS_PATHMUSTEXIST, FileSaveDialog, IFileSaveDialog, SIGDN_FILESYSPATH,
    };
    use windows::core::{HSTRING, PCWSTR};

    unsafe {
        let dialog: IFileSaveDialog =
            CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;

        if let Ok(mut opts) = dialog.GetOptions() {
            opts |= FOS_OVERWRITEPROMPT | FOS_NOCHANGEDIR | FOS_FORCEFILESYSTEM;
            opts.0 &= !(FOS_FILEMUSTEXIST.0 | FOS_PATHMUSTEXIST.0);
            let _ = dialog.SetOptions(opts);
        }

        let _ = dialog.SetTitle(&HSTRING::from(title));
        let _ = dialog.SetFileName(&HSTRING::from(default_name));
        let _ = dialog.SetDefaultExtension(&HSTRING::from(default_ext));

        // Keep wide strings alive across SetFileTypes + Show
        let wide_pairs: Vec<(Vec<u16>, Vec<u16>)> = filters
            .iter()
            .map(|(name, spec)| (to_wide(name), to_wide(spec)))
            .collect();
        let specs: Vec<COMDLG_FILTERSPEC> = wide_pairs
            .iter()
            .map(|(n, s)| COMDLG_FILTERSPEC {
                pszName: PCWSTR(n.as_ptr()),
                pszSpec: PCWSTR(s.as_ptr()),
            })
            .collect();
        if !specs.is_empty() {
            let _ = dialog.SetFileTypes(&specs);
            let _ = dialog.SetFileTypeIndex(1);
        }

        dialog.Show(WinHwnd(owner)).ok()?;

        let item = dialog.GetResult().ok()?;
        let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path_str = pwstr.to_string().ok();
        CoTaskMemFree(Some(pwstr.0 as *const _));

        path_str.map(PathBuf::from)
    }
}

/// Modern COM `IFileOpenDialog` (Vista+/Win10/Win11) — compatible with OneDrive and cloud folders.
pub fn modern_open_file_dialog(
    owner: HWND,
    title: &str,
    filters: &[(&str, &str)],
) -> Option<PathBuf> {
    use windows::Win32::Foundation::HWND as WinHwnd;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{
        FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_PATHMUSTEXIST, FileOpenDialog,
        IFileOpenDialog, SIGDN_FILESYSPATH,
    };
    use windows::core::{HSTRING, PCWSTR};

    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;

        if let Ok(mut opts) = dialog.GetOptions() {
            opts |= FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST | FOS_NOCHANGEDIR;
            opts.0 &= !FOS_PATHMUSTEXIST.0;
            let _ = dialog.SetOptions(opts);
        }

        let _ = dialog.SetTitle(&HSTRING::from(title));

        let wide_pairs: Vec<(Vec<u16>, Vec<u16>)> = filters
            .iter()
            .map(|(name, spec)| (to_wide(name), to_wide(spec)))
            .collect();
        let specs: Vec<COMDLG_FILTERSPEC> = wide_pairs
            .iter()
            .map(|(n, s)| COMDLG_FILTERSPEC {
                pszName: PCWSTR(n.as_ptr()),
                pszSpec: PCWSTR(s.as_ptr()),
            })
            .collect();
        if !specs.is_empty() {
            let _ = dialog.SetFileTypes(&specs);
            let _ = dialog.SetFileTypeIndex(1);
        }

        dialog.Show(WinHwnd(owner)).ok()?;

        let item = dialog.GetResult().ok()?;
        let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path_str = pwstr.to_string().ok();
        CoTaskMemFree(Some(pwstr.0 as *const _));

        path_str.map(PathBuf::from)
    }
}

pub fn open_image_file_dialog(owner: HWND) -> Option<PathBuf> {
    modern_open_file_dialog(
        owner,
        "Selecionar imagem com QR Code",
        &[
            (
                "Imagens (*.png;*.jpg;*.jpeg;*.bmp;*.webp;*.gif)",
                "*.png;*.jpg;*.jpeg;*.bmp;*.webp;*.gif",
            ),
            ("Todos os arquivos (*.*)", "*.*"),
        ],
    )
}

pub fn save_text_file_dialog(owner: HWND, default_name: &str) -> Option<PathBuf> {
    modern_save_file_dialog(
        owner,
        "Salvar conteúdo como...",
        default_name,
        "txt",
        &[
            ("Arquivo de texto (*.txt)", "*.txt"),
            ("Todos os arquivos (*.*)", "*.*"),
        ],
    )
}

/// Opens the native Windows color picker dialog (`ChooseColorW`).
/// Input and output are `(r, g, b)`.
pub fn pick_color_dialog(owner: HWND, initial: (u8, u8, u8)) -> Option<(u8, u8, u8)> {
    let mut custom_colors = [
        0x002A_170Fu32,
        0x00FC_FAF8,
        0x00E9_A50E,
        0x0081_B910,
        0x00F7_55A8,
        0x0016_73F9,
        0x0044_44EF,
        0x0000_0000,
        0x00FF_FFFF,
        0x00FF_FFFF,
        0x00FF_FFFF,
        0x00FF_FFFF,
        0x00FF_FFFF,
        0x00FF_FFFF,
        0x00FF_FFFF,
        0x00FF_FFFF,
    ];
    let init_ref = (initial.0 as u32) | ((initial.1 as u32) << 8) | ((initial.2 as u32) << 16);

    let mut cc: CHOOSECOLORW = unsafe { std::mem::zeroed() };
    cc.lStructSize = std::mem::size_of::<CHOOSECOLORW>() as u32;
    cc.hwndOwner = owner;
    cc.rgbResult = init_ref;
    cc.lpCustColors = custom_colors.as_mut_ptr();
    cc.Flags = CC_FULLOPEN | CC_RGBINIT;

    let ok = unsafe { ChooseColorW(&mut cc) };
    if ok != 0 {
        let r = (cc.rgbResult & 0xFF) as u8;
        let g = ((cc.rgbResult >> 8) & 0xFF) as u8;
        let b = ((cc.rgbResult >> 16) & 0xFF) as u8;
        Some((r, g, b))
    } else {
        None
    }
}

/// Generates a crisp 32x32 QR Gen icon in memory (fallback if the embedded .ico isn't loaded).
pub fn create_qr_gen_icon() -> HICON {
    const SIZE: i32 = 32;

    #[rustfmt::skip]
    const PATTERN: [&str; 16] = [
        "................",
        "................",
        "................",
        "...####.####....",
        "...#..#.#..#....",
        "...#..#.#..#....",
        "...####.####....",
        "................",
        "...####.++++....",
        "...#..#.++++....",
        "...#..#.++++....",
        "...####.++++....",
        "................",
        "................",
        "................",
        "................",
    ];

    unsafe {
        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = SIZE;
        bmi.bmiHeader.biHeight = -SIZE;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;

        let mut bits: *mut c_void = null_mut();
        let hbm_color = CreateDIBSection(null_mut(), &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if hbm_color.is_null() || bits.is_null() {
            return null_mut();
        }

        let pixels = std::slice::from_raw_parts_mut(bits as *mut u32, (SIZE * SIZE) as usize);
        for y in 0..SIZE {
            for x in 0..SIZE {
                let px = (x / 2) as usize;
                let py = (y / 2) as usize;
                let ch = PATTERN[py].as_bytes()[px];
                let corner = (x == 0 || x == SIZE - 1) && (y == 0 || y == SIZE - 1);
                let border = x == 0 || x == SIZE - 1 || y == 0 || y == SIZE - 1;
                let color: u32 = if corner {
                    0x0000_0000
                } else if border {
                    0xFF33_4155 // slate #334155
                } else if ch == b'+' {
                    0xFFF8_FAFC // white #F8FAFC
                } else if ch == b'#' {
                    0xFF38_BDF8 // cyan #38BDF8
                } else {
                    0xFF0F_172A // deep slate #0F172A
                };
                pixels[(y * SIZE + x) as usize] = color;
            }
        }

        let mask_bits = [0u8; ((SIZE * SIZE) / 8) as usize];
        let hbm_mask = CreateBitmap(SIZE, SIZE, 1, 1, mask_bits.as_ptr() as *const _);
        let icon_info = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };

        let hicon = CreateIconIndirect(&icon_info);
        DeleteObject(hbm_color);
        DeleteObject(hbm_mask);
        hicon
    }
}

/// Renders a copy of `base_icon` with an orange notification dot (`#F97316`) in the top-right corner.
pub fn create_badged_tray_icon(base_icon: HICON) -> HICON {
    const SIZE: i32 = 32;

    unsafe {
        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = SIZE;
        bmi.bmiHeader.biHeight = -SIZE;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;

        let mut bits: *mut c_void = null_mut();
        let hbm_color =
            CreateDIBSection(null_mut(), &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if hbm_color.is_null() || bits.is_null() {
            return null_mut();
        }

        let pixels = std::slice::from_raw_parts_mut(bits as *mut u32, (SIZE * SIZE) as usize);
        pixels.fill(0);

        let mem_dc = CreateCompatibleDC(null_mut());
        if !mem_dc.is_null() {
            let old = SelectObject(mem_dc, hbm_color);
            if !base_icon.is_null() {
                DrawIconEx(mem_dc, 0, 0, base_icon, SIZE, SIZE, 0, null_mut(), DI_NORMAL);
            }
            SelectObject(mem_dc, old);
            DeleteDC(mem_dc);
        }

        let cx = 24.5_f32;
        let cy = 7.5_f32;
        let r_inner = 5.3_f32;
        let r_outer = 7.0_f32;

        for y in 0..SIZE {
            for x in 0..SIZE {
                let dx = (x as f32 + 0.5) - cx;
                let dy = (y as f32 + 0.5) - cy;
                let dist = (dx * dx + dy * dy).sqrt();
                if dist <= r_inner {
                    pixels[(y * SIZE + x) as usize] = 0xFFF9_7316;
                } else if dist <= r_outer {
                    pixels[(y * SIZE + x) as usize] = 0xFF0F_172A;
                }
            }
        }

        let mask_bits = [0u8; ((SIZE * SIZE) / 8) as usize];
        let hbm_mask = CreateBitmap(SIZE, SIZE, 1, 1, mask_bits.as_ptr() as *const _);
        let icon_info = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };

        let hicon = CreateIconIndirect(&icon_info);
        DeleteObject(hbm_color);
        DeleteObject(hbm_mask);
        hicon
    }
}

/// Turns the system fade played when a window is shown or hidden on or off.
pub fn set_window_transitions(hwnd: HWND, enabled: bool) {
    let disabled = i32::from(!enabled);
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_TRANSITIONS_FORCEDISABLED as u32,
            &disabled as *const i32 as *const _,
            std::mem::size_of::<i32>() as u32,
        );
    }
}

/// Hides a window and only returns once it is really gone from the screen, so a screenshot taken
/// next never contains it. Transitions stay disabled until `set_window_transitions(hwnd, true)`.
pub fn hide_window_immediately(hwnd: HWND) {
    set_window_transitions(hwnd, false);
    unsafe {
        ShowWindow(hwnd, SW_HIDE);
        // The first flush may finish a frame composed before the hide; the second one cannot.
        DwmFlush();
        DwmFlush();
    }
}
