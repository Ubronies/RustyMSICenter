//! Подсветка G.Skill Trident Z RGB: контроллеры ENE (совместимы с Aura) на планках, шина SMBus.
//! Основа — из RustPilot (проверено на такой же памяти), перенумерация и сохранение — по OpenRGB
//! (ENESMBusController, GPL-2.0+; копии в notes/). Регистры адресуются указателем: задать, потом читать/писать.
use crate::smbus::Bus;

/// После холодного старта все планки сидят на 0x77; разводим их по свободным адресам (как OpenRGB).
const BOOT_ADDR: u8 = 0x77;
const FREE: [u8; 15] = [0x70, 0x71, 0x72, 0x73, 0x74, 0x75, 0x76, 0x4F, 0x66, 0x67, 0x39, 0x3A, 0x3B, 0x3C, 0x3D];
/// Где планки бывают: 0x70–0x77 и адреса, куда их переносят чужие программы (MSI Center, Aura).
/// Список — из OpenRGB. SPD-чипы живут на 0x50–0x57 — их не трогаем никогда.
pub const ADDRESSES: [u8; 16] = [0x70, 0x71, 0x72, 0x73, 0x74, 0x75, 0x76, 0x77, 0x4F, 0x66, 0x67, 0x39, 0x3A, 0x3B, 0x3C, 0x3D];
const V2_NAMES: [&str; 4] = ["AUDA0-E6K5-0101", "AUMA0-E6K5-0104", "AUMA0-E6K5-0105", "AUMA0-E6K5-0106"];

const REG_NAME: u16 = 0x1000;
const REG_CONFIG: u16 = 0x1C00;
const REG_COLORS_EFFECT: u16 = 0x8010;
const REG_COLORS_EFFECT_V2: u16 = 0x8160;
const REG_DIRECT: u16 = 0x8020;
const REG_MODE: u16 = 0x8021;
const REG_APPLY: u16 = 0x80A0;
const REG_SLOT: u16 = 0x80F8;
const REG_I2C_ADDR: u16 = 0x80F9;
const APPLY: u8 = 0x01;
/// записать текущий режим во флеш планки — переживёт выключение
const SAVE: u8 = 0xAA;
const MODE_STATIC: u8 = 1;

fn point(bus: &dyn Bus, addr: u8, reg: u16) -> Result<(), String> { bus.write_word(addr, 0x00, reg.swap_bytes()) }

fn read(bus: &dyn Bus, addr: u8, reg: u16) -> Result<u8, String> {
    let _hold = bus.hold()?;
    point(bus, addr, reg)?;
    bus.read_byte(addr, 0x81)
}

fn write(bus: &dyn Bus, addr: u8, reg: u16, value: u8) -> Result<(), String> {
    let _hold = bus.hold()?;
    point(bus, addr, reg)?;
    bus.write_byte(addr, 0x01, value)
}

fn write_block(bus: &dyn Bus, addr: u8, reg: u16, data: &[u8]) -> Result<(), String> {
    let _hold = bus.hold()?;
    point(bus, addr, reg)?;
    bus.write_block(addr, 0x03, data)
}

/// Отвечает ли кто-то: приём байта, а если нет — чтение регистра 0 (так проверяет OpenRGB).
pub fn present(bus: &dyn Bus, addr: u8) -> bool { bus.present(addr) || bus.read_byte(addr, 0x00).is_ok() }

/// Регистры 0xA0..0xAF как есть — для лога: у ENE там 00 01 02 … 0F.
pub fn mirror(bus: &dyn Bus, addr: u8) -> String {
    (0..16u8).map(|i| bus.read_byte(addr, 0xA0 + i).map_or("--".into(), |b| format!("{b:02X}"))).collect::<Vec<_>>().join(" ")
}

/// Чип ENE повторяет 0x00..0x0F в регистрах 0xA0..0xAF. Все 16 совпали — точно он (только чтение).
/// У друга на 0x70 совпало 13 из 16 (20.12.2026) — тогда дочитываем имя чипа: у ENE это ASCII вроде
/// «DIMM_LED-0102». Для этого пишем указатель — только чипу, который и так на 3/4 похож на ENE.
fn is_ene(bus: &dyn Bus, addr: u8) -> bool {
    if !present(bus, addr) {
        return false;
    }
    match (0..16u8).filter(|&i| bus.read_byte(addr, 0xA0 + i) == Ok(i)).count() {
        16 => true,
        12.. => {
            let r = info(bus, addr);
            crate::log!("    0x{addr:02X}: почти ENE, имя чипа: {r:?}");
            r.is_ok_and(|(name, _)| looks_like_name(&name))
        }
        _ => false,
    }
}

fn looks_like_name(name: &str) -> bool { name.len() >= 8 && name.bytes().all(|b| b.is_ascii_graphic()) }

pub fn find(bus: &dyn Bus) -> Vec<u8> { ADDRESSES.into_iter().filter(|&a| is_ene(bus, a)).collect() }

/// Развести планки с 0x77 по свободным адресам. Пишет только в 0x77; возвращает, что сделано.
pub fn remap(bus: &dyn Bus) -> Result<Vec<String>, String> {
    let mut done = Vec::new();
    let mut free = FREE.into_iter().filter(|&a| !present(bus, a));
    for slot in 0..8u8 {
        if !bus.present(BOOT_ADDR) {
            break;
        }
        let Some(to) = free.next() else { break };
        write(bus, BOOT_ADDR, REG_SLOT, slot)?;
        write(bus, BOOT_ADDR, REG_I2C_ADDR, to << 1)?;
        done.push(format!("слот {slot} → 0x{to:02X}"));
    }
    Ok(done)
}

/// (имя контроллера, число светодиодов)
pub fn info(bus: &dyn Bus, addr: u8) -> Result<(String, u8), String> {
    let mut name = Vec::new();
    for i in 0..16 {
        let c = read(bus, addr, REG_NAME + i)?;
        if c != 0 {
            name.push(c);
        }
    }
    let mut table = [0u8; 4];
    for (i, t) in table.iter_mut().enumerate() {
        *t = read(bus, addr, REG_CONFIG + i as u16)?;
    }
    Ok((String::from_utf8_lossy(&name).into_owned(), table[2].max(table[3])))
}

/// Статичный цвет на всю планку и сохранение во флеш.
/// shortcut: сохраняем при каждом «Применить» — флеш терпит тысячи записей; если начнём крутить цвет
/// живьём (эффекты из программы) — писать в прямой режим без SAVE.
pub fn set_static(bus: &dyn Bus, addr: u8, (r, g, b): (u8, u8, u8)) -> Result<(), String> {
    let (name, leds) = info(bus, addr)?;
    if leds == 0 || leds > 15 {
        return Err(format!("ENE 0x{addr:02X}: странное число светодиодов {leds} ({name}) — не пишу"));
    }
    let base = if V2_NAMES.contains(&name.as_str()) { REG_COLORS_EFFECT_V2 } else { REG_COLORS_EFFECT };
    let data: Vec<u8> = (0..leds).flat_map(|_| [r, b, g]).collect(); // ENE хочет порядок RBG
    write(bus, addr, REG_DIRECT, 0)?; // прямой режим выключить — иначе эффект не виден
    for (i, chunk) in data.chunks(15).enumerate() {
        write_block(bus, addr, base + (i * 15) as u16, chunk)?;
    }
    write(bus, addr, REG_MODE, MODE_STATIC)?;
    write(bus, addr, REG_APPLY, APPLY)?;
    write(bus, addr, REG_APPLY, SAVE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::smbus::fake::Fake;

    #[test]
    fn remap_moves_slots_off_0x77_to_free_addresses() {
        // 0x70 уже занят чем-то, планки — на 0x77
        let f = Fake { present: vec![0x70, 0x77], ..Default::default() };
        let done = remap(&f).unwrap();
        assert_eq!(done.len(), 8); // пока 0x77 отвечает, раздаём свободные адреса всем 8 слотам
        assert_eq!(done[0], "слот 0 → 0x71");
        let w = f.writes.borrow();
        // указатель на 0x80F8 (байты наоборот), номер слота, указатель на 0x80F9, адрес << 1
        assert_eq!(&w[..4], ["77:00=wF880", "77:01=00", "77:00=wF980", "77:01=E2"]);
        assert!(w.iter().all(|s| s.starts_with("77:")), "пишем только в 0x77");
    }

    #[test]
    fn names_tell_ene_from_noise() {
        assert!(looks_like_name("DIMM_LED-0102"));
        assert!(looks_like_name("AUDA0-E6K5-0101"));
        assert!(!looks_like_name("\u{1}\u{2}"));
        assert!(!looks_like_name(""));
    }

    #[test]
    fn nothing_on_0x77_means_no_writes() {
        let f = Fake { present: vec![0x70, 0x71], ..Default::default() };
        assert!(remap(&f).unwrap().is_empty());
        assert!(f.writes.borrow().is_empty());
    }
}
