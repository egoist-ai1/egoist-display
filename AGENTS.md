# Egoist Display

Нативное Windows-приложение на **Rust + Win32 + Software Direct2D / DirectWrite** для мгновенного управления яркостью внешних мониторов по DDC/CI.

## Структура
- `crates/display-core`: чистые модели мониторов, маппинг известных PnP ID, нормализация яркости, конфиг и геометрия раскладки.
- `crates/display-win`: Win32 DisplayConfig + `dxva2.dll` (DDC/CI через `GetMonitorBrightness`/`SetMonitorBrightness` и прямой VCP `0x10`, без вызова `GetMonitorCapabilities` и `0xD6`), event-driven сервис на `Condvar`, автозапуск и кольцевой лог.
- `crates/display-app`: нативный виджет в панели задач (`Shell_TrayWnd`) слева от `EgoistBattery` (или от трея), dark-glass тултип и flyout-попап с ползунками, связкой и пресетами.

## Команды
- `cargo test --workspace`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo build --release --workspace`
- `powershell -NoProfile -ExecutionPolicy Bypass -File ./scripts/Install.ps1`

## Правила работы с DDC/CI
- Никогда не вызывать `GetMonitorCapabilities()` (на некоторых мониторах Xiaomi вроде `XMI27B2` падает с `0xC0262587`).
- Никогда не отправлять VCP `0xD6` (управление питанием), чтобы не вызывать зависание I2C-скалера.
- Всегда освобождать `PHYSICAL_MONITOR` через `DestroyPhysicalMonitors` (RAII).
