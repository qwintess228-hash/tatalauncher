# Tata Launcher
Minecraft Java launcher (Tauri v2 + Rust + React/TS/Tailwind).

## Build
- Push a tag `v0.1.0` or run the workflow manually: installer (NSIS) and portable `tata-launcher.exe` appear in the run artifacts.
- Secrets (optional): `CURSEFORGE_API_KEY`, `MS_CLIENT_ID` (Azure public client with Xbox/Minecraft access), `TAURI_SIGNING_PRIVATE_KEY`.
- Updater: run `npx tauri signer generate`, put the public key in `src-tauri/tauri.conf.json` (`plugins.updater.pubkey`), set `OWNER` in the endpoint, add `"createUpdaterArtifacts": true` to `bundle`.

## Local
`npm install && npm run tauri dev`
