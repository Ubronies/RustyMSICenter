//! MSI Center и его Mystic Light держат ту же шину: пока они работают, наши цвета перебиваются.
//! Находим их службы и процессы и закрываем (не удаляем и не отключаем автозапуск).
use crate::winsys::wide;
use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::Services::*;
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess};

/// Части имён служб и процессов MSI Center / Dragon Center / Mystic Light (в нижнем регистре).
/// shortcut: список по памяти и OpenRGB-форумам; точные имена у друга покажет лог — дописать сюда.
const MARKS: [&str; 11] = [
    "msi.central", "msi central", "msi_central", "msi center", "msi_center", "msi.center",
    "mystic", "ledkeeper", "lightkeeper", "dragon center", "msi_case",
];

pub fn is_msi(name: &str) -> bool {
    let n = name.to_lowercase();
    MARKS.iter().any(|m| n.contains(m))
}

fn from_wide(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: строки от Windows с нулём на конце
    unsafe { String::from_utf16_lossy(std::slice::from_raw_parts(p, (0..).take_while(|&i| *p.add(i) != 0).count())) }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Service { name: String, display: String },
    Process { pid: u32, exe: String },
}

impl std::fmt::Display for Item {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Item::Service { name, display } => write!(f, "служба {name} ({display})"),
            Item::Process { pid, exe } => write!(f, "процесс {exe} (pid {pid})"),
        }
    }
}

fn running_services() -> Vec<Item> {
    let mut out = Vec::new();
    // SAFETY: буфер под ответ EnumServicesStatusExW, размер берём из первого вызова; хэндл закрываем
    unsafe {
        let scm = OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_ENUMERATE_SERVICE);
        if scm.is_null() {
            return out;
        }
        let (mut need, mut count, mut resume) = (0u32, 0u32, 0u32);
        EnumServicesStatusExW(scm, SC_ENUM_PROCESS_INFO, SERVICE_WIN32, SERVICE_ACTIVE, std::ptr::null_mut(), 0, &mut need, &mut count, &mut resume, std::ptr::null());
        let mut buf = vec![0u64; need as usize / 8 + 1]; // u64 — чтобы структуры были выровнены
        resume = 0;
        if EnumServicesStatusExW(scm, SC_ENUM_PROCESS_INFO, SERVICE_WIN32, SERVICE_ACTIVE, buf.as_mut_ptr().cast(), (buf.len() * 8) as u32, &mut need, &mut count, &mut resume, std::ptr::null()) != 0 {
            let list = std::slice::from_raw_parts(buf.as_ptr() as *const ENUM_SERVICE_STATUS_PROCESSW, count as usize);
            for s in list {
                let (name, display) = (from_wide(s.lpServiceName), from_wide(s.lpDisplayName));
                if is_msi(&name) || is_msi(&display) {
                    out.push(Item::Service { name, display });
                }
            }
        }
        CloseServiceHandle(scm);
    }
    out
}

fn running_processes() -> Vec<Item> {
    let mut out = Vec::new();
    // SAFETY: снимок процессов, структура своего размера, хэндл закрываем
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snap, &mut e) != 0;
        while ok {
            let exe = from_wide(e.szExeFile.as_ptr());
            if is_msi(&exe) {
                out.push(Item::Process { pid: e.th32ProcessID, exe });
            }
            ok = Process32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
    }
    out
}

/// Что сейчас работает из MSI: сначала службы (они перезапускают процессы), потом процессы.
pub fn find() -> Vec<Item> {
    let mut all = running_services();
    all.extend(running_processes());
    all
}

/// Закрыть всё найденное; в ответе — по строке на каждое (для лога).
pub fn close(items: &[Item]) -> Vec<String> {
    items.iter().map(|it| {
        let ok = match it {
            // SAFETY: хэндлы служб закрываем сами; SERVICE_STATUS — выходной буфер
            Item::Service { name, .. } => unsafe {
                let scm = OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT);
                let svc = if scm.is_null() { std::ptr::null_mut() } else { OpenServiceW(scm, wide(name).as_ptr(), SERVICE_STOP) };
                let mut st: SERVICE_STATUS = std::mem::zeroed();
                let r = !svc.is_null() && ControlService(svc, SERVICE_CONTROL_STOP, &mut st) != 0;
                if !svc.is_null() { CloseServiceHandle(svc); }
                if !scm.is_null() { CloseServiceHandle(scm); }
                r
            },
            // SAFETY: свой хэндл процесса, закрываем
            Item::Process { pid, .. } => unsafe {
                let h = OpenProcess(PROCESS_TERMINATE, 0, *pid);
                let r = !h.is_null() && TerminateProcess(h, 0) != 0;
                if !h.is_null() { CloseHandle(h); }
                r
            },
        };
        let why = if ok { String::new() } else { format!(": {}", std::io::Error::last_os_error()) };
        format!("{} — {}{why}", it, if ok { "закрыто" } else { "не закрылось" })
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::is_msi;

    #[test]
    fn recognizes_msi_names_only() {
        for n in ["MSI.CentralServer.exe", "Mystic_Light_Service", "MSI_Case_Service", "LEDKeeper2.exe", "MSI Center", "MSI_Central_Service"] {
            assert!(is_msi(n), "{n}");
        }
        for n in ["svchost.exe", "explorer.exe", "MsiExec.exe", "AudioSrv"] {
            assert!(!is_msi(n), "{n}");
        }
    }
}
