# Egoist Display

Ультралёгкое нативное приложение для Windows 10/11 на **Rust** (`Win32 + Software Direct2D + DirectWrite`) для управления яркостью внешних мониторов по DDC/CI.

## Возможности

- **Виджет в панели задач:** стоит слева от `Egoist Battery` (или от системного трея), показывает текущую яркость мониторов и позволяет менять её прокруткой колеса мыши прямо над значком.
- **Тёмное минималистичное меню по клику:** плавные ползунки яркости, режим связки всех мониторов, быстрые пресеты (`5%`, `30%`, `65%`, `100%`), переключение **Панель / Трей** и **Автозапуск**.
- **Минимум ресурсов:** программный Direct2D без загрузки GPU/D3D11, event-driven поток на `Condvar` (0% CPU в простое) и периодический сброс working set.
- **Надёжный DDC/CI:** читает и задаёт яркость через `dxva2.dll` (`GetMonitorBrightness`/`SetMonitorBrightness` с фоллбэком на прямой VCP `0x10`) без проблемного `GetMonitorCapabilities`.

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
