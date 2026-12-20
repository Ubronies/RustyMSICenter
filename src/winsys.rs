//! Мелкие обёртки над Windows: строки для WinAPI, рабочий стол, версия системы, сведения о плате.
use std::path::PathBuf;
use std::ptr::null_mut;
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows_sys::Win32::UI::Shell::{FOLDERID_Desktop, SHGetKnownFolderPath};

/// Строка для WinAPI: UTF-16 с нулём на конце.
pub fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }

/// Рабочий стол того, кто запустил программу (по UAC с правами того же пользователя — его же стол).
pub fn desktop() -> PathBuf {
    let mut p = null_mut();
    // SAFETY: p заполняет Shell, освобождаем CoTaskMemFree в любом случае (так велит MSDN)
    unsafe {
        let ok = SHGetKnownFolderPath(&FOLDERID_Desktop, 0, null_mut(), &mut p) == 0;
        let path = ok.then(|| {
            let len = (0..).take_while(|&i| *p.add(i) != 0).count();
            PathBuf::from(String::from_utf16_lossy(std::slice::from_raw_parts(p, len)))
        });
        CoTaskMemFree(p.cast());
        path.unwrap_or_else(|| PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join("Desktop"))
    }
}

/// Строка из HKLM; None — нет такого значения.
pub fn hklm_string(key: &str, name: &str) -> Option<String> {
    let (k, n) = (wide(key), wide(name));
    let mut buf = [0u16; 256];
    let mut size = (buf.len() * 2) as u32;
    // SAFETY: буфер на 256 UTF-16 символов, размер в байтах передан
    let r = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, k.as_ptr(), n.as_ptr(), RRF_RT_REG_SZ, null_mut(), buf.as_mut_ptr().cast(), &mut size) };
    (r == 0).then(|| String::from_utf16_lossy(&buf[..(size as usize / 2).saturating_sub(1)]).trim().to_string())
}

const BIOS: &str = r"HARDWARE\DESCRIPTION\System\BIOS";

/// «MSI X470 GAMING M7 AC (MS-7B77)» и т.п. — как плату видит Windows.
pub fn board() -> String {
    let get = |n| hklm_string(BIOS, n).unwrap_or_else(|| "?".into());
    format!("{} {}", get("BaseBoardManufacturer"), get("BaseBoardProduct"))
}

pub fn bios() -> String {
    let get = |n| hklm_string(BIOS, n).unwrap_or_else(|| "?".into());
    format!("{} от {}", get("BIOSVersion"), get("BIOSReleaseDate"))
}

/// Windows 10: сборка ниже 22000 (11-я так и осталась «10.0» в номере версии).
pub fn is_win10() -> bool {
    hklm_string(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "CurrentBuildNumber")
        .and_then(|b| b.parse::<u32>().ok())
        .is_some_and(|b| b < 22000)
}

pub fn windows_version() -> String {
    let get = |n| hklm_string(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", n).unwrap_or_default();
    format!("{} {} (сборка {})", get("ProductName"), get("DisplayVersion"), get("CurrentBuildNumber"))
}

/// Открыть ссылку или файл тем, чем Windows открывает их по умолчанию.
pub fn open(target: &str) {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let (verb, file) = (wide("open"), wide(target));
    // SAFETY: строки с NUL живут до конца вызова
    unsafe { ShellExecuteW(null_mut(), verb.as_ptr(), file.as_ptr(), std::ptr::null(), std::ptr::null(), 1) };
}

/// Перезапустить себя с правами администратора (окно UAC); false — отказались или не вышло.
pub fn relaunch_elevated() -> bool {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let exe = std::env::current_exe().unwrap_or_default();
    let args: Vec<String> = std::env::args().skip(1).map(|a| format!("\"{a}\"")).collect();
    let (verb, file, params) = (wide("runas"), wide(&exe.to_string_lossy()), wide(&args.join(" ")));
    // SAFETY: строки с NUL живут до конца вызова; ответ > 32 — запустилось
    unsafe { ShellExecuteW(null_mut(), verb.as_ptr(), file.as_ptr(), params.as_ptr(), std::ptr::null(), 1) as isize > 32 }
}
