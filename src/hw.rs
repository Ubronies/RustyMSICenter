//! Поиск железа и применение цвета: связывает шину, плату и планки, всё пишет в лог.
use crate::smbus::SmBus;
use crate::{ene, log, mystic, pawnio};

pub type Rgb = (u8, u8, u8);

#[derive(Clone, Copy, PartialEq)]
pub enum Target {
    All,
    Board,
    Ram,
}

/// Что нашли; строки — для карточек в окне.
#[derive(Default, Clone)]
pub struct Found {
    /// порт SMBus, на котором ответил контроллер платы, если он «наш»
    pub board_port: Option<u64>,
    pub board_text: String,
    pub ram: Vec<u8>,
    /// планки ещё на 0x77 (холодный старт) — разведём при первом применении
    pub ram_boot: bool,
    pub ram_text: String,
}

pub fn detect() -> Found {
    let mut f = Found::default();
    if crate::demo() {
        std::thread::sleep(std::time::Duration::from_millis(600));
        log!("ДЕМО: железо не трогаю");
        return Found { board_port: Some(0), board_text: "Контроллер Mystic Light, id 0x77 (демо)".into(), ram: vec![0x70, 0x71, 0x72, 0x73], ram_boot: false, ram_text: "Планок с подсветкой: 4 (демо)".into() };
    }
    if !pawnio::installed() {
        log!("PawnIO не установлен ({}) — шина недоступна", pawnio::DLL);
        f.board_text = "Нужен драйвер PawnIO".into();
        f.ram_text = f.board_text.clone();
        return f;
    }
    for port in [0u64, 1] {
        let bus = match SmBus::new(port) {
            Ok(b) => b,
            Err(e) => {
                log!("SMBus порт {port}: {e}");
                continue;
            }
        };
        log!("SMBus порт {port}: открыт");
        match mystic::probe(&bus) {
            Ok(p) => {
                log!("  0x29 (Mystic Light): id платы 0x{:02X}, подпись 0x{:02X}, поддержка: {}", p.board_id, p.signature, p.supported());
                if p.supported() && f.board_port.is_none() {
                    f.board_port = Some(port);
                    f.board_text = format!("Контроллер Mystic Light, id 0x{:02X}", p.board_id);
                } else if f.board_port.is_none() {
                    f.board_text = format!("Незнакомый контроллер (id 0x{:02X}) — только смотрю", p.board_id);
                }
            }
            Err(e) => log!("  0x29: не отвечает ({e})"),
        }
        // всю шину не сканируем: чтение незнакомых чипов (тактовый генератор, VRM) бывает небезопасно;
        // только адреса, где бывают планки (список OpenRGB)
        let present: Vec<u8> = ene::ADDRESSES.into_iter().filter(|&a| ene::present(&bus, a)).collect();
        log!("  адреса планок: отвечают {}", if present.is_empty() { "никто".into() } else { present.iter().map(|a| format!("0x{a:02X}")).collect::<Vec<_>>().join(" ") });
        for &a in &present {
            log!("    0x{a:02X}: регистры A0–AF = {}", ene::mirror(&bus, a));
        }
        if port == 0 {
            f.ram = ene::find(&bus);
            for &a in &f.ram {
                match ene::info(&bus, a) {
                    Ok((name, leds)) => log!("  ENE 0x{a:02X}: «{name}», светодиодов {leds}"),
                    Err(e) => log!("  ENE 0x{a:02X}: {e}"),
                }
            }
            f.ram_boot = !f.ram.iter().any(|&a| a != 0x77) && ene::present(&bus, 0x77);
        }
    }
    if f.board_text.is_empty() {
        f.board_text = "Контроллер платы не найден".into();
    }
    f.ram_text = match (f.ram.len(), f.ram_boot) {
        (_, true) => "Планки найдены, подготовлю при первом применении".into(),
        (0, _) => "Подсветка памяти не найдена".into(),
        (n, _) => format!("Планок с подсветкой: {n}"),
    };
    log!("Итог: плата — {}; память — {}", f.board_text, f.ram_text);
    f
}

/// Применить цвет; в ответе — короткий итог для окна (подробности в логе).
pub fn apply(found: &Found, target: Target, rgb: Rgb) -> Result<String, String> {
    let hex = format!("#{:02X}{:02X}{:02X}", rgb.0, rgb.1, rgb.2);
    log!("Применяю {hex}: {}", match target { Target::All => "всё", Target::Board => "плата", Target::Ram => "память" });
    if crate::demo() {
        std::thread::sleep(std::time::Duration::from_millis(800));
        return Ok(format!("{hex} — демо, железо не трогал"));
    }
    let mut done = Vec::new();
    let mut errors = Vec::new();
    if target != Target::Ram {
        match found.board_port {
            Some(port) => match SmBus::new(port).and_then(|bus| mystic::set_static(&bus, rgb)) {
                Ok(()) => { log!("  плата: готово"); done.push("плата"); }
                Err(e) => { log!("  плата: {e}"); errors.push(format!("плата: {e}")); }
            },
            None => errors.push("плата: контроллер не найден".into()),
        }
    }
    if target != Target::Board {
        match ram(rgb) {
            Ok(n) => { log!("  память: готово, планок {n}"); done.push("память"); }
            Err(e) => { log!("  память: {e}"); errors.push(format!("память: {e}")); }
        }
    }
    if errors.is_empty() { Ok(format!("{hex} — {}", done.join(" и "))) } else { Err(errors.join("; ")) }
}

fn ram(rgb: Rgb) -> Result<usize, String> {
    let bus = SmBus::new(0)?;
    let mut found = ene::find(&bus);
    if !found.iter().any(|&a| a != 0x77) && ene::present(&bus, 0x77) {
        for line in ene::remap(&bus)? {
            log!("  перенумерация планок: {line}");
        }
        found = ene::find(&bus);
    }
    if found.is_empty() {
        return Err("планки с подсветкой не найдены".into());
    }
    for &a in &found {
        ene::set_static(&bus, a, rgb)?;
    }
    Ok(found.len())
}
