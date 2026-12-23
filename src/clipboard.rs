use crate::storage::ClipPayload;
use anyhow::{anyhow, Result};
use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::{CF_HDROP, CF_UNICODETEXT};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

/// Lee el contenido actual del portapapeles (texto Unicode o lista de archivos copiados).
pub fn read_current_clipboard() -> Result<Option<ClipPayload>> {
    unsafe {
        if OpenClipboard(HWND::default()).is_err() {
            return Ok(None);
        }

        let result = read_inside_open_clipboard();
        let _ = CloseClipboard();
        result
    }
}

unsafe fn read_inside_open_clipboard() -> Result<Option<ClipPayload>> {
    // 1. Priorizar lista de archivos (CF_HDROP) si el usuario copio archivos en el Explorador
    if IsClipboardFormatAvailable(CF_HDROP.0 as u32).is_ok() {
        if let Ok(handle) = GetClipboardData(CF_HDROP.0 as u32) {
            let hdrop = HDROP(handle.0);
            let count = DragQueryFileW(hdrop, 0xFFFFFFFF, None);
            let mut paths = Vec::with_capacity(count as usize);

            for i in 0..count {
                let len = DragQueryFileW(hdrop, i, None);
                if len > 0 {
                    let mut buf = vec![0u16; (len + 1) as usize];
                    DragQueryFileW(hdrop, i, Some(&mut buf));
                    let path = OsString::from_wide(&buf[..len as usize])
                        .to_string_lossy()
                        .into_owned();
                    paths.push(path);
                }
            }

            if !paths.is_empty() {
                return Ok(Some(ClipPayload::Files { paths }));
            }
        }
    }

    // 2. Texto Unicode (CF_UNICODETEXT)
    if IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).is_ok() {
        if let Ok(handle) = GetClipboardData(CF_UNICODETEXT.0 as u32) {
            let hglobal = HGLOBAL(handle.0);
            let ptr = GlobalLock(hglobal) as *const u16;
            if !ptr.is_null() {
                let mut len = 0usize;
                while *ptr.add(len) != 0 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(ptr, len);
                let text = OsString::from_wide(slice).to_string_lossy().into_owned();
                let _ = GlobalUnlock(hglobal);

                if !text.is_empty() {
                    return Ok(Some(ClipPayload::Text { content: text }));
                }
            }
        }
    }

    Ok(None)
}

/// Restaura un payload guardado de vuelta al portapapeles del sistema.
pub fn write_to_clipboard(payload: &ClipPayload) -> Result<()> {
    match payload {
        ClipPayload::Text { content } => write_unicode_text(content),
        ClipPayload::Files { paths } => write_file_drop(paths),
    }
}

fn write_unicode_text(text: &str) -> Result<()> {
    let wide: Vec<u16> = OsString::from(text)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let bytes = wide.len() * std::mem::size_of::<u16>();

    unsafe {
        let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes)?;
        let ptr = GlobalLock(hmem) as *mut u16;
        if ptr.is_null() {
            return Err(anyhow!("GlobalLock fallo al asignar memoria"));
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
        let _ = GlobalUnlock(hmem);

        OpenClipboard(HWND::default())?;
        let _ = EmptyClipboard();
        if SetClipboardData(CF_UNICODETEXT.0 as u32, HANDLE(hmem.0)).is_err() {
            let _ = CloseClipboard();
            return Err(anyhow!("SetClipboardData fallo para CF_UNICODETEXT"));
        }
        let _ = CloseClipboard();
    }

    Ok(())
}

fn write_file_drop(paths: &[String]) -> Result<()> {
    // Estructura DROPFILES (20 bytes) + lista UTF-16 doblemente terminada en NULL
    #[repr(C, packed)]
    struct DropFilesHeader {
        p_files: u32,
        pt_x: i32,
        pt_y: i32,
        f_nc: i32,
        f_wide: i32,
    }

    let mut wide_list: Vec<u16> = Vec::new();
    for p in paths {
        wide_list.extend(OsString::from(p).encode_wide());
        wide_list.push(0);
    }
    wide_list.push(0);

    let header_size = std::mem::size_of::<DropFilesHeader>();
    let total_bytes = header_size + wide_list.len() * std::mem::size_of::<u16>();

    unsafe {
        let hmem = GlobalAlloc(GMEM_MOVEABLE, total_bytes)?;
        let base_ptr = GlobalLock(hmem) as *mut u8;
        if base_ptr.is_null() {
            return Err(anyhow!("GlobalLock fallo en CF_HDROP"));
        }

        let header = DropFilesHeader {
            p_files: header_size as u32,
            pt_x: 0,
            pt_y: 0,
            f_nc: 0,
            f_wide: 1,
        };
        std::ptr::write_unaligned(base_ptr as *mut DropFilesHeader, header);
        std::ptr::copy_nonoverlapping(
            wide_list.as_ptr(),
            base_ptr.add(header_size) as *mut u16,
            wide_list.len(),
        );
        let _ = GlobalUnlock(hmem);

        OpenClipboard(HWND::default())?;
        let _ = EmptyClipboard();
        if SetClipboardData(CF_HDROP.0 as u32, HANDLE(hmem.0)).is_err() {
            let _ = CloseClipboard();
            return Err(anyhow!("SetClipboardData fallo para CF_HDROP"));
        }
        let _ = CloseClipboard();
    }

    Ok(())
}
