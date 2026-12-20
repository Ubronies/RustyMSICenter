//! Установка без установщика (схема RustyRAM из rusty-kit): exe копируется в %LOCALAPPDATA%\Programs\RustyMSICenter,
//! ярлыки — в «Пуск → Rusty Inc» (там же «Удалить …»), по желанию — на рабочий стол; запись в «Параметры → Приложения».
//! Автозапуск — задача планировщика при входе с наивысшими правами: программе нужен админ, а окно UAC
//! при каждом входе было бы мучением. Задача запускает `--apply`: поставить сохранённые цвета и выйти.
use crate::winsys::{self, wide};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_DWORD, REG_SZ, RRF_RT_REG_SZ, RegDeleteTreeW, RegGetValueW, RegSetKeyValueW};
use windows_sys::Win32::UI::WindowsAndMessaging::{IDYES, MB_ICONINFORMATION, MB_ICONQUESTION, MB_OK, MB_YESNO, MessageBoxW};

pub const UNINSTALL_ARG: &str = "--uninstall";
pub const APPLY_ARG: &str = "--apply";
const NAME: &str = "Rusty MSI Center";
const TASK: &str = "Rusty MSI Center — цвета при входе";
const NO_WINDOW: u32 = 0x0800_0000;
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\RustyMSICenter";

fn env_dir(var: &str) -> PathBuf { PathBuf::from(std::env::var_os(var).unwrap_or_default()) }
pub fn install_dir() -> PathBuf { env_dir("LOCALAPPDATA").join(r"Programs\RustyMSICenter") }
pub fn installed_exe() -> PathBuf { install_dir().join("RustyMSICenter.exe") }
fn rusty_inc() -> PathBuf { env_dir("APPDATA").join(r"Microsoft\Windows\Start Menu\Programs\Rusty Inc") }
fn start_lnk() -> PathBuf { rusty_inc().join(format!("{NAME}.lnk")) }
fn uninstall_lnk() -> PathBuf { rusty_inc().join(format!("Удалить {NAME}.lnk")) }
fn desktop_lnk() -> PathBuf { winsys::desktop().join(format!("{NAME}.lnk")) }

fn same(a: &Path, b: &Path) -> bool { a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy()) }
pub fn is_installed() -> bool { std::env::current_exe().is_ok_and(|e| same(&e, &installed_exe())) }
fn is_dev_build() -> bool { std::env::current_exe().is_ok_and(|e| e.to_string_lossy().to_lowercase().contains(r"\target\")) }

/// PowerShell-строка в одинарных кавычках.
fn ps_quote(s: &str) -> String { format!("'{}'", s.replace('\'', "''")) }

fn shortcut(lnk: &Path, target: &Path, args: &str, desc: &str) -> Result<(), String> {
    let script = format!(
        "$s = (New-Object -ComObject WScript.Shell).CreateShortcut({}); $s.TargetPath = {}; $s.Arguments = {}; \
         $s.WorkingDirectory = {}; $s.IconLocation = {}; $s.Description = {}; $s.Save()",
        ps_quote(&lnk.to_string_lossy()), ps_quote(&target.to_string_lossy()), ps_quote(args),
        ps_quote(&target.parent().unwrap_or(Path::new(".")).to_string_lossy()),
        ps_quote(&format!("{},0", target.display())), ps_quote(desc),
    );
    let out = Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(NO_WINDOW).output().map_err(|e| format!("PowerShell не запустился: {e}"))?;
    if !out.status.success() { return Err(format!("ярлык не создался: {}", String::from_utf8_lossy(&out.stderr).trim())); }
    Ok(())
}

fn reg_sz(name: &str, val: &str) {
    let (k, n, v) = (wide(UNINSTALL_KEY), wide(name), wide(val));
    // SAFETY: строки с NUL живут до конца вызова, размер — в байтах вместе с NUL
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, k.as_ptr(), n.as_ptr(), REG_SZ, v.as_ptr().cast(), (v.len() * 2) as u32) };
}

fn reg_dword(name: &str, val: u32) {
    let (k, n) = (wide(UNINSTALL_KEY), wide(name));
    // SAFETY: DWORD по указателю, 4 байта
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, k.as_ptr(), n.as_ptr(), REG_DWORD, (&val as *const u32).cast(), 4) };
}

/// Версия установленной копии из «Параметров → Приложения».
fn registered_version() -> Option<String> {
    let (k, n) = (wide(UNINSTALL_KEY), wide("DisplayVersion"));
    let mut buf = [0u16; 32];
    let mut len = (buf.len() * 2) as u32;
    // SAFETY: строки с NUL, буфер и его размер в байтах
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, k.as_ptr(), n.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), buf.as_mut_ptr().cast(), &mut len) };
    (r == 0).then(|| String::from_utf16_lossy(&buf[..(len as usize / 2).saturating_sub(1)]))
}

/// Запись для «Параметры → Приложения». Зовём и при каждом запуске установленной копии:
/// после автообновления там должна быть новая версия.
pub fn register() {
    let exe = installed_exe();
    reg_sz("DisplayName", "Rusty MSI Center Raywing Edition");
    reg_sz("DisplayVersion", env!("CARGO_PKG_VERSION"));
    reg_sz("Publisher", "Rusty Inc");
    reg_sz("DisplayIcon", &format!("{},0", exe.display()));
    reg_sz("InstallLocation", &install_dir().to_string_lossy());
    reg_sz("UninstallString", &format!("\"{}\" {UNINSTALL_ARG}", exe.display()));
    reg_sz("URLInfoAbout", env!("CARGO_PKG_REPOSITORY"));
    reg_dword("NoModify", 1);
    reg_dword("NoRepair", 1);
    reg_dword("EstimatedSize", std::fs::metadata(&exe).map(|m| (m.len() / 1024) as u32).unwrap_or(0));
}

#[derive(Debug, PartialEq)]
enum Start { Here, Install { first: bool }, RunInstalled }

/// Что делать при обычном запуске. `here` — запущены из папки установки, `dev` — из target\.
fn on_start(here: bool, dev: bool, installed: Option<&str>, ours: &str) -> Start {
    match installed {
        _ if here || dev => Start::Here,
        Some(v) if crate::update::is_newer(v, ours) => Start::RunInstalled,
        v => Start::Install { first: v.is_none() },
    }
}

/// Запущена копия не из папки установки (скачали): ставит себя (или обновляет установку) и запускает оттуда.
/// true — этой копии выйти. Не вышло — работаем отсюда, как раньше.
pub fn take_over() -> bool {
    let installed = if installed_exe().exists() { registered_version() } else { None };
    match on_start(is_installed(), is_dev_build(), installed.as_deref(), env!("CARGO_PKG_VERSION")) {
        Start::Here => {
            if is_installed() { register(); }
            false
        }
        Start::RunInstalled => Command::new(installed_exe()).spawn().is_ok(),
        Start::Install { first } => match install(first) {
            Ok(exe) => {
                crate::log!("Установлено в {}", exe.display());
                Command::new(exe).spawn().is_ok()
            }
            Err(e) => {
                crate::log!("Установка не удалась: {e}");
                message(&format!("Не удалось установить программу: {e}\n\nРаботаю отсюда."), MB_OK | MB_ICONINFORMATION);
                false
            }
        },
    }
}

/// Копия exe, ярлыки в «Пуск → Rusty Inc», запись для удаления; при первой установке — и ярлык на рабочем столе.
fn install(first: bool) -> Result<PathBuf, String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let target = installed_exe();
    std::fs::create_dir_all(install_dir()).map_err(|e| e.to_string())?;
    std::fs::copy(&me, &target).map_err(|e| format!("не скопировался exe (программа уже запущена?): {e}"))?;
    std::fs::create_dir_all(rusty_inc()).map_err(|e| e.to_string())?;
    // удаляем и создаём заново: перезапись того же .lnk «Пуск» может не заметить
    let _ = std::fs::remove_file(start_lnk());
    shortcut(&start_lnk(), &target, "", "Подсветка MSI и G.Skill")?;
    shortcut(&uninstall_lnk(), &target, UNINSTALL_ARG, &format!("Удалить {NAME}"))?;
    if first || has_desktop() { shortcut(&desktop_lnk(), &target, "", "Подсветка MSI и G.Skill")?; }
    register();
    Ok(target)
}

/// Exe, на который смотрят ярлыки и автозапуск: установленный, а без установки (сборка разработчика) — свой.
fn target_exe() -> PathBuf {
    if installed_exe().exists() { installed_exe() } else { std::env::current_exe().unwrap_or_default() }
}

pub fn has_desktop() -> bool { desktop_lnk().exists() }

pub fn set_desktop(on: bool) -> Result<(), String> {
    if on { shortcut(&desktop_lnk(), &target_exe(), "", "Подсветка MSI и G.Skill") } else { std::fs::remove_file(desktop_lnk()).map_err(|e| e.to_string()) }
}

fn esc(s: &str) -> String { s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;") }

/// Задача: при входе `user` через 20 с (службы MSI успеют стартовать — закроем их и поставим своё)
/// запустить `exe --apply` с наивысшими правами, без ограничений по питанию.
fn task_xml(exe: &str, user: &str) -> String {
    format!(r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Rusty MSI Center: поставить сохранённые цвета подсветки при входе</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{u}</UserId><Delay>PT20S</Delay></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{u}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT5M</ExecutionTimeLimit>
    <Priority>5</Priority>
  </Settings>
  <Actions Context="Author"><Exec><Command>{e}</Command><Arguments>{APPLY_ARG}</Arguments></Exec></Actions>
</Task>
"#, u = esc(user), e = esc(exe))
}

fn schtasks(args: &[&str]) -> Result<(), String> {
    let out = Command::new("schtasks").args(args).creation_flags(NO_WINDOW).output().map_err(|e| e.to_string())?;
    if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) }
}

pub fn has_autostart() -> bool { schtasks(&["/Query", "/TN", TASK]).is_ok() }

/// Включить/выключить автозапуск. Нужны права администратора (они у программы есть).
pub fn set_autostart(on: bool) -> Result<(), String> {
    if !on {
        return if has_autostart() { schtasks(&["/Delete", "/TN", TASK, "/F"]) } else { Ok(()) };
    }
    let user = format!("{}\\{}", std::env::var("USERDOMAIN").unwrap_or_default(), std::env::var("USERNAME").map_err(|e| e.to_string())?);
    let path = std::env::temp_dir().join("RustyMSICenter-task.xml");
    // schtasks ждёт XML в UTF-16 с BOM
    let bytes: Vec<u8> = [0xFF, 0xFE].into_iter().chain(task_xml(&target_exe().to_string_lossy(), &user).encode_utf16().flat_map(u16::to_le_bytes)).collect();
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    let r = schtasks(&["/Create", "/TN", TASK, "/XML", &path.to_string_lossy(), "/F"]);
    let _ = std::fs::remove_file(&path);
    r
}

fn message(text: &str, flags: u32) -> i32 {
    let (t, c) = (wide(text), wide(NAME));
    // SAFETY: строки с NUL, окна-владельца нет
    unsafe { MessageBoxW(std::ptr::null_mut(), t.as_ptr(), c.as_ptr(), flags) }
}

/// `--uninstall` (ярлык «Удалить» или «Параметры → Приложения»): автозапуск, ярлыки, запись, настройки, сама программа.
/// Драйвер PawnIO и MSI Center не трогаем: их ставили отдельно.
pub fn uninstall() {
    if message(&format!("Удалить {NAME}?\n\nЦвета, уже записанные в плату и память, останутся до следующей смены."), MB_YESNO | MB_ICONQUESTION) != IDYES { return; }
    let _ = set_autostart(false);
    for lnk in [start_lnk(), uninstall_lnk(), desktop_lnk()] { let _ = std::fs::remove_file(lnk); }
    let _ = std::fs::remove_dir(rusty_inc()); // только если там больше нет моих программ
    let k = wide(UNINSTALL_KEY);
    // SAFETY: строка с NUL
    unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, k.as_ptr()) };
    let _ = std::fs::remove_dir_all(env_dir("APPDATA").join("RustyMSICenter"));
    let dir = install_dir();
    if std::env::current_exe().is_ok_and(|e| e.starts_with(&dir)) {
        // свой exe, пока он запущен, не удалить: cmd подождёт ~2 с, пока мы выйдем
        let _ = Command::new("cmd").raw_arg(format!("/c ping -n 3 127.0.0.1 >nul & rmdir /s /q \"{}\"", dir.display()))
            .current_dir(std::env::temp_dir()).creation_flags(NO_WINDOW).spawn();
    } else {
        let _ = std::fs::remove_dir_all(&dir);
    }
    message(&format!("{NAME} удалён."), MB_OK | MB_ICONINFORMATION);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_decision() {
        assert_eq!(on_start(true, false, Some("0.1.0"), "0.1.0"), Start::Here);
        assert_eq!(on_start(false, true, None, "0.1.0"), Start::Here);
        assert_eq!(on_start(false, false, None, "0.1.0"), Start::Install { first: true });
        assert_eq!(on_start(false, false, Some("0.1.0"), "0.2.0"), Start::Install { first: false });
        // старая скачанная копия не откатывает установленную
        assert_eq!(on_start(false, false, Some("0.3.0"), "0.2.0"), Start::RunInstalled);
    }

    #[test]
    fn paths() {
        assert!(installed_exe().ends_with(r"Programs\RustyMSICenter\RustyMSICenter.exe"), "{}", installed_exe().display());
        assert!(start_lnk().ends_with(r"Start Menu\Programs\Rusty Inc\Rusty MSI Center.lnk"));
        assert!(uninstall_lnk().ends_with(r"Rusty Inc\Удалить Rusty MSI Center.lnk"));
        assert_eq!(ps_quote(r"C:\O'Neil\a.lnk"), r"'C:\O''Neil\a.lnk'");
    }

    #[test]
    fn task_runs_apply_at_logon_as_admin() {
        let x = task_xml(r"C:\R&D\RustyMSICenter.exe", r"PC\Друг");
        assert!(x.contains(r"<Command>C:\R&amp;D\RustyMSICenter.exe</Command>"), "{x}");
        assert!(x.contains("<LogonTrigger>") && x.contains(r"<UserId>PC\Друг</UserId><Delay>PT20S</Delay>"));
        assert!(x.contains("<RunLevel>HighestAvailable</RunLevel>") && x.contains("<Arguments>--apply</Arguments>"));
    }
}
