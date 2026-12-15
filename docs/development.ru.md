# Разработка

[English](development.md) · **Русский**

## Требования

- Node.js 22.12+
- Стабильный Rust и [зависимости Tauri](https://tauri.app/start/prerequisites/) (только для десктопного приложения)
- Windows 10 или 11 с WebView2 либо Linux с WebKitGTK 4.1: в Debian и Ubuntu `libwebkit2gtk-4.1-dev libxdo-dev librsvg2-dev build-essential`, в Arch `webkit2gtk-4.1 base-devel`; либо macOS 11+ на Apple Silicon с Xcode Command Line Tools

## Команды

```bash
npm install
npm run ui      # только интерфейс, в браузере на http://localhost:5174, мок-бэкенд
npm run dev     # десктопное приложение с горячей перезагрузкой интерфейса
npm run check   # проверка типов интерфейса
npm run build   # релизная сборка; в Windows ещё и установщик NSIS
npx tauri build --bundles appimage   # AppImage для Linux; scripts/package.sh добавляет tar.gz
npx tauri build --bundles app        # Kite.app для macOS с ad-hoc подписью; scripts/package-macos.sh упаковывает dmg (нужны dmgbuild 2.0.0 и macOS 15+)
```

`npm run dev` и сборки сначала запускают `scripts/third-party.mjs`; голому `cargo` в `src-tauri/` он нужен один раз: среди ресурсов сборки есть `THIRD_PARTY_LICENSES.txt`.

Проверки ядра, из `src-tauri/`:

```bash
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

## Соглашения

- Комментарии в коде — на английском.
- Строки интерфейса пишутся в коде по-русски и переводятся в `ui/src/i18n/en.ts`. Новой строке нужна запись там.
- Ошибки ядра несут код и значения; формулирует их интерфейс.
- Зависимости зафиксированы; везде `--locked`.
- Изменения — через pull request, см. [CONTRIBUTING.md](../CONTRIBUTING.md).

## CI

На каждый push в `main` и каждый pull request:

1. Поиск секретов.
2. Сборка интерфейса, генерация лицензий сторонних пакетов (`scripts/third-party.mjs`), Clippy и тесты на Windows, Linux и macOS.

## Релиз

1. Поставь версию в `src-tauri/tauri.conf.json` (с ней сверяется тег) и такую же в `src-tauri/Cargo.toml`, `src-tauri/crates/kite-cli/Cargo.toml` и `src-tauri/crates/kite-agent-proto/Cargo.toml` (её показывают `kite-cli --version` и MCP), затем `cargo check` в `src-tauri`, чтобы обновился `Cargo.lock`.
2. Добавь в `CHANGELOG.md` секцию `## v<версия>` (конечный `.0` отбрасывается: `## v26.11`). Она станет заметками к релизу; без неё сборка падает.
3. Запушь тег `v<версия>`. Тег, не совпадающий с версией, валит сборку.
4. GitHub Actions собирает с чистого листа (без кэшей) и открывает черновик релиза:
   - `Kite-v<версия>-setup.exe` — установщик NSIS для текущего пользователя;
   - `Kite-v<версия>-portable.zip` — `Kite.exe` с `data\.kite-portable` (`scripts/package.ps1`);
   - `Kite-v<версия>-amd64.AppImage` и `Kite-v<версия>-amd64.tar.gz` — `Kite/kite` без маркера переносного режима (`scripts/package.sh`);
   - `Kite-v<версия>-macos-arm64.dmg` — `Kite.app` с ad-hoc подписью, без нотаризации, в окне с фоном `brand/dmg-background.svg` (рядом лежат PNG из него) и стрелкой к «Программам» (`scripts/package-macos.sh` с dmgbuild и `scripts/dmg-settings.py`; сборщик dmg в Tauri управляет Finder через AppleScript и на CI падает по таймауту). Необязателен: если сборка macOS упала, релиз выходит без него, с предупреждением в запуске и строкой в заметках, а Mac остаются на своей версии;
   - `SHA256SUMS.txt` на все файлы.
5. Проверь черновик и опубликуй.
