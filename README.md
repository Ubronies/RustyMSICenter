# Rusty MSI Center — Raywing Edition

Подсветка платы **MSI X470 Gaming M7 AC** и памяти **G.Skill Trident Z RGB** без MSI Center. Выбираешь цвет, жмёшь «Применить», и он остаётся в железе.

![Окно](docs/screenshot.png)

## Как запустить

1. Поставить драйвер [PawnIO](https://pawnio.eu/): через него программа говорит с шиной SMBus, где сидят контроллеры подсветки.
2. Скачать `RustyMSICenter.exe` из [последнего релиза](https://github.com/Ubronies/RustyMSICenter/releases/latest) и запустить. Программа попросит права администратора.
3. Если работает MSI Center, программа предложит его закрыть: иначе он перебивает цвета.

Новые версии программа находит сама и ставит по кнопке «Обновить». Файл сверяется с SHA-256 от GitHub.

Пока идёт отладка, программа пишет подробный лог `RustyMSICenter-log.txt` на рабочий стол. Если что-то не так, пришлите его.

## Как устроено

- Плата: контроллер Mystic Light на SMBus, адрес `0x29`. Протокол взят из OpenRGB (поддержка X470 Gaming Pro Carbon, MS-7B78). Программа пишет туда только на знакомой плате (id `0x77`/`0x78`).
- Память: контроллеры ENE на планках (`0x70–0x77`). Ставится статичный цвет с сохранением во флеш планки.
- `--demo` — окно без железа и без прав админа (для разработки).

## Лицензия

GPL-3.0-or-later. Протоколы — по [OpenRGB](https://gitlab.com/CalcProgrammer1/OpenRGB) (GPL-2.0-or-later). Модуль `pawnio_modules/SmbusPIIX4.bin` — из [PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) (LGPL-2.1, `pawnio_modules/COPYING`). Окно — [Slint](https://slint.dev/) (GPL-3.0).
