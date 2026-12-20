//! Подсветка платы MSI X470: контроллер Mystic Light на шине SMBus, адрес 0x29.
//! Протокол — из OpenRGB (MSIMysticLightSMBusController, MS-7B78 X470 Gaming Pro Carbon, GPL-2.0+),
//! M7 AC (MS-7B77) — его сестра. Копия исходника для сверки — notes/MSIMysticLightSMBusController.cpp.
use crate::smbus::Bus;
use std::time::Duration;

pub const ADDR: u8 = 0x29;
const REG_ZONE: [u8; 4] = [0x80, 0x81, 0x82, 0x83];
const REG_RED: u8 = 0x88;
const REG_GREEN: u8 = 0x89;
/// синий байт: на нём цвет и применяется
const CMD_COLOR: u8 = 0x8A;
const CMD_MODE: u8 = 0x9F;
const REG_BOARD_ID: u8 = 0xF1;
const REG_SIGNATURE: u8 = 0xF2;
const SIGNATURE: u8 = 0x0A;
const MODE_RESET: u8 = 0x00;
const MODE_STATIC: u8 = 0x02;
/// все обычные (не адресные) зоны: светодиоды платы, логотип, кожух I/O, разъём JRGB
const ANALOG_ZONES: u32 = 0x07FF;
/// Обычные зоны по отдельности, в порядке каналов окна. Маски — из раскладки Carbon в OpenRGB;
/// что они значат на M7 AC — по проверке у друга 20.12.2026: 0x0400 — верхняя полоса кожуха I/O,
/// 0x0020 — боковой светодиод, биты 0x0380 вместе — нижний кожух I/O и два нижних светодиода справа
/// (разбиты по одному, чтобы понять, какой что). 0x0040 и 0x0001 (JRGB) — пока без видимого эффекта.
pub const ZONES: [u32; 11] = [0x0400, 0x0002, 0x0004, 0x0008, 0x0010, 0x0020, 0x0040, 0x0001, 0x0080, 0x0100, 0x0200];
/// адресные разъёмы JRAINBOW/JCORSAIR: у них свой движок эффектов
const DIGITAL_ZONES: u32 = 0xFFFF_F800;
const CMD_DIGITAL_ENABLE: u8 = 0x9D;
const CMD_DIGITAL_STATIC: u8 = 0x8F;
const DELAY: Duration = Duration::from_millis(30);

/// Номер платы в контроллере: 0x78 — Carbon (проверен в OpenRGB), 0x77 — ждём у M7 AC.
/// Пишем только в эти: на чужой плате тот же адрес может значить что угодно.
pub const KNOWN_BOARDS: [u8; 2] = [0x77, 0x78];

#[derive(Debug, Clone, PartialEq)]
pub struct Probe {
    pub board_id: u8,
    pub signature: u8,
}

impl Probe {
    pub fn supported(&self) -> bool { self.signature == SIGNATURE && KNOWN_BOARDS.contains(&self.board_id) }
}

/// Только чтение: есть ли контроллер и что он о себе говорит.
pub fn probe(bus: &dyn Bus) -> Result<Probe, String> {
    let _hold = bus.hold()?;
    Ok(Probe { board_id: bus.read_byte(ADDR, REG_BOARD_ID)?, signature: bus.read_byte(ADDR, REG_SIGNATURE)? })
}

/// Только чтение: все регистры 0x00..0xFF контроллера, по 16 в строке — для сравнения с тем, что пишет MSI Center.
pub fn dump(bus: &dyn Bus) -> Result<Vec<String>, String> {
    let _hold = bus.hold()?;
    Ok((0x00..=0xF0u8).step_by(16).map(|row| {
        let bytes: Vec<String> = (row..=row + 15).map(|r| bus.read_byte(ADDR, r).map_or("--".into(), |b| format!("{b:02X}"))).collect();
        format!("{row:02X}: {}", bytes.join(" "))
    }).collect())
}

fn select(bus: &dyn Bus, mask: u32) -> Result<(), String> {
    for (i, reg) in REG_ZONE.iter().enumerate() {
        bus.write_byte(ADDR, *reg, (mask >> (8 * i)) as u8)?;
    }
    Ok(())
}

/// Mystic Light шлёт каждую команду трижды с паузой 30 мс — делаем так же.
fn command(bus: &dyn Bus, reg: u8, value: u8) -> Result<(), String> {
    for _ in 0..3 {
        bus.write_byte(ADDR, reg, value)?;
        std::thread::sleep(DELAY);
    }
    Ok(())
}

fn color(bus: &dyn Bus, mask: u32, (r, g, b): (u8, u8, u8)) -> Result<(), String> {
    select(bus, mask)?;
    bus.write_byte(ADDR, REG_RED, r)?;
    bus.write_byte(ADDR, REG_GREEN, g)?;
    bus.write_byte(ADDR, CMD_COLOR, b)
}

fn mode(bus: &dyn Bus, mask: u32, value: u8) -> Result<(), String> {
    color(bus, mask, (0, 0, 0))?;
    std::thread::sleep(DELAY);
    command(bus, CMD_MODE, value)
}

/// Как красить адресный разъём JRAINBOW. Прогоны у друга 20.12.2026: порядок OpenRGB («Старый») зажигает водянку,
/// но у большинства вентиляторов тёмный уголок в 3–4 диода; всё, что пробовали без служебных команд 84/85/C1/C3/AF,
/// гасит водянку. Варианты 1–4 меняют в «Старом» ровно одно, чтобы найти, что даёт уголок.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Variant {
    pub name: &'static str,
    /// цвет разъёму с маской всех зон (как MSI), а не только адресных; зоны платы потом перекрашиваются заново
    all_mask: bool,
    /// писать цвет ещё раз до 8F=FE, как OpenRGB
    pre_color: bool,
    /// последнее значение 0x8F: MSI Center оставляет FF, OpenRGB пишет 01
    commit: u8,
    /// пауза 300 мс перед 8F=FE и перед финальной 0x8F
    pause: bool,
}

pub const VARIANTS: [Variant; 5] = [
    Variant { name: "Старый", all_mask: false, pre_color: true, commit: 0xFF, pause: false },
    Variant { name: "1: маска всех зон", all_mask: true, pre_color: true, commit: 0xFF, pause: false },
    Variant { name: "2: без первого цвета", all_mask: false, pre_color: false, commit: 0xFF, pause: false },
    Variant { name: "3: финал 0x8F=01", all_mask: false, pre_color: true, commit: 0x01, pause: false },
    Variant { name: "4: с паузами", all_mask: false, pre_color: true, commit: 0xFF, pause: true },
];

/// Статичный цвет: каждой обычной зоне свой (по ZONES), адресным разъёмам — `digital`.
/// Порядок как в OpenRGB: снять эффект, включить «статичный», дать цвета.
pub fn set_static(bus: &dyn Bus, zones: &[(u8, u8, u8); 11], digital: (u8, u8, u8), v: Variant) -> Result<(), String> {
    checked(bus)?;
    let _hold = bus.hold()?;
    // эффект держит зоны, пока для его маски не сброшены и режим, и цвет
    mode(bus, ANALOG_ZONES, MODE_RESET)?;
    color(bus, ANALOG_ZONES, (0, 0, 0))?;
    mode(bus, ANALOG_ZONES, MODE_STATIC)?;
    paint_zones(bus, zones)?;
    // общий сброс гасит и адресные разъёмы — красим их тоже (OpenRGB SetJRainbowMode, STATIC)
    jrainbow_static(bus, digital, v)?;
    if v.all_mask {
        std::thread::sleep(PAUSE);
        paint_zones(bus, zones)?;
    }
    Ok(())
}

const PAUSE: Duration = Duration::from_millis(300);

fn paint_zones(bus: &dyn Bus, zones: &[(u8, u8, u8); 11]) -> Result<(), String> {
    for (mask, rgb) in ZONES.iter().zip(zones) {
        color(bus, *mask, *rgb)?;
    }
    Ok(())
}

fn checked(bus: &dyn Bus) -> Result<(), String> {
    let p = probe(bus)?;
    if p.supported() { Ok(()) } else {
        Err(format!("контроллер 0x29 ответил id 0x{:02X}, подпись 0x{:02X} — плата не та, писать не буду", p.board_id, p.signature))
    }
}

fn jrainbow_static(bus: &dyn Bus, rgb: (u8, u8, u8), v: Variant) -> Result<(), String> {
    // цвет обычно передаём только с маской адресных зон, чтобы не затереть обычные
    let mask = if v.all_mask { 0xFFFF_FFFF } else { DIGITAL_ZONES };
    select(bus, 0)?;
    for (reg, val) in [(CMD_DIGITAL_ENABLE, 1), (0x84, 0xFE), (0x85, 0), (0xC1, 0), (0xC3, 0), (0xAF, 0)] {
        command(bus, reg, val)?;
    }
    if v.pre_color {
        color(bus, mask, rgb)?;
        select(bus, 0)?;
    }
    if v.pause { std::thread::sleep(PAUSE); }
    command(bus, CMD_DIGITAL_STATIC, 0xFE)?;
    color(bus, mask, rgb)?;
    select(bus, 0)?;
    if v.pause { std::thread::sleep(PAUSE); }
    command(bus, CMD_DIGITAL_STATIC, v.commit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::smbus::fake::Fake;

    fn board(id: u8) -> Fake {
        let mut f = Fake::default();
        f.regs.insert((ADDR, REG_BOARD_ID), id);
        f.regs.insert((ADDR, REG_SIGNATURE), SIGNATURE);
        f
    }

    #[test]
    fn variants_differ_from_old_in_one_thing() {
        let run = |v: Variant| {
            let f = board(0x77);
            set_static(&f, &[(1, 2, 3); 11], (0x5A, 0xD1, 0xFF), v).unwrap();
            f.writes.take()
        };
        let old = run(VARIANTS[0]);
        let digital = ["29:80=00", "29:81=F8", "29:82=FF", "29:83=FF", "29:88=5A", "29:89=D1", "29:8A=FF"];
        let all = ["29:80=FF", "29:81=FF", "29:82=FF", "29:83=FF", "29:88=5A", "29:89=D1", "29:8A=FF"];
        assert_eq!(old.windows(7).filter(|x| *x == digital).count(), 2);
        // 1: оба цвета с маской всех зон, потом зоны платы заново — последней снова 0x0200
        let w = run(VARIANTS[1]);
        assert_eq!(w.windows(7).filter(|x| *x == all).count(), 2);
        assert!(w.ends_with(&["29:80=00".into(), "29:81=02".into(), "29:82=00".into(), "29:83=00".into(),
            "29:88=01".into(), "29:89=02".into(), "29:8A=03".into()]));
        // 2: цвет только один раз, после FE
        let w = run(VARIANTS[2]);
        assert_eq!(w.windows(7).filter(|x| *x == digital).count(), 1);
        assert_eq!(w.len(), old.len() - 11);
        // 4: те же записи, что у «Старого»
        assert_eq!(run(VARIANTS[4]), old);
    }

    #[test]
    fn unknown_board_is_never_written() {
        let f = board(0x12);
        assert!(set_static(&f, &[(255, 0, 0); 11], (255, 0, 0), VARIANTS[0]).is_err());
        assert!(f.writes.borrow().is_empty());
    }

    #[test]
    fn each_zone_gets_its_own_color() {
        let f = board(0x77);
        let mut zones = [(0xE0, 0x26, 0x2F); 11];
        zones[0] = (0x11, 0x22, 0x33); // кожух I/O — свой цвет
        set_static(&f, &zones, (0x5A, 0xD1, 0xFF), VARIANTS[3]).unwrap();
        let w = f.writes.borrow();
        // кожух I/O: маска 0x0400, R, G и синий байт, который применяет цвет
        let io = ["29:80=00", "29:81=04", "29:82=00", "29:83=00", "29:88=11", "29:89=22", "29:8A=33"];
        assert!(w.windows(7).any(|x| x == io));
        // логотип 1 (0x0020) — общий цвет
        let logo = ["29:80=20", "29:81=00", "29:82=00", "29:83=00", "29:88=E0", "29:89=26", "29:8A=2F"];
        assert!(w.windows(7).any(|x| x == logo));
        // адресные разъёмы: свой цвет с маской 0xFFFFF800, в конце — фиксация статичного режима
        let digital = ["29:80=00", "29:81=F8", "29:82=FF", "29:83=FF", "29:88=5A", "29:89=D1", "29:8A=FF"];
        assert_eq!(w.windows(7).filter(|x| *x == digital).count(), 2);
        assert_eq!(&w[w.len() - 3..], ["29:8F=01", "29:8F=01", "29:8F=01"]);
        // режим «статичный» отправлен трижды
        assert_eq!(w.iter().filter(|s| *s == "29:9F=02").count(), 3);
    }

    #[test]
    fn msi_style_commit_ends_with_ff() {
        let f = board(0x77);
        set_static(&f, &[(255, 0, 0); 11], (255, 0, 0), VARIANTS[0]).unwrap();
        let w = f.writes.borrow();
        assert_eq!(&w[w.len() - 3..], ["29:8F=FF", "29:8F=FF", "29:8F=FF"]);
    }
}
