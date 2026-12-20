//! Драйвер PawnIO (из RustPilot): ставится отдельно, у него подписанный модуль ядра для шины SMBus.
//! Один экземпляр = один загруженный модуль. Нужны права администратора.
use crate::winsys::wide;
use libloading::Library;
use std::ffi::{CString, c_char};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};

pub const DLL: &str = r"C:\Program Files\PawnIO\PawnIOLib.dll";

/// Общий мьютекс шины с HWiNFO, OpenRGB и др.: двое на шине одновременно портят друг другу обмен.
pub const SMBUS_MUTEX: &str = r"Global\Access_SMBUS.HTP.Method";

/// Модуль PIIX4 (шина SMBus AMD) — подписанный блоб из PawnIO.Modules, LGPL-2.1 (pawnio_modules/COPYING).
const SMBUS_PIIX4: &[u8] = include_bytes!("../pawnio_modules/SmbusPIIX4.bin");

type Open = unsafe extern "system" fn(*mut HANDLE) -> i32;
type Load = unsafe extern "system" fn(HANDLE, *const u8, usize) -> i32;
type Execute = unsafe extern "system" fn(HANDLE, *const c_char, *const u64, usize, *mut u64, usize, *mut usize) -> i32;
type Close = unsafe extern "system" fn(HANDLE) -> i32;

pub fn installed() -> bool { std::path::Path::new(DLL).is_file() }

pub struct PawnIo {
    _lib: Library,
    execute: Execute,
    close: Close,
    handle: HANDLE,
    mutex: HANDLE,
}

// Экземпляром пользуется один поток за раз; сами хэндлы между потоками переносить можно.
unsafe impl Send for PawnIo {}

fn hresult(hr: i32, what: &str) -> Result<(), String> {
    if hr < 0 { Err(format!("PawnIO {what}: ошибка 0x{:08X}", hr as u32)) } else { Ok(()) }
}

impl PawnIo {
    pub fn smbus() -> Result<Self, String> {
        let lib = unsafe { Library::new(DLL) }.map_err(|_| "не установлен драйвер PawnIO".to_string())?;
        let sym = |e: libloading::Error| e.to_string();
        let (open, load, execute, close) = unsafe {
            (
                *lib.get::<Open>(b"pawnio_open\0").map_err(sym)?,
                *lib.get::<Load>(b"pawnio_load\0").map_err(sym)?,
                *lib.get::<Execute>(b"pawnio_execute\0").map_err(sym)?,
                *lib.get::<Close>(b"pawnio_close\0").map_err(sym)?,
            )
        };
        let mut handle: HANDLE = std::ptr::null_mut();
        let hr = unsafe { open(&mut handle) };
        if hr as u32 == 0x8007_0005 {
            return Err("PawnIO: нужны права администратора".into());
        }
        hresult(hr, "open")?;
        if let Err(e) = hresult(unsafe { load(handle, SMBUS_PIIX4.as_ptr(), SMBUS_PIIX4.len()) }, "load") {
            unsafe { close(handle) };
            return Err(e);
        }
        let mutex = unsafe { CreateMutexW(std::ptr::null(), 0, wide(SMBUS_MUTEX).as_ptr()) };
        if mutex.is_null() {
            unsafe { close(handle) };
            return Err(format!("мьютекс {SMBUS_MUTEX} недоступен"));
        }
        Ok(Self { _lib: lib, execute, close, handle, mutex })
    }

    /// Держит шину на несколько обменов подряд (мьютекс рекурсивный — execute внутри работает).
    pub fn hold(&self) -> Result<Hold<'_>, String> {
        match unsafe { WaitForSingleObject(self.mutex, 5000) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Hold(self)), // abandoned: владелец умер, теперь наш
            WAIT_TIMEOUT => Err("шина SMBus занята другой программой 5 с".into()),
            _ => Err(format!("мьютекс шины: {}", std::io::Error::last_os_error())),
        }
    }

    /// Одна функция модуля под мьютексом шины; `out_n` слов результата.
    pub fn execute(&self, name: &str, args: &[u64], out_n: usize) -> Result<Vec<u64>, String> {
        let _hold = self.hold()?;
        let cname = CString::new(name).map_err(|e| e.to_string())?;
        let mut out = vec![0u64; out_n.max(1)];
        let mut returned = 0usize;
        let hr = unsafe { (self.execute)(self.handle, cname.as_ptr(), args.as_ptr(), args.len(), out.as_mut_ptr(), out_n, &mut returned) };
        hresult(hr, name)?;
        Ok(out)
    }
}

pub struct Hold<'a>(&'a PawnIo);

impl Drop for Hold<'_> {
    fn drop(&mut self) { unsafe { ReleaseMutex(self.0.mutex) }; }
}

impl Drop for PawnIo {
    fn drop(&mut self) {
        unsafe {
            (self.close)(self.handle);
            CloseHandle(self.mutex);
        }
    }
}
