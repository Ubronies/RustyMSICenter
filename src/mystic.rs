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

/// Статичный цвет: каждой обычной зоне свой (по ZONES), адресным разъёмам — `digital`.
/// Порядок как в OpenRGB: снять эффект, включить «статичный», дать цвета.
/// `commit` — последнее значение 0x8F для адресных разъёмов: MSI Center оставляет там 0xFF, OpenRGB пишет 0x01
/// (снимки регистров друга, 20.12.2026). Что из этого правильно для X470 M7 — выясняем на железе.
pub fn set_static(bus: &dyn Bus, zones: &[(u8, u8, u8); 11], digital: (u8, u8, u8), commit: u8) -> Result<(), String> {
    let p = probe(bus)?;
    if !p.supported() {
        return Err(format!("контроллер 0x29 ответил id 0x{:02X}, подпись 0x{:02X} — плата не та, писать не буду", p.board_id, p.signature));
    }
    let _hold = bus.hold()?;
    // эффект держит зоны, пока для его маски не сброшены и режим, и цвет
    mode(bus, ANALOG_ZONES, MODE_RESET)?;
    color(bus, ANALOG_ZONES, (0, 0, 0))?;
    mode(bus, ANALOG_ZONES, MODE_STATIC)?;
    for (mask, rgb) in ZONES.iter().zip(zones) {
        color(bus, *mask, *rgb)?;
    }
    // общий сброс гасит и адресные разъёмы — красим их тоже (OpenRGB SetJRainbowMode, STATIC)
    jrainbow_static(bus, digital, commit)
}

/// Чем заканчиваем запись в адресные разъёмы.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Finish {
    /// обычный порядок OpenRGB, последнее значение 0x8F — это
    Commit(u8),
    /// разъёмы «как MSI» (без 84/85/C1/C3/AF из OpenRGB), потом плата по зонам — `set_all_like_msi`
    AllLikeMsi,
    /// всё одним цветом, как оставляет MSI Center — `set_one_color`
    OneColor,
}

/// Снимок у друга 20.12.2026, когда MSI Center всё красил правильно: 80–83=FF, 84=FE, 8F=FF, 9D=01, 9F=02 —
/// «статичный» стоит, последним шёл цвет на все зоны. В 0.1.12 после 8F=FF ещё писался режим и зоны платы —
/// и водянка погасла, кроме трёх фиолетовых диодов (похоже, оборвали передачу по адресной ленте).
fn msi_like_start(bus: &dyn Bus, fans: (u8, u8, u8)) -> Result<(), String> {
    mode(bus, 0xFFFF_FFFF, MODE_STATIC)?;
    command(bus, CMD_DIGITAL_ENABLE, 1)?;
    command(bus, CMD_DIGITAL_STATIC, 0xFE)?;
    color(bus, 0xFFFF_FFFF, fans)?;
    command(bus, CMD_DIGITAL_STATIC, 0xFF)
}

fn checked(bus: &dyn Bus) -> Result<(), String> {
    let p = probe(bus)?;
    if p.supported() { Ok(()) } else {
        Err(format!("контроллер 0x29 ответил id 0x{:02X}, подпись 0x{:02X} — плата не та, писать не буду", p.board_id, p.signature))
    }
}

/// «Один цвет»: повторяем конечное состояние MSI Center и после 8F=FF ничего не пишем. Плата берёт цвет вентиляторов.
pub fn set_one_color(bus: &dyn Bus, fans: (u8, u8, u8)) -> Result<(), String> {
    checked(bus)?;
    let _hold = bus.hold()?;
    msi_like_start(bus, fans)
}

/// «Новый» (0.1.13): как «Один цвет», затем пауза, чтобы лента дописалась, и зоны платы своими цветами.
pub fn set_all_like_msi(bus: &dyn Bus, zones: &[(u8, u8, u8); 11], fans: (u8, u8, u8)) -> Result<(), String> {
    checked(bus)?;
    let _hold = bus.hold()?;
    msi_like_start(bus, fans)?;
    std::thread::sleep(Duration::from_millis(500));
    for (mask, rgb) in ZONES.iter().zip(zones) {
        color(bus, *mask, *rgb)?;
    }
    Ok(())
}

fn jrainbow_static(bus: &dyn Bus, rgb: (u8, u8, u8), commit: u8) -> Result<(), String> {
    select(bus, 0)?;
    for (reg, v) in [(CMD_DIGITAL_ENABLE, 1), (0x84, 0xFE), (0x85, 0), (0xC1, 0), (0xC3, 0), (0xAF, 0)] {
        command(bus, reg, v)?;
    }
    color(bus, DIGITAL_ZONES, rgb)?;
    select(bus, 0)?;
    // цвет передаём только с маской адресных зон, чтобы не затереть обычные
    command(bus, CMD_DIGITAL_STATIC, 0xFE)?;
    color(bus, DIGITAL_ZONES, rgb)?;
    select(bus, 0)?;
    command(bus, CMD_DIGITAL_STATIC, commit)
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
    fn like_msi_fans_without_openrgb_extras_then_board_by_zone() {
        let f = board(0x77);
        let mut zones = [(1, 2, 3); 11];
        zones[0] = (0x11, 0x22, 0x33);
        set_all_like_msi(&f, &zones, (0xFF, 0, 0)).unwrap();
        let w = f.writes.borrow();
        let fe = w.iter().position(|x| x == "29:8F=FE").expect("FE перед цветом");
        assert_eq!(w[fe..fe + 13], ["29:8F=FE", "29:8F=FE", "29:8F=FE", "29:80=FF", "29:81=FF", "29:82=FF", "29:83=FF",
            "29:88=FF", "29:89=00", "29:8A=00", "29:8F=FF", "29:8F=FF", "29:8F=FF"]);
        for reg in ["84", "85", "C1", "C3", "AF"] {
            assert!(!w.iter().any(|x| x.starts_with(&format!("29:{reg}="))), "{reg} не пишем");
        }
        assert_eq!(w[..fe].iter().filter(|x| *x == "29:9F=02").count(), 3, "«статичный» до разъёмов");
        assert!(!w[fe..].iter().any(|x| x.starts_with("29:9F=")), "после разъёмов режим не трогаем");
        // последняя зона (0x0200) — последней, кожух I/O (0x0400) — своим цветом
        assert!(w.ends_with(&["29:80=00".into(), "29:81=02".into(), "29:82=00".into(), "29:83=00".into(),
            "29:88=01".into(), "29:89=02".into(), "29:8A=03".into()]));
        assert!(w.windows(7).any(|x| x == ["29:80=00", "29:81=04", "29:82=00", "29:83=00", "29:88=11", "29:89=22", "29:8A=33"]));
    }

    #[test]
    fn one_color_ends_with_ff_like_msi() {
        let f = board(0x77);
        set_one_color(&f, (0xFF, 0x10, 0)).unwrap();
        let w = f.writes.borrow();
        assert!(w.starts_with(&["29:80=FF".into(), "29:81=FF".into(), "29:82=FF".into(), "29:83=FF".into()]));
        assert!(w.ends_with(&["29:80=FF".into(), "29:81=FF".into(), "29:82=FF".into(), "29:83=FF".into(),
            "29:88=FF".into(), "29:89=10".into(), "29:8A=00".into(), "29:8F=FF".into(), "29:8F=FF".into(), "29:8F=FF".into()]));
    }

    #[test]
    fn unknown_board_is_never_written() {
        let f = board(0x12);
        assert!(set_static(&f, &[(255, 0, 0); 11], (255, 0, 0), 1).is_err());
        assert!(set_all_like_msi(&f, &[(255, 0, 0); 11], (255, 0, 0)).is_err());
        assert!(set_one_color(&f, (255, 0, 0)).is_err());
        assert!(f.writes.borrow().is_empty());
    }

    #[test]
    fn each_zone_gets_its_own_color() {
        let f = board(0x77);
        let mut zones = [(0xE0, 0x26, 0x2F); 11];
        zones[0] = (0x11, 0x22, 0x33); // кожух I/O — свой цвет
        set_static(&f, &zones, (0x5A, 0xD1, 0xFF), 1).unwrap();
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
        set_static(&f, &[(255, 0, 0); 11], (255, 0, 0), 0xFF).unwrap();
        let w = f.writes.borrow();
        assert_eq!(&w[w.len() - 3..], ["29:8F=FF", "29:8F=FF", "29:8F=FF"]);
    }
}
