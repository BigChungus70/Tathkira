# Tathkira

هذا البرنامج صدقة جارية عني وعن أبي وأمي وعموم المسلمين

Lightweight desktop thikr reminder that stays in the tray and shows periodic onscreen reminders.

- **Stack:** Tauri 2, Rust, plain HTML/CSS/JS, Vite.
- **Low RAM:** uses the OS webview instead of bundling Chromium like Electron.
- **Customizable:** thikr pool, reminder interval, on-screen duration, notification position, snoozing, dark/light theme, multiple language support, and launch-on-startup.
- **Athkar:** morning/evening schedule from a saved location, separate persistent card, per-thikr counters, and 34,000+ offline city presets.
- **Multiplatform:** Windows, Linux (Debian and Portable AppImage for others).

## Development setup

Requirements:

- Node.js 24+
- Rust stable
- Tauri 2 system dependencies for your OS
- Windows: WebView2 runtime
- Linux: WebKit2GTK, GTK, AppIndicator, and build tools

Install dependencies:

```powershell
npm ci
```

Run the frontend only:

```powershell
npm run dev
```

Run the full desktop app in development mode:

```powershell
npm run tauri dev
```

Build the frontend:

```powershell
npm run build
```

Build the release app and installers:

```powershell
npm run tauri build
```

Check Rust code:

```powershell
cargo check --manifest-path src-tauri/Cargo.toml --all-targets
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
```

Generated outputs go to `dist/` and `src-tauri/target/`.

## Athkar data

- Times are calculated locally from the saved latitude/longitude; no internet is used at runtime.
- The location can be chosen from the offline city list or entered manually in settings.
- Morning and evening text/counters come from `public/data/athkar.json`, based on Sunnah.com's Hisn al-Muslim chapter 27. Derived evening variants are labeled in their `source` fields.
- City presets are bundled locally in `public/data/cities.json` for offline selection.

## Localizations

Additional localizations are welcome.

- `public/locales/index.json` registers available languages: `code`, `label`, `direction`, and `file`.
- `public/locales/en.json` is the reference translation file.
- Each locale file must keep the same nested key structure as `en.json`.
- Translate values only. Do not rename keys.
- Preserve placeholders such as `{error}` and `{minutes}` exactly.
- Add the new language to `index.json`, then open a pull request.

After review, proper localization additions can be pulled and merged.



## Compatibility notes

- On Wayland sessions with `DISPLAY` available, Tathkira uses XWayland so custom cards keep the same placement and focus behavior as on X11/Windows. An explicit `GDK_BACKEND` is respected.
- Reports from additional Linux desktop environments and window managers are appreciated.
