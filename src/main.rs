mod clipboard;
mod storage;

use anyhow::{anyhow, Result};
use clipboard::{read_current_clipboard, write_to_clipboard};
use std::env;
use std::sync::Mutex;
use windows::core::w;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::AddClipboardFormatListener;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, RegisterClassW,
    TranslateMessage, HWND_MESSAGE, MSG, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLIPBOARDUPDATE,
    WNDCLASSW,
};
use storage::ClipStore;

static STORE: Mutex<Option<ClipStore>> = Mutex::new(None);
const MAX_HISTORY: usize = 50;

fn main() -> Result<()> {
    let args: Vec<String> = env::args().collect();
    let cmd = args.get(1).map(|s| s.as_str()).unwrap_or("daemon");

    match cmd {
        "daemon" => run_listener_daemon(false),
        "boot" => run_listener_daemon(true),
        "restore" => {
            let store = ClipStore::load();
            if let Some(entry) = store.latest() {
                write_to_clipboard(&entry.payload)?;
                println!("{}", serde_json::to_string(entry)?);
            } else {
                println!("{{\"status\":\"empty\"}}");
            }
            Ok(())
        }
        "history" => {
            let store = ClipStore::load();
            println!("{}", serde_json::to_string_pretty(&store.entries)?);
            Ok(())
        }
        "autostart" => {
            let action = args.get(2).map(|s| s.as_str()).unwrap_or("status");
            autostart_cmd(action)
        }
        _ => {
            eprintln!("Uso de clip-persist:");
            eprintln!("  clip-persist daemon          -> Escucha cambios del portapapeles (0% CPU en reposo)");
            eprintln!("  clip-persist boot            -> Restaura el ultimo portapapeles al iniciar PC y queda escuchando");
            eprintln!("  clip-persist restore         -> Restaura inmediatamente el ultimo item guardado");
            eprintln!("  clip-persist history         -> Imprime el historial persistido en JSON");
            eprintln!("  clip-persist autostart on    -> Registra clip-persist boot en el inicio de Windows (HKCU Run)");
            eprintln!("  clip-persist autostart off   -> Quita el registro de inicio automatico");
            eprintln!("  clip-persist autostart       -> Estado actual del inicio automatico (JSON)");
            Ok(())
        }
    }
}

const RUN_KEY_PATH: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE_NAME: &str = "ClipPersist";

/// Toggle del inicio automatico: escribe/borra el valor `ClipPersist` en
/// HKCU\Software\Microsoft\Windows\CurrentVersion\Run con la ruta absoluta
/// del exe actual mas el subcomando `boot`.
fn autostart_cmd(action: &str) -> Result<()> {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, KEY_WOW64_64KEY, REG_OPEN_CREATE_OPTIONS,
        REG_SAM_FLAGS, REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegDeleteValueW,
        RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    };

    fn wide(s: &str) -> Vec<u16> {
        std::ffi::OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    unsafe {
        let key_wide = wide(RUN_KEY_PATH);
        let value_wide = wide(RUN_VALUE_NAME);
        let key_pcwstr = PCWSTR(key_wide.as_ptr());
        let value_pcwstr = PCWSTR(value_wide.as_ptr());

        if action == "on" || action == "off" {
            let mut hkey = HKEY::default();
            let rc = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                key_pcwstr,
                0,
                PCWSTR::null(),
                REG_OPEN_CREATE_OPTIONS(0),
                REG_SAM_FLAGS(KEY_WRITE.0 | KEY_WOW64_64KEY.0),
                None,
                &mut hkey,
                None,
            );
            if rc.0 != 0 {
                anyhow::bail!("RegCreateKeyExW fallo: codigo {}", rc.0);
            }

            if action == "on" {
                let exe = std::env::current_exe()?;
                let command = format!("\"{}\" boot", exe.display());
                let bytes: Vec<u8> = wide(&command)
                    .iter()
                    .flat_map(|&u| u.to_le_bytes())
                    .collect();
                let rc = RegSetValueExW(
                    hkey,
                    value_pcwstr,
                    0,
                    REG_VALUE_TYPE(1), // REG_SZ
                    Some(&bytes),
                );
                let _ = RegCloseKey(hkey);
                if rc.0 != 0 {
                    anyhow::bail!("RegSetValueExW fallo: codigo {}", rc.0);
                }
            } else {
                // Ignorar si el valor no existia
                let _ = RegDeleteValueW(hkey, value_pcwstr);
                let _ = RegCloseKey(hkey);
            }

            println!("{{\"status\":\"ok\",\"autostart\":\"{}\"}}", action);
            return Ok(());
        }

        // Estado: leer el valor si existe
        let mut hkey = HKEY::default();
        let open = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            key_pcwstr,
            0,
            REG_SAM_FLAGS(KEY_READ.0 | KEY_WOW64_64KEY.0),
            &mut hkey,
        );
        if open.0 != 0 {
            println!("{{\"enabled\":false,\"command\":null}}");
            return Ok(());
        }

        let mut buf = vec![0u8; 2048];
        let mut size = buf.len() as u32;
        let query = RegQueryValueExW(
            hkey,
            value_pcwstr,
            None,
            None,
            Some(buf.as_mut_ptr()),
            Some(&mut size),
        );
        let _ = RegCloseKey(hkey);

        if query.0 == 0 {
            let wide_buf: Vec<u16> = buf[..size as usize]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            let end = wide_buf.iter().position(|&u| u == 0).unwrap_or(wide_buf.len());
            let text: String = std::ffi::OsString::from_wide(&wide_buf[..end])
                .to_string_lossy()
                .into_owned();
            println!(
                "{{\"enabled\":true,\"command\":\"{}\"}}",
                text.replace('\\', "\\\\").replace('"', "\\\"")
            );
        } else {
            println!("{{\"enabled\":false,\"command\":null}}");
        }
        Ok(())
    }
}

fn run_listener_daemon(restore_on_start: bool) -> Result<()> {
    let store = ClipStore::load();

    if restore_on_start {
        if let Some(entry) = store.latest() {
            let _ = write_to_clipboard(&entry.payload);
        }
    }

    *STORE.lock().unwrap() = Some(store);

    unsafe {
        let hinstance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class_name = w!("ClipPersistMessageWindow");

        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance,
            lpszClassName: class_name,
            ..Default::default()
        };

        RegisterClassW(&wc);

        // Ventana invisible de solo mensajes (no aparece en barra de tareas ni Alt+Tab)
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class_name,
            w!("ClipPersist"),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            None,
            hinstance,
            None,
        )?;

        if hwnd.0.is_null() {
            return Err(anyhow!("No se pudo crear la ventana de mensajes"));
        }

        // Suscripcion nativa por eventos: cero polling, cero consumo de CPU en reposo
        AddClipboardFormatListener(hwnd)?;

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    Ok(())
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_CLIPBOARDUPDATE {
        if let Ok(Some(payload)) = read_current_clipboard() {
            if let Ok(mut guard) = STORE.lock() {
                if let Some(store) = guard.as_mut() {
                    let _ = store.push(payload, MAX_HISTORY);
                }
            }
        }
        return LRESULT(0);
    }

    DefWindowProcW(hwnd, msg, wparam, lparam)
}
