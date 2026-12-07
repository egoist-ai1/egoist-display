# Egoist Display

Ультралёгкое нативное приложение для Windows 10/11 на **Rust** (`Win32 + Software Direct2D + DirectWrite`) для управления яркостью, плавным расписанием и защитой глаз на внешних мониторах.

## Возможности

- **Виджет в панели задач:** располагается слева от `Egoist Battery` (или системного трея), показывает текущую яркость мониторов и меняет её прокруткой колеса мыши прямо над значком.
- **Полупрозрачное меню Windows 11 Acrylic:** системная типографика (`Segoe UI Variable`), плавные ползунки яркости, режим связки экранов, быстрые пресеты (`5%`, `30%`, `65%`, `100%`), переключение **Панель / Трей** и **Автозапуск**.
- **Плавное расписание яркости (`Авто 07–17`):** днём `+5%`, с `17:00` до `07:00` `−5%` с 30-минутным плавным переходом, сохранением ручных поправок и автоматическим включением ночной защиты глаз (`Ночь −10%`).
- **Полоска «Тёплый тон» (`0–40%`):** снижение синего канала через 16-битный LUT (`SetDeviceGammaRamp`) поверх исходной калибровочной кривой с резервной копией и гарантированным восстановлением при выходе.
- **Точное чтение DisplayConfig & DDC/CI:** поддержка `DisplayConfigGetAdvancedColorInfo2` (отличает SDR / 10-bit WCG от реального HDR), кэш диапазона яркости и коалесцирование быстрых шагов ползунка без `GetMonitorCapabilities`.

## Сборка и установка

```powershell
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo build --release --workspace
powershell -NoProfile -ExecutionPolicy Bypass -File ./scripts/Install.ps1
```

## CLI

```powershell
EgoistDisplay.exe --list
EgoistDisplay.exe --set 50
EgoistDisplay.exe --set 30 --monitor XMI27B2
EgoistDisplay.exe --quit
```
