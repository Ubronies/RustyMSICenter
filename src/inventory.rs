//! Отчёт о железе и устройствах в лог: на чужом ПК это заменяет «посмотреть самому».
//! shortcut: через PowerShell/CIM — проще, чем WMI из Rust; отчёт только для отладки, потом убрать вместе с логом.
use std::os::windows::process::CommandExt;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const SCRIPT: &str = r#"
$ErrorActionPreference = 'SilentlyContinue'
function S($t) { "`n## $t" }
S 'Процессор'; Get-CimInstance Win32_Processor | ForEach-Object { "$($_.Name) | ядер $($_.NumberOfCores), потоков $($_.NumberOfLogicalProcessors)" }
S 'Плата и BIOS'
Get-CimInstance Win32_BaseBoard | ForEach-Object { "$($_.Manufacturer) $($_.Product) (ревизия $($_.Version))" }
Get-CimInstance Win32_BIOS | ForEach-Object { "BIOS $($_.SMBIOSBIOSVersion) от $($_.ReleaseDate)" }
S 'Память'
Get-CimInstance Win32_PhysicalMemory | ForEach-Object { "$($_.DeviceLocator) | $($_.Manufacturer) $($_.PartNumber.Trim()) | $([math]::Round($_.Capacity/1GB)) ГБ | $($_.ConfiguredClockSpeed) МГц" }
S 'Видеокарты'; Get-CimInstance Win32_VideoController | ForEach-Object { "$($_.Name) | драйвер $($_.DriverVersion)" }
S 'Шина SMBus и чипсет'
Get-PnpDevice -PresentOnly | Where-Object { $_.FriendlyName -match 'SMBus|PIIX|FCH|Chipset|PawnIO' } | ForEach-Object { "$($_.Status) | $($_.FriendlyName) | $($_.InstanceId)" }
S 'USB и HID-устройства (VID_1462 = MSI)'
Get-PnpDevice -PresentOnly | Where-Object { $_.InstanceId -match '^(USB|HID)\\VID_' } | Sort-Object InstanceId | ForEach-Object { "$($_.Status) | $($_.Class) | $($_.FriendlyName) | $($_.InstanceId)" }
S 'Программы MSI / RGB'
Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*','HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*','HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*' |
  Where-Object { $_.DisplayName -match 'MSI|Mystic|Dragon|RGB|Aura|G\.Skill|Trident|Armoury|iCUE|SignalRGB|PawnIO|HWiNFO|OpenRGB' } |
  ForEach-Object { "$($_.DisplayName) $($_.DisplayVersion)" }
Get-AppxPackage -AllUsers | Where-Object { $_.Name -match 'MSI|Mystic|Dragon' } | ForEach-Object { "Appx: $($_.Name) $($_.Version)" }
S 'Службы MSI / RGB'
Get-Service | Where-Object { $_.Name -match 'MSI|Mystic|LED|Light|Dragon|RGB|PawnIO' -or $_.DisplayName -match 'MSI|Mystic|Dragon|RGB' } | ForEach-Object { "$($_.Status) | $($_.StartType) | $($_.Name) | $($_.DisplayName)" }
S 'Автозагрузка'
Get-CimInstance Win32_StartupCommand | ForEach-Object { "$($_.Name) | $($_.Command)" }
"#;

/// Запускает отчёт и пишет его в лог построчно. Вызывать в фоновом потоке: занимает секунды.
pub fn log_all() {
    crate::log!("---- Отчёт о системе (PowerShell)");
    let out = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command"])
        // вывод в UTF-8, иначе кириллица придёт в OEM-кодировке
        .arg(format!("[Console]::OutputEncoding = [Text.Encoding]::UTF8; {SCRIPT}"))
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    match out {
        Ok(o) => {
            for line in String::from_utf8_lossy(&o.stdout).lines().filter(|l| !l.trim().is_empty()) {
                crate::log::write(line);
            }
            let err = String::from_utf8_lossy(&o.stderr);
            if !err.trim().is_empty() {
                crate::log!("PowerShell ошибки: {}", err.trim());
            }
        }
        Err(e) => crate::log!("PowerShell не запустился: {e}"),
    }
    crate::log!("---- Конец отчёта");
}
