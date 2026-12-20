//! Шина SMBus AMD (PIIX4) через PawnIO — тот же путь, что у OpenRGB. На ней сидят и контроллер
//! подсветки платы (0x29), и контроллеры ENE на планках G.Skill (0x70–0x77).
use crate::pawnio::{Hold, PawnIo};

// размеры обмена как в Linux i2c_smbus_xfer
const QUICK: u64 = 0;
const BYTE: u64 = 1;
const BYTE_DATA: u64 = 2;
const WORD_DATA: u64 = 3;
const BLOCK_DATA: u64 = 5;
const WRITE: u64 = 0;
const READ: u64 = 1;

/// Что-то, что отпускает шину при удалении (`Any` не годится: он только для 'static).
pub trait Guard {}
impl<T> Guard for T {}

/// Что нужно коду плат и планок от шины: настоящая SMBus или запись команд в тестах.
pub trait Bus {
    /// принять байт без регистра: «есть ли кто-то по адресу» (так проверяет OpenRGB)
    fn receive(&self, addr: u8) -> Result<u8, String>;
    fn read_byte(&self, addr: u8, cmd: u8) -> Result<u8, String>;
    fn write_byte(&self, addr: u8, cmd: u8, value: u8) -> Result<(), String>;
    fn write_word(&self, addr: u8, cmd: u8, value: u16) -> Result<(), String>;
    fn write_block(&self, addr: u8, cmd: u8, data: &[u8]) -> Result<(), String>;
    /// шина за нами на несколько обменов подряд, пока жив guard
    fn hold(&self) -> Result<Box<dyn Guard + '_>, String>;
    fn present(&self, addr: u8) -> bool { self.receive(addr).is_ok() }
}

pub struct SmBus {
    io: PawnIo,
}

impl SmBus {
    /// port 0 — основная шина (память), 1 — вспомогательная. Где плата держит 0x29, проверяем оба.
    pub fn new(port: u64) -> Result<Self, String> {
        let io = PawnIo::smbus()?;
        io.execute("ioctl_piix4_port_sel", &[port], 1)?;
        Ok(Self { io })
    }

    /// Один обмен; данные и ответ — как union i2c_smbus_data в Linux, упакованы в 5 слов.
    fn xfer(&self, addr: u8, rw: u64, cmd: u8, size: u64, data: &[u8]) -> Result<[u8; 40], String> {
        let mut raw = [0u8; 40];
        raw[..data.len()].copy_from_slice(data);
        let mut args = vec![addr as u64, rw, cmd as u64, size];
        args.extend(raw.chunks(8).map(|c| u64::from_le_bytes(c.try_into().expect("8 байт"))));
        let out = self.io.execute("ioctl_smbus_xfer", &args, 5).map_err(|e| format!("SMBus 0x{addr:02X}/0x{cmd:02X}: {e}"))?;
        let mut bytes = [0u8; 40];
        for (chunk, word) in bytes.chunks_mut(8).zip(out) {
            chunk.copy_from_slice(&word.to_le_bytes());
        }
        Ok(bytes)
    }

    #[allow(dead_code)] // shortcut: QUICK пока не нужен — OpenRGB проверяет адреса чтением, мы тоже
    fn quick(&self, addr: u8) -> bool { self.xfer(addr, WRITE, 0, QUICK, &[]).is_ok() }
}

impl Bus for SmBus {
    fn receive(&self, addr: u8) -> Result<u8, String> { Ok(self.xfer(addr, READ, 0, BYTE, &[])?[0]) }
    fn read_byte(&self, addr: u8, cmd: u8) -> Result<u8, String> { Ok(self.xfer(addr, READ, cmd, BYTE_DATA, &[])?[0]) }
    fn write_byte(&self, addr: u8, cmd: u8, value: u8) -> Result<(), String> {
        self.xfer(addr, WRITE, cmd, BYTE_DATA, &[value]).map(|_| ())
    }
    fn write_word(&self, addr: u8, cmd: u8, value: u16) -> Result<(), String> {
        self.xfer(addr, WRITE, cmd, WORD_DATA, &value.to_le_bytes()).map(|_| ())
    }
    fn write_block(&self, addr: u8, cmd: u8, data: &[u8]) -> Result<(), String> {
        let mut block = vec![data.len() as u8];
        block.extend_from_slice(data);
        self.xfer(addr, WRITE, cmd, BLOCK_DATA, &block).map(|_| ())
    }
    fn hold(&self) -> Result<Box<dyn Guard + '_>, String> {
        let h: Hold<'_> = self.io.hold()?;
        Ok(Box::new(h))
    }
}

/// Запись обменов вместо железа — для тестов кода платы и планок.
#[cfg(test)]
pub mod fake {
    use super::{Bus, Guard};
    use std::cell::RefCell;
    use std::collections::HashMap;

    #[derive(Default)]
    pub struct Fake {
        pub present: Vec<u8>,
        /// ответы на read_byte(addr, cmd)
        pub regs: HashMap<(u8, u8), u8>,
        pub writes: RefCell<Vec<String>>,
    }

    impl Bus for Fake {
        fn receive(&self, addr: u8) -> Result<u8, String> {
            if self.present.contains(&addr) { Ok(0) } else { Err("нет".into()) }
        }
        fn read_byte(&self, addr: u8, cmd: u8) -> Result<u8, String> {
            self.regs.get(&(addr, cmd)).copied().ok_or_else(|| "нет".into())
        }
        fn write_byte(&self, addr: u8, cmd: u8, value: u8) -> Result<(), String> {
            self.writes.borrow_mut().push(format!("{addr:02X}:{cmd:02X}={value:02X}"));
            Ok(())
        }
        fn write_word(&self, addr: u8, cmd: u8, value: u16) -> Result<(), String> {
            self.writes.borrow_mut().push(format!("{addr:02X}:{cmd:02X}=w{value:04X}"));
            Ok(())
        }
        fn write_block(&self, addr: u8, cmd: u8, data: &[u8]) -> Result<(), String> {
            self.writes.borrow_mut().push(format!("{addr:02X}:{cmd:02X}=b{data:02X?}"));
            Ok(())
        }
        fn hold(&self) -> Result<Box<dyn Guard + '_>, String> { Ok(Box::new(())) }
    }
}
