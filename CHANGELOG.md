# Changelog — ModSentinel

## v1.0.0

First release.

### Discord bot
- Moderation slash commands: `/ban` `/unban` `/kick` `/timeout` `/untimeout` `/warn` `/clear`
  `/role add|remove|create|delete` `/lock` `/unlock` `/slowmode` `/userinfo` `/serverinfo`.
  Each command is only shown to members with the matching permission, and role hierarchy is checked.
- Automatic anti-spam: invites to other servers, banned words, mention spam, message flood and repeated messages.
  Moderators are skipped.
- Optional log channel for every moderation action.

### CurseForge alerts
- Watches any CurseForge project (any game) and posts new versions to a Discord channel through a webhook:
  name, version, game versions, loaders, environment, release type, changelog and link.
- Alerts wait in a queue and go out **one mod per message**, with a configurable gap between messages
  (default 5 minutes, minimum 1). The same version is never queued or posted twice.
- The message design can be edited, with a live preview.

### App
- Windows app made with Rust (Tauri). Installer of about 4 MB.
- English by default; Spanish can be picked in Settings → Language.
- Lives in the system tray, can start with Windows, single instance.
- Token, API key and webhook are stored encrypted with the Windows account (DPAPI).
