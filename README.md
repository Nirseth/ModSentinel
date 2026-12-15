# ModSentinel

Windows app with two features:

- **Discord bot**: moderation with `/ban` `/unban` `/kick` `/timeout` `/untimeout` `/warn` `/clear`
  `/role add|remove|create|delete` `/lock` `/unlock` `/slowmode` `/userinfo` `/serverinfo`, plus automatic anti-spam.
- **CurseForge alerts**: when a new version of a project is uploaded, a message is posted to your Discord channel
  with the name, version, changelog and link.

The app is available in English and Spanish (Settings → Language).

## Using it

Install with **`ModSentinel_1.0.0_x64-setup.exe`**. Fill in the fields on each tab and press **Start**.
Everything is saved automatically in `%APPDATA%\ModSentinel`.

The bot and the alerts run while the app is open (it can stay in the system tray).

## Privacy

- Your token, API key and webhook are stored encrypted with your Windows account.
- The app opens no ports and only connects to Discord and CurseForge.
- [Privacy Policy](https://nirseth.github.io/modsentinel-legal/privacy.html) · [Terms of Service](https://nirseth.github.io/modsentinel-legal/terms.html)

## For developers

Needs [Node.js](https://nodejs.org), [Rust](https://rustup.rs) and Visual Studio Build Tools (C++).

```
npm install      install the build tool (Tauri CLI)
npm run dev      open the app without packaging
npm run build    create src-tauri\target\release\bundle\nsis\ModSentinel_1.0.0_x64-setup.exe
npm run icon     redraw the app icon (assets/make-icon.mjs) and its sizes
```

| File | What it is |
|---|---|
| `ui/` | The app window (HTML, CSS, JS) |
| `src-tauri/src/main.rs` | Window, tray, start/stop of the bot and the alerts |
| `src-tauri/src/bot.rs` | The bot: slash commands, anti-spam, log channel |
| `src-tauri/src/notifier.rs` | CurseForge alerts and their queue (`src-tauri/template.json` = default message) |
| `src-tauri/src/config.rs` | Settings and encrypted secrets |

---|---|
| `main.js`, `preload.cjs`, `ui/` | The app window |
| `discord-bot/` | The bot (commands in `commands.js`, anti-spam in `antispam.js`) |
| `curseforge-notifier/` | CurseForge alerts (`template.json` = default message) |

---

# ModSentinel (Español)

Aplicación de Windows con dos funciones:

- **Bot de Discord**: moderación con los comandos de arriba y anti-spam automático.
- **Avisos de CurseForge**: cuando se sube una versión nueva de un proyecto, publica un mensaje en tu canal de Discord
  con el nombre, la versión, el changelog y el link.

La app está en inglés y en español (Settings → Language).

Instala con **`ModSentinel_1.0.0_x64-setup.exe`**, rellena los campos de cada pestaña y pulsa **Start / Iniciar**.
Todo se guarda solo en `%APPDATA%\ModSentinel`. Tu token, API key y webhook se guardan cifrados con tu cuenta de Windows.
