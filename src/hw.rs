//! Поиск железа и применение цвета: связывает шину, плату и планки, всё пишет в лог.
use crate::smbus::SmBus;
use crate::{ene, log, mystic, pawnio};

pub type Rgb = (u8, u8, u8);

/// Каналы окна по порядку: 11 обычных зон платы (mystic::ZONES), адресные разъёмы, память.
pub const CHANNELS: usize = 13;
const DIGITAL: usize = 11;
const RAM: usize = 12;

/// Светодиоды светят линейно, глаз видит иначе: 17% синего в «красном» давали розовый (20.12.2026).
/// Гамма 2.2 — как у экрана, тогда цвет на железе похож на цвет в окне.
fn gamma((r, g, b): Rgb) -> Rgb {
    let f = |v: u8| ((v as f32 / 255.0).powf(2.2) * 255.0).round() as u8;
    (f(r), f(g), f(b))
}

/// JRAINBOW у друга (20.12.2026): тёмно-красный 0x0C чистый, а яркий красный уходит в розовый, белый — в синий;
/// деление пополам (0.1.4) не помогло. Пока причина не найдена (см. «Снимок контроллера»), предел яркости
/// адресного канала выбирает пользователь в настройках: каждый цвет масштабируется в 0..limit.
fn digital((r, g, b): Rgb, limit: u8) -> Rgb {
    let f = |v: u8| (v as u16 * limit as u16 / 255) as u8;
    (f(r), f(g), f(b))
}

/// Белый на вентиляторах друга голубоватый (20.12.2026): синий у светодиодов ярче. `blue` — доля синего, %.
fn trim_blue((r, g, b): Rgb, blue: u8) -> Rgb { (r, g, (b as u16 * blue.min(100) as u16 / 100) as u8) }

fn hex((r, g, b): Rgb) -> String { format!("#{r:02X}{g:02X}{b:02X}") }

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

/// Применить цвета каналов; в ответе — короткий итог для окна (подробности в логе).
pub fn apply(found: &Found, colors: &[Rgb; CHANNELS], limit: u8, blue: u8, finish: mystic::Finish) -> Result<String, String> {
    let how = match finish {
        mystic::Finish::Commit(c) => format!("предел JRAINBOW {limit}, финал 0x8F={c:02X}"),
        mystic::Finish::AllLikeMsi => "разъёмы как MSI, плата по зонам".into(),
        mystic::Finish::OneColor => "всё одним цветом вентиляторов, как MSI".into(),
    };
    let how = format!("{how}, синий JRAINBOW {blue}%");
    log!("Применяю ({how}): {}", colors.iter().map(|&c| hex(c)).collect::<Vec<_>>().join(" "));
    if crate::demo() {
        std::thread::sleep(std::time::Duration::from_millis(800));
        return Ok("Демо: железо не трогал".into());
    }
    let hw: Vec<Rgb> = colors.iter().map(|&c| gamma(c)).collect();
    log!("  после гаммы: {}", hw.iter().map(|&c| hex(c)).collect::<Vec<_>>().join(" "));
    let zones: [Rgb; 11] = hw[..11].try_into().unwrap();
    // #FF1A2B без гаммы на вентиляторах — тёмно-розовый (0.1.11), поэтому гамма и в «Новом»
    let fans = trim_blue(hw[DIGITAL], blue);
    log!("  вентиляторам: {}", hex(fans));
    let mut done = Vec::new();
    let mut errors = Vec::new();
    match found.board_port {
        Some(port) => match SmBus::new(port).and_then(|bus| match finish {
            mystic::Finish::Commit(c) => mystic::set_static(&bus, &zones, digital(fans, limit), c),
            mystic::Finish::AllLikeMsi => mystic::set_all_like_msi(&bus, &zones, fans),
            mystic::Finish::OneColor => mystic::set_one_color(&bus, fans),
        }) {
            Ok(()) => { log!("  плата: готово"); done.push("плата"); }
            Err(e) => { log!("  плата: {e}"); errors.push(format!("плата: {e}")); }
        },
        None => errors.push("плата: контроллер не найден".into()),
    }
    match ram(hw[RAM]) {
        Ok(n) => { log!("  память: готово, планок {n}"); done.push("память"); }
        Err(e) => { log!("  память: {e}"); errors.push(format!("память: {e}")); }
    }
    if errors.is_empty() { Ok(format!("Готово: {}", done.join(" и "))) } else { Err(errors.join("; ")) }
}

/// Записать в лог регистры контроллера платы (только чтение).
pub fn snapshot(found: &Found) {
    log!("---- Снимок контроллера платы 0x29");
    if crate::demo() {
        log!("  ДЕМО: железо не трогаю");
        return;
    }
    let Some(port) = found.board_port else {
        log!("  контроллер платы не найден");
        return;
    };
    match SmBus::new(port).and_then(|bus| mystic::dump(&bus)) {
        Ok(rows) => rows.iter().for_each(|r| log!("  {r}")),
        Err(e) => log!("  {e}"),
    }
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

#[cfg(test)]
mod tests {
    use super::gamma;

    #[test]
    fn gamma_keeps_ends_and_darkens_tints() {
        assert_eq!(gamma((255, 0, 0)), (255, 0, 0));
        // «красный» #FF1A2B: примеси зелёного и синего почти исчезают — не розовый
        let (r, g, b) = gamma((0xFF, 0x1A, 0x2B));
        assert_eq!(r, 255);
        assert!(g <= 2 && b <= 6, "{g} {b}");
    }

    #[test]
    fn trim_blue_scales_only_blue() {
        assert_eq!(super::trim_blue((255, 255, 255), 80), (255, 255, 204));
        assert_eq!(super::trim_blue((10, 20, 200), 100), (10, 20, 200));
        assert_eq!(super::trim_blue((10, 20, 200), 150), (10, 20, 200), "больше 100% не усиливаем");
    }

    #[test]
    fn digital_scales_to_limit() {
        assert_eq!(super::digital((255, 128, 0), 255), (255, 128, 0));
        assert_eq!(super::digital((255, 128, 0), 100), (100, 50, 0));
    }
}
