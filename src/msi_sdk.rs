//! Опрос официального Mystic Light SDK от MSI — ТОЛЬКО ЧТЕНИЕ, в лог.
//! SDK говорит со службами MSI Center, поэтому работает, только пока они запущены (и с правами админа).
//! Нужен, чтобы узнать, как MSI видит адресные разъёмы: сколько светодиодов, какие стили и яркость.
//! DLL с MSI Center не ставится: берём из официального архива MSI (скачиваем по кнопке, ~1 МБ).
use crate::log;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{SysAllocString, SysFreeString, SysStringLen};
use windows_sys::Win32::System::Com::SAFEARRAY;
use windows_sys::Win32::System::Ole::{SafeArrayDestroy, SafeArrayGetElement, SafeArrayGetLBound, SafeArrayGetUBound};
use windows_sys::core::BSTR;

const ZIP_URL: &str = "https://download.msi.com/uti_exe/Mystic_light_SDK.zip";
const DLL: &str = "MysticLight_SDK_x64.dll";
/// `--sdk-paint RRGGBB`: дочерний процесс, который красит JRAINBOW через SDK и выходит.
pub const PAINT_ARG: &str = "--sdk-paint";
/// Запись через SDK у новых MSI Center висит (SimHub-MsiMysticLight: -2 через ~7.5 с на вызов, бывает дольше).
const CHILD_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(45);

fn sdk_dir() -> PathBuf { PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join(r"RustyMSICenter\sdk") }

/// Файл с именем `name` (без учёта регистра) в `dir` и ниже, не глубже `depth`.
fn find_file(dir: &Path, name: &str, depth: u32) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut dirs = Vec::new();
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            dirs.push(p);
        } else if p.file_name().is_some_and(|f| f.to_string_lossy().eq_ignore_ascii_case(name)) {
            return Some(p);
        }
    }
    if depth == 0 { return None; }
    dirs.iter().find_map(|d| find_file(d, name, depth - 1))
}

/// DLL уже есть (своя папка, папки MSI) — путь к ней; иначе скачать архив MSI и распаковать.
fn dll_path() -> Result<PathBuf, String> {
    let pf = |v: &str| PathBuf::from(std::env::var_os(v).unwrap_or_default()).join("MSI");
    for dir in [sdk_dir(), pf("ProgramFiles"), pf("ProgramFiles(x86)")] {
        if let Some(p) = find_file(&dir, DLL, 6) {
            return Ok(p);
        }
    }
    log!("  {DLL} нет на диске — скачиваю официальный архив MSI: {ZIP_URL}");
    let zip = crate::update::https_get(ZIP_URL, |_, _| {})?;
    std::fs::create_dir_all(sdk_dir()).map_err(|e| e.to_string())?;
    let zip_path = sdk_dir().join("Mystic_light_SDK.zip");
    std::fs::write(&zip_path, &zip).map_err(|e| e.to_string())?;
    let q = |p: &Path| format!("'{}'", p.display().to_string().replace('\'', "''"));
    let script = format!("Expand-Archive -LiteralPath {} -DestinationPath {} -Force", q(&zip_path), q(&sdk_dir()));
    let out = std::process::Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output().map_err(|e| format!("PowerShell не запустился: {e}"))?;
    if !out.status.success() {
        return Err(format!("архив не распаковался: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    find_file(&sdk_dir(), DLL, 6).ok_or_else(|| format!("в архиве MSI нет {DLL}"))
}

fn status(code: i32) -> &'static str {
    match code {
        0 => "OK",
        -1 => "ошибка",
        -2 => "таймаут (службы MSI Center не запущены или нет прав админа)",
        -3 => "не поддерживается на этой системе",
        -4 => "SDK не инициализирован",
        -101 => "неверный аргумент",
        -102 => "устройство не найдено",
        -103 => "не поддерживается этим светодиодом",
        _ => "неизвестный код",
    }
}

/// BSTR -> String; освобождает строку.
unsafe fn take(b: BSTR) -> String {
    if b.is_null() { return String::new(); }
    // SAFETY: BSTR от SDK, длина — из SysStringLen
    let s = unsafe { String::from_utf16_lossy(std::slice::from_raw_parts(b, SysStringLen(b) as usize)) };
    unsafe { SysFreeString(b) };
    s
}

/// SAFEARRAY из BSTR -> строки; уничтожает массив.
unsafe fn strings(sa: *mut SAFEARRAY) -> Vec<String> {
    if sa.is_null() { return Vec::new(); }
    let (mut lo, mut hi) = (0i32, -1i32);
    // SAFETY: одномерный массив BSTR; GetElement отдаёт копию строки, её освобождает take
    unsafe {
        SafeArrayGetLBound(sa, 1, &mut lo);
        SafeArrayGetUBound(sa, 1, &mut hi);
        let v = (lo..=hi).map(|i| {
            let mut b: BSTR = std::ptr::null_mut();
            SafeArrayGetElement(sa, &i, (&mut b as *mut BSTR).cast());
            take(b)
        }).collect();
        SafeArrayDestroy(sa);
        v
    }
}

/// Заголовок в лог, затем DLL SDK (скачать, если нет). В демо — None: SDK не трогаем.
fn load(title: &str) -> Option<libloading::Library> {
    log!("---- {title}");
    if crate::demo() {
        log!("  ДЕМО: SDK не трогаю");
        return None;
    }
    let path = dll_path().map_err(|e| log!("  SDK не найден: {e}")).ok()?;
    log!("  DLL: {}", path.display());
    // SAFETY: официальная DLL MSI
    unsafe { libloading::Library::new(&path) }.map_err(|e| log!("  DLL не загрузилась: {e}")).ok()
}

type Str = *mut BSTR;

/// Функция из DLL по имени или выход из вызывающей функции с записью в лог.
macro_rules! f {
    ($lib:ident, $name:literal, $t:ty) => {
        match $lib.get::<$t>($name) {
            Ok(s) => *s,
            Err(e) => return log!("  нет функции {}: {e}", String::from_utf8_lossy($name)),
        }
    };
}

/// Записать в лог всё, что SDK знает про устройства и светодиоды. Ничего не меняет.
pub fn query() {
    let Some(lib) = load("Опрос MSI Mystic Light SDK (только чтение)") else { return };
    // SAFETY: официальная DLL MSI; сигнатуры — из MysticLight_SDK.h (SimoDax/MSI-mystic-light-tool)
    unsafe {
        let init = f!(lib, b"MLAPI_Initialize", unsafe extern "C" fn() -> i32);
        let dev_info = f!(lib, b"MLAPI_GetDeviceInfo", unsafe extern "C" fn(*mut *mut SAFEARRAY, *mut *mut SAFEARRAY) -> i32);
        let dev_name = f!(lib, b"MLAPI_GetDeviceNameEx", unsafe extern "C" fn(BSTR, u32, Str) -> i32);
        let led_info = f!(lib, b"MLAPI_GetLedInfo", unsafe extern "C" fn(BSTR, u32, Str, *mut *mut SAFEARRAY) -> i32);
        let led_names = f!(lib, b"MLAPI_GetLedName", unsafe extern "C" fn(BSTR, *mut *mut SAFEARRAY) -> i32);
        let color = f!(lib, b"MLAPI_GetLedColor", unsafe extern "C" fn(BSTR, u32, *mut u32, *mut u32, *mut u32) -> i32);
        let style = f!(lib, b"MLAPI_GetLedStyle", unsafe extern "C" fn(BSTR, u32, Str) -> i32);
        let bright = f!(lib, b"MLAPI_GetLedBright", unsafe extern "C" fn(BSTR, u32, *mut u32) -> i32);
        let max_bright = f!(lib, b"MLAPI_GetLedMaxBright", unsafe extern "C" fn(BSTR, u32, *mut u32) -> i32);

        let Some((types, counts)) = devices(init, dev_info) else { return };
        for (i, t) in types.iter().enumerate() {
            let count_text = counts.get(i).cloned().unwrap_or_default();
            log!("  Устройство «{t}», светодиодов/зон: {count_text}");
            let bt = SysAllocString(crate::winsys::wide(t).as_ptr());
            let mut names = std::ptr::null_mut();
            if led_names(bt, &mut names) == 0 {
                log!("    имена: {}", strings(names).join(" | "));
            }
            // число может прийти странным (см. SimoDax#1) — больше 64 не перебираем
            let n = count_text.trim().parse::<u32>().unwrap_or(16).min(64);
            for idx in 0..n {
                let (mut name, mut styles): (BSTR, _) = (std::ptr::null_mut(), std::ptr::null_mut());
                let r = led_info(bt, idx, &mut name, &mut styles);
                if r != 0 {
                    log!("    [{idx}] GetLedInfo: {r} ({})", status(r));
                    continue;
                }
                let (name, styles) = (take(name), strings(styles));
                let mut dn: BSTR = std::ptr::null_mut();
                let dname = if dev_name(bt, idx, &mut dn) == 0 { take(dn) } else { String::new() };
                let (mut cr, mut cg, mut cb) = (0, 0, 0);
                let col = if color(bt, idx, &mut cr, &mut cg, &mut cb) == 0 { format!("#{cr:02X}{cg:02X}{cb:02X}") } else { "?".into() };
                let mut st: BSTR = std::ptr::null_mut();
                let cur = if style(bt, idx, &mut st) == 0 { take(st) } else { "?".into() };
                let (mut b, mut mb) = (0, 0);
                let br = if bright(bt, idx, &mut b) == 0 && max_bright(bt, idx, &mut mb) == 0 { format!("{b}/{mb}") } else { "?".into() };
                log!("    [{idx}] «{name}» ({dname}): стиль {cur}, цвет {col}, яркость {br}; стили: {}", styles.join(", "));
            }
            SysFreeString(bt);
        }
        // DLL не выгружаем: внутри у неё могут остаться потоки связи со службой
        std::mem::forget(lib);
    }
}

type InitFn = unsafe extern "C" fn() -> i32;
type DevInfoFn = unsafe extern "C" fn(*mut *mut SAFEARRAY, *mut *mut SAFEARRAY) -> i32;

/// Initialize + GetDeviceInfo: типы устройств и число светодиодов (строками), всё — в лог.
unsafe fn devices(init: InitFn, dev_info: DevInfoFn) -> Option<(Vec<String>, Vec<String>)> {
    // SAFETY: функции из DLL SDK, указатели на свои локальные переменные
    unsafe {
        let r = init();
        log!("  Initialize: {r} ({})", status(r));
        if r != 0 { return None; }
        let (mut types, mut counts) = (std::ptr::null_mut(), std::ptr::null_mut());
        let r = dev_info(&mut types, &mut counts);
        log!("  GetDeviceInfo: {r} ({})", status(r));
        if r != 0 { return None; }
        Some((strings(types), strings(counts)))
    }
}

/// Покрасить разъём JRAINBOW силами MSI: стиль NoAnimation + цвет как есть (без нашей гаммы —
/// MSI Center сам пишет #FF0000 и вентиляторы у друга при этом правильные, 20.12.2026).
/// Работает, только пока запущены службы MSI.
pub fn paint_jrainbow((r, g, b): (u8, u8, u8)) {
    let Some(lib) = load(&format!("JRAINBOW через MSI SDK: #{r:02X}{g:02X}{b:02X}")) else { return };
    // SAFETY: официальная DLL MSI; сигнатуры — из MysticLight_SDK.h (SimoDax/MSI-mystic-light-tool)
    unsafe {
        let init = f!(lib, b"MLAPI_Initialize", InitFn);
        let dev_info = f!(lib, b"MLAPI_GetDeviceInfo", DevInfoFn);
        let led_info = f!(lib, b"MLAPI_GetLedInfo", unsafe extern "C" fn(BSTR, u32, Str, *mut *mut SAFEARRAY) -> i32);
        let set_style = f!(lib, b"MLAPI_SetLedStyle", unsafe extern "C" fn(BSTR, u32, BSTR) -> i32);
        let set_color = f!(lib, b"MLAPI_SetLedColor", unsafe extern "C" fn(BSTR, u32, u32, u32, u32) -> i32);
        let color = f!(lib, b"MLAPI_GetLedColor", unsafe extern "C" fn(BSTR, u32, *mut u32, *mut u32, *mut u32) -> i32);
        let get_style = f!(lib, b"MLAPI_GetLedStyle", unsafe extern "C" fn(BSTR, u32, Str) -> i32);
        let Some((types, counts)) = devices(init, dev_info) else { return };
        let mut done = false;
        for (i, t) in types.iter().enumerate() {
            let bt = SysAllocString(crate::winsys::wide(t).as_ptr());
            let n = counts.get(i).and_then(|c| c.trim().parse::<u32>().ok()).unwrap_or(16).min(64);
            for idx in 0..n {
                let (mut name, mut styles): (BSTR, _) = (std::ptr::null_mut(), std::ptr::null_mut());
                if led_info(bt, idx, &mut name, &mut styles) != 0 { continue; }
                let (name, _) = (take(name), strings(styles));
                if !name.to_ascii_uppercase().starts_with("JRAINBOW") { continue; }
                let mut st: BSTR = std::ptr::null_mut();
                let cur = if get_style(bt, idx, &mut st) == 0 { take(st) } else { "?".into() };
                log!("  [{idx}] «{name}»: сейчас стиль {cur}");
                // каждая запись идёт через службу MSI и может висеть — пишем в лог до вызова, чтобы видеть, где встало
                if !cur.eq_ignore_ascii_case("NoAnimation") {
                    log!("    SetLedStyle NoAnimation…");
                    let style = SysAllocString(crate::winsys::wide("NoAnimation").as_ptr());
                    let rs = set_style(bt, idx, style);
                    SysFreeString(style);
                    log!("    SetLedStyle: {rs} ({})", status(rs));
                }
                log!("    SetLedColor…");
                let rc = set_color(bt, idx, r.into(), g.into(), b.into());
                log!("    SetLedColor: {rc} ({})", status(rc));
                let (mut cr, mut cg, mut cb) = (0, 0, 0);
                let back = if color(bt, idx, &mut cr, &mut cg, &mut cb) == 0 { format!("#{cr:02X}{cg:02X}{cb:02X}") } else { "?".into() };
                log!("    теперь SDK видит {back}");
                done = true;
            }
            SysFreeString(bt);
        }
        if !done { log!("  разъём JRAINBOW в SDK не найден"); }
        // DLL не выгружаем: внутри у неё могут остаться потоки связи со службой
        std::mem::forget(lib);
    }
}

/// Красить JRAINBOW через SDK в дочернем процессе: если служба MSI не ответит, висит он, а не окно;
/// через CHILD_TIMEOUT его снимаем. Строки дочернего лога показываем в «Диагностике».
pub fn paint_in_child((r, g, b): (u8, u8, u8)) {
    if crate::demo() {
        return paint_jrainbow((r, g, b));
    }
    use std::io::BufRead;
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let exe = std::env::current_exe().unwrap_or_default();
    let mut child = match std::process::Command::new(exe).args([PAINT_ARG, &format!("{r:02X}{g:02X}{b:02X}")])
        .stdout(std::process::Stdio::piped()).creation_flags(CREATE_NO_WINDOW).spawn() {
        Ok(c) => c,
        Err(e) => return log!("SDK: дочерний процесс не запустился: {e}"),
    };
    if let Some(out) = child.stdout.take() {
        std::thread::spawn(move || std::io::BufReader::new(out).lines().map_while(Result::ok).for_each(crate::log::remember));
    }
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) if start.elapsed() < CHILD_TIMEOUT => std::thread::sleep(std::time::Duration::from_millis(200)),
            _ => break,
        }
    }
    let _ = child.kill();
    log!("  SDK не ответил за {} с — процесс снят. Служба MSI не принимает запись (видно по последней строке выше)", CHILD_TIMEOUT.as_secs());
}

/// Разбор `RRGGBB` для PAINT_ARG.
pub fn parse_rgb(s: &str) -> Option<(u8, u8, u8)> {
    let v = u32::from_str_radix(s.trim_start_matches('#'), 16).ok().filter(|_| s.trim_start_matches('#').len() == 6)?;
    Some(((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_dll_case_insensitive_in_subfolders() {
        let d = tempfile::tempdir().unwrap();
        let sub = d.path().join(r"SDK\x64");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("mysticlight_sdk_x64.DLL"), b"").unwrap();
        assert!(find_file(d.path(), DLL, 6).is_some());
        assert!(find_file(d.path(), DLL, 0).is_none(), "глубина ограничена");
    }

    #[test]
    fn parses_paint_arg() {
        assert_eq!(parse_rgb("FF1A2B"), Some((0xFF, 0x1A, 0x2B)));
        assert_eq!(parse_rgb("#00ff00"), Some((0, 0xFF, 0)));
        assert_eq!(parse_rgb("FFF"), None);
        assert_eq!(parse_rgb("GG0000"), None);
    }
}
