//! Лог на рабочий стол запустившего: на ПК друга это единственный способ узнать, что увидело железо.
//! shortcut: файл на рабочем столе — только на время отладки; потом перенести в %APPDATA% или убрать.
use std::io::Write;
use std::sync::Mutex;

pub const FILE_NAME: &str = "RustyMSICenter-log.txt";

/// Последние строки — для страницы «Диагностика».
static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());
const KEEP: usize = 400;

pub fn path() -> std::path::PathBuf { crate::winsys::desktop().join(FILE_NAME) }

fn now() -> String {
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    // SAFETY: GetLocalTime только заполняет структуру
    let t = unsafe {
        let mut t = std::mem::zeroed();
        GetLocalTime(&mut t);
        t
    };
    format!("{:02}.{:02}.{} {:02}:{:02}:{:02}.{:03}", t.wDay, t.wMonth, t.wYear, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds)
}

pub fn write(msg: impl AsRef<str>) {
    let line = format!("{}  {}", now(), msg.as_ref());
    // файл открываем на каждую строку: лог не теряется, даже если программа упадёт сразу после
    // демо-режим не мусорит на рабочем столе разработчика
    if !crate::demo()
        && let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path()) {
        let _ = writeln!(f, "{line}");
    }
    let mut lines = LINES.lock().unwrap_or_else(|e| e.into_inner());
    lines.push(line);
    if lines.len() > KEEP {
        let extra = lines.len() - KEEP;
        lines.drain(..extra);
    }
}

/// Кнопка «Очистить лог»: пустой файл и пустое окно; первой строкой — что лог очищен.
pub fn clear() {
    if !crate::demo() {
        let _ = std::fs::write(path(), "");
    }
    LINES.lock().unwrap_or_else(|e| e.into_inner()).clear();
    write(format!("==== Лог очищен (v{})", env!("CARGO_PKG_VERSION")));
}

pub fn recent() -> String { LINES.lock().unwrap_or_else(|e| e.into_inner()).join("\n") }

/// Паника тоже в лог: иначе у друга окно просто исчезнет без следа.
pub fn catch_panics() {
    std::panic::set_hook(Box::new(|info| write(format!("ПАДЕНИЕ: {info}"))));
}

#[macro_export]
macro_rules! log {
    ($($t:tt)*) => { $crate::log::write(format!($($t)*)) };
}
