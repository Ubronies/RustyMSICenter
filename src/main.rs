#![windows_subsystem = "windows"]
//! Rusty MSI Center — Raywing Edition: подсветка MSI X470 Gaming M7 AC и G.Skill Trident Z RGB.
//! Всё железо — в фоновом потоке (обмен по шине идёт сотни миллисекунд), окно только показывает.

mod ene;
mod hw;
mod install;
mod inventory;
mod log;
mod msi_center;
mod msi_sdk;
mod mystic;
mod pawnio;
mod smbus;
mod update;
mod winsys;

use slint::{Color, ComponentHandle, Model, ModelRc, VecModel, Weak};
use std::sync::{Arc, Mutex};

slint::include_modules!();

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// `--demo`: посмотреть окно без прав админа и без железа (на своём ПК, при разработке).
static DEMO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn demo() -> bool { DEMO.load(std::sync::atomic::Ordering::Relaxed) }

/// Выполнить в потоке окна (из фонового потока).
fn ui(app: &Weak<App>, f: impl FnOnce(App) + Send + 'static) {
    let _ = app.upgrade_in_event_loop(f);
}

fn show_found(app: &Weak<App>, f: &hw::Found) {
    let f = f.clone();
    ui(app, move |a| {
        a.set_board_state(if f.board_port.is_some() { "ok" } else { "warn" }.into());
        a.set_board_text(f.board_text.into());
        a.set_ram_state(if !f.ram.is_empty() || f.ram_boot { "ok" } else { "warn" }.into());
        a.set_ram_text(f.ram_text.into());
        a.set_pawnio_missing(!pawnio::installed());
        a.set_busy(false);
        a.set_log_text(log::recent().into());
    });
}

fn show_msi(app: &Weak<App>) -> bool {
    let items = msi_center::find();
    for it in &items {
        log!("MSI: работает {it}");
    }
    let text = items.iter().map(|it| match it {
        msi_center::Item::Service { display, .. } => display.clone(),
        msi_center::Item::Process { exe, .. } => exe.clone(),
    }).collect::<Vec<_>>().join(", ");
    let any = !items.is_empty();
    ui(app, move |a| a.set_msi_found(text.into()));
    any
}

fn scan(app: Weak<App>, found: Arc<Mutex<hw::Found>>) {
    std::thread::spawn(move || {
        let f = hw::detect();
        *found.lock().unwrap() = f.clone();
        show_found(&app, &f);
    });
}

fn check_update(app: Weak<App>) {
    ui(&app, |a| a.set_update_check("Проверяю…".into()));
    std::thread::spawn(move || {
        let text = match update::latest() {
            Ok(Some(r)) if update::is_newer(&r.version, VERSION) => {
                log!("Обновление: есть v{}", r.version);
                let (v, t) = (r.version.clone(), format!("Есть версия {}", r.version));
                ui(&app, move |a| a.set_update_version(v.into()));
                t
            }
            Ok(_) => { log!("Обновление: версия свежая"); "Это последняя версия".into() }
            Err(e) => { log!("Обновление: не проверить ({e})"); format!("Не удалось проверить: {e}") }
        };
        ui(&app, move |a| a.set_update_check(text.into()));
    });
}

fn do_update(app: Weak<App>) {
    std::thread::spawn(move || {
        let say = |t: String| {
            let t2 = t.clone();
            ui(&app, move |a| a.set_update_progress(t2.into()));
            t
        };
        let result = (|| -> Result<(), String> {
            let r = update::latest()?.ok_or("релиза нет")?;
            let (url, digest) = (r.exe_url.ok_or("в релизе нет exe")?, r.digest.ok_or("у exe нет дайджеста")?);
            let mut last = 0;
            let bytes = update::https_get(&url, |got, total| {
                let pct = if total > 0 { got * 100 / total } else { 0 };
                if pct != last {
                    last = pct;
                    say(format!("Скачиваю… {pct}%"));
                }
            })?;
            update::verify(&bytes, &digest)?;
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            update::swap_in(&exe, &bytes)?;
            log!("Обновление: v{} установлено, перезапуск", r.version);
            std::process::Command::new(&exe).spawn().map_err(|e| e.to_string())?;
            Ok(())
        })();
        match result {
            Ok(()) => std::process::exit(0),
            Err(e) => {
                log!("Обновление: ошибка {e}");
                // пустая строка вернёт кнопку «Обновить»: пусть попробует ещё
                say(String::new());
                ui(&app, move |a| {
                    a.set_status(format!("Обновление не удалось: {e}").into());
                    a.set_status_bad(true);
                });
            }
        }
    });
}

fn hex(c: slint::Color) -> String { format!("#{:02X}{:02X}{:02X}", c.red(), c.green(), c.blue()) }

fn parse_hex(s: &str) -> Option<slint::Color> {
    let s = s.trim().trim_start_matches('#');
    if s.len() != 6 || !s.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    Some(slint::Color::from_rgb_u8((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

fn main() -> Result<(), slint::PlatformError> {
    log::catch_panics();
    DEMO.store(std::env::args().any(|a| a == "--demo"), std::sync::atomic::Ordering::Relaxed);
    // PawnIO и остановка служб MSI Center работают только с правами администратора
    if !demo() && !is_admin() {
        if !winsys::relaunch_elevated() {
            log!("Права администратора не дали (UAC) — программа закрыта");
        }
        return Ok(());
    }
    let has = |a: &str| std::env::args().any(|x| x == a);
    if has(install::UNINSTALL_ARG) {
        install::uninstall();
        return Ok(());
    }
    if has(install::APPLY_ARG) {
        apply_saved();
        return Ok(());
    }
    // скачанная копия ставит себя в %LOCALAPPDATA%\Programs и запускается оттуда
    if !demo() && install::take_over() {
        return Ok(());
    }
    let exe = std::env::current_exe().unwrap_or_default();
    update::cleanup(&exe);
    log!("==== Rusty MSI Center v{VERSION} запущен: {}", exe.display());
    log!("Windows: {}; админ: {}", winsys::windows_version(), is_admin());
    log!("Плата: {}; BIOS {}", winsys::board(), winsys::bios());
    log!("PawnIO: {}", if pawnio::installed() { "установлен" } else { "НЕ установлен" });

    let app = App::new()?;
    app.set_version(VERSION.into());
    app.set_win10(winsys::is_win10());
    app.set_log_path(log::path().display().to_string().into());
    app.set_pawnio_missing(!pawnio::installed());
    app.set_busy(true);

    app.on_to_hex(hex_shared);
    app.set_hex_text(hex_shared(app.get_current()));
    // каналы: сначала у всех текущий цвет окна
    app.set_digital_limit(load_limit().unwrap_or(255) as f32);
    app.set_digital_blue(load_blue() as f32);
    app.set_jrainbow_style(style_of(load_finish()));
    let saved = load_channels().unwrap_or_else(|| vec![app.get_current(); hw::CHANNELS]);
    let colors = std::rc::Rc::new(VecModel::from(saved));
    app.set_colors(ModelRc::from(colors.clone()));
    app.on_recolor(move |chan, c: Color| {
        match usize::try_from(chan) {
            Ok(i) => colors.set_row_data(i, c),
            Err(_) => (0..colors.row_count()).for_each(|i| colors.set_row_data(i, c)),
        }
    });
    app.on_parse_hex(|s| parse_hex(&s).unwrap_or(slint::Color::from_argb_u8(0, 0, 0, 0)));
    app.set_installed(install::is_installed());
    app.set_desktop_icon(install::has_desktop());
    app.set_autostart(install::has_autostart());
    {
        let w = app.as_weak();
        app.on_set_desktop(move |on| setup(&w, on, install::set_desktop, |a, v| a.set_desktop_icon(v)));
        let w = app.as_weak();
        app.on_set_autostart(move |on| setup(&w, on, install::set_autostart, |a, v| a.set_autostart(v)));
    }
    app.on_open_url(|u| winsys::open(&u));
    app.on_open_log(|| winsys::open(&log::path().display().to_string()));

    let found = Arc::new(Mutex::new(hw::Found::default()));

    {
        let (w, found) = (app.as_weak(), found.clone());
        app.on_rescan(move || {
            if let Some(a) = w.upgrade() {
                a.set_busy(true);
            }
            log!("---- Поиск заново");
            show_msi(&w);
            scan(w.clone(), found.clone());
        });
    }
    {
        let (w, found) = (app.as_weak(), found.clone());
        app.on_close_msi(move || {
            let (w, found) = (w.clone(), found.clone());
            if let Some(a) = w.upgrade() {
                a.set_busy(true);
            }
            std::thread::spawn(move || {
                let items = msi_center::find();
                for line in msi_center::close(&items) {
                    log!("MSI: {line}");
                }
                // службам нужно время остановиться и отпустить шину
                std::thread::sleep(std::time::Duration::from_secs(2));
                if show_msi(&w) {
                    log!("MSI: что-то ещё работает — возможно, перезапустилось само");
                }
                scan(w, found);
            });
        });
    }
    {
        let (w, found) = (app.as_weak(), found.clone());
        app.on_apply(move |colors| {
            let mut rgb = [(0, 0, 0); hw::CHANNELS];
            for (slot, c) in rgb.iter_mut().zip(colors.iter()) {
                *slot = (c.red(), c.green(), c.blue());
            }
            save_channels(&colors.iter().collect::<Vec<_>>());
            let (w, found) = (w.clone(), found.lock().unwrap().clone());
            let limit = w.upgrade().map_or(255, |a| a.get_digital_limit().round().clamp(1.0, 255.0) as u8);
            save_limit(limit);
            let blue = w.upgrade().map_or(DEFAULT_BLUE, |a| a.get_digital_blue().round().clamp(30.0, 100.0) as u8);
            save_blue(blue);
            let finish = finish_of(w.upgrade().map_or(0, |a| a.get_jrainbow_style()));
            save_finish(finish);
            if let Some(a) = w.upgrade() {
                a.set_busy(true);
                a.set_status("".into());
            }
            std::thread::spawn(move || {
                let r = hw::apply(&found, &rgb, limit, blue, finish);
                ui(&w, move |a| {
                    let bad = r.is_err();
                    a.set_status(match r { Ok(t) | Err(t) => t }.into());
                    a.set_status_bad(bad);
                    a.set_busy(false);
                    a.set_log_text(log::recent().into());
                });
            });
        });
    }
    {
        let w = app.as_weak();
        app.on_do_update(move || do_update(w.clone()));
    }
    {
        let w = app.as_weak();
        app.on_check_update(move || check_update(w.clone()));
    }
    {
        let (w, found) = (app.as_weak(), found.clone());
        app.on_snapshot(move || {
            let (w, found) = (w.clone(), found.lock().unwrap().clone());
            if let Some(a) = w.upgrade() {
                a.set_busy(true);
            }
            std::thread::spawn(move || {
                hw::snapshot(&found);
                ui(&w, |a| {
                    a.set_busy(false);
                    a.set_log_text(log::recent().into());
                });
            });
        });
    }

    {
        let w = app.as_weak();
        app.on_sdk_query(move || {
            let w = w.clone();
            if let Some(a) = w.upgrade() {
                a.set_busy(true);
            }
            std::thread::spawn(move || {
                msi_sdk::query();
                ui(&w, |a| {
                    a.set_busy(false);
                    a.set_log_text(log::recent().into());
                });
            });
        });
    }

    {
        let w = app.as_weak();
        app.on_clear_log(move || {
            log::clear();
            if let Some(a) = w.upgrade() {
                a.set_log_text(log::recent().into());
            }
        });
    }

    // старт: MSI Center, железо, обновления — всё в фоне, окно появляется сразу
    {
        let (w, found) = (app.as_weak(), found.clone());
        std::thread::spawn(move || {
            show_msi(&w);
            scan(w.clone(), found);
            // отчёт о системе — после поиска железа, чтобы не задерживать карточки
            if !demo() {
                inventory::log_all();
            }
            ui(&w, |a| a.set_log_text(log::recent().into()));
        });
    }
    check_update(app.as_weak());

    app.run()?;
    log!("==== Закрыт");
    Ok(())
}

/// Переключатель на странице настроек: действие в фоне (PowerShell и schtasks небыстрые),
/// переключатель встаёт по результату. В демо только двигаем переключатель.
fn setup(app: &Weak<App>, on: bool, act: fn(bool) -> Result<(), String>, show: fn(&App, bool)) {
    let w = app.clone();
    std::thread::spawn(move || {
        let r = if demo() { Ok(()) } else { act(on) };
        if let Err(e) = &r {
            log!("Настройки: не вышло ({e})");
        }
        ui(&w, move |a| {
            show(&a, if r.is_ok() { on } else { !on });
            a.set_setup_error(r.err().map(|e| format!("Не вышло: {e}")).unwrap_or_default().into());
        });
    });
}

/// `--apply` (автозапуск при входе): закрыть MSI Center, найти железо, поставить сохранённые цвета, выйти. Без окна.
fn apply_saved() {
    log!("==== Автозапуск v{VERSION}: ставлю сохранённые цвета");
    let Some(colors) = load_channels() else {
        log!("Сохранённых цветов нет: сначала «Применить» в окне");
        return;
    };
    let items = msi_center::find();
    if !items.is_empty() {
        for line in msi_center::close(&items) {
            log!("MSI: {line}");
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    let found = hw::detect();
    let mut rgb = [(0, 0, 0); hw::CHANNELS];
    for (slot, c) in rgb.iter_mut().zip(&colors) {
        *slot = (c.red(), c.green(), c.blue());
    }
    match hw::apply(&found, &rgb, load_limit().unwrap_or(255), load_blue(), load_finish()) {
        Ok(t) | Err(t) => log!("Автозапуск: {t}"),
    }
}

/// Настройки между запусками лежат в %APPDATA%\RustyMSICenter.
fn data_file(name: &str) -> Option<std::path::PathBuf> {
    Some(std::path::PathBuf::from(std::env::var_os("APPDATA")?).join("RustyMSICenter").join(name))
}

/// Цвета каналов: по строке «#RRGGBB» на канал.
fn channels_file() -> Option<std::path::PathBuf> { data_file("channels.txt") }

fn load_limit() -> Option<u8> { std::fs::read_to_string(data_file("jrainbow_limit.txt")?).ok()?.trim().parse().ok() }

fn save_limit(limit: u8) {
    if let Some(path) = data_file("jrainbow_limit.txt").filter(|_| !demo()) {
        let _ = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(path, limit.to_string()));
    }
}

/// Доля синего на вентиляторах, %: белый у друга голубоватый; 85 — догадка, подгоняет он сам.
const DEFAULT_BLUE: u8 = 85;

fn load_blue() -> u8 {
    data_file("jrainbow_blue.txt").and_then(|p| std::fs::read_to_string(p).ok()).and_then(|s| s.trim().parse().ok()).unwrap_or(DEFAULT_BLUE)
}

fn save_blue(blue: u8) {
    if let Some(path) = data_file("jrainbow_blue.txt").filter(|_| !demo()) {
        let _ = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(path, blue.to_string()));
    }
}

/// Варианты «Последняя команда разъёму» по порядку кнопок: старый порядок OpenRGB с 0x8F=FF, «Один цвет», «Новый».
/// В файле: 0 — «Новый», 2 — «Один цвет», иначе значение 0x8F (1 — бывший «Как OpenRGB», читаем как «Новый»).
const FINISHES: [mystic::Finish; 3] = [mystic::Finish::Commit(0xFF), mystic::Finish::OneColor, mystic::Finish::AllLikeMsi];

fn finish_of(style: i32) -> mystic::Finish { FINISHES[usize::try_from(style).unwrap_or(0).min(FINISHES.len() - 1)] }

fn style_of(f: mystic::Finish) -> i32 { FINISHES.iter().position(|&x| x == f).unwrap_or(0) as i32 }

fn load_finish() -> mystic::Finish {
    match data_file("jrainbow_commit.txt").and_then(|p| std::fs::read_to_string(p).ok()).and_then(|s| s.trim().parse::<u8>().ok()) {
        Some(2) => mystic::Finish::OneColor,
        Some(c) if c != 0 && c != 1 => mystic::Finish::Commit(c),
        // «Новый» — единственный, при котором вентиляторы горели на полную (20.12.2026)
        _ => mystic::Finish::AllLikeMsi,
    }
}

fn save_finish(f: mystic::Finish) {
    let v = match f { mystic::Finish::Commit(c) => c, mystic::Finish::AllLikeMsi => 0, mystic::Finish::OneColor => 2 };
    if let Some(path) = data_file("jrainbow_commit.txt").filter(|_| !demo()) {
        let _ = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(path, v.to_string()));
    }
}

/// Число строк не совпало (другая версия, другие каналы) — не берём, начнём с одного цвета.
fn load_channels() -> Option<Vec<slint::Color>> {
    let v: Vec<_> = std::fs::read_to_string(channels_file()?).ok()?.lines().map(parse_hex).collect::<Option<_>>()?;
    (v.len() == hw::CHANNELS).then_some(v)
}

fn save_channels(colors: &[slint::Color]) {
    if demo() {
        return;
    }
    let Some(path) = channels_file() else { return };
    let text: String = colors.iter().map(|&c| hex(c) + "\n").collect();
    if let Err(e) = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&path, text)) {
        log!("Не сохранил цвета каналов в {}: {e}", path.display());
    }
}

fn hex_shared(c: slint::Color) -> slint::SharedString { hex(c).into() }

fn is_admin() -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    // SAFETY: свой токен, структура своего размера, хэндл закрываем
    unsafe {
        let mut tok = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut tok) == 0 {
            return false;
        }
        let mut e = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut n = 0;
        let ok = GetTokenInformation(tok, TokenElevation, (&mut e as *mut TOKEN_ELEVATION).cast(), size_of::<TOKEN_ELEVATION>() as u32, &mut n) != 0;
        CloseHandle(tok);
        ok && e.TokenIsElevated != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trip() {
        let c = parse_hex(" #e0262F ").unwrap();
        assert_eq!(hex(c), "#E0262F");
        assert!(parse_hex("#12345").is_none());
        assert!(parse_hex("zzzzzz").is_none());
    }
}
