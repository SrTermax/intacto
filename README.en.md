<p align="center">
  <img src="docs/readme/banner-en.png" alt="Intacto: switch Windows without leaving anything behind" width="100%">
</p>

<p align="center">
  <a href="README.md">Português</a> · <b>English</b>
</p>

<p align="center">
  <a href="https://github.com/SrTermax/intacto/releases/latest"><img src="https://img.shields.io/github/v/release/SrTermax/intacto?label=download&color=c2491c&style=flat-square" alt="Download"></a>
  <a href="https://github.com/SrTermax/intacto/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/SrTermax/intacto/ci.yml?branch=main&label=build&style=flat-square" alt="Build"></a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-3a9c88?style=flat-square" alt="Windows 10 and 11">
  <img src="https://img.shields.io/badge/made%20with-Rust-707c83?style=flat-square&logo=rust" alt="Made with Rust">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0-707c83?style=flat-square" alt="GPL-3.0"></a>
</p>

Switching Windows always costs you: hours copying folders, signing in to everything again, downloading that huge game all over. And something always gets left behind: a game save, a password, a forgotten folder.

**Intacto swaps your Windows without formatting and without leaving anything behind.** It makes a password-locked backup of what matters, creates a boot USB drive from the ISO you pick, puts the new Windows on the same disk while your games stay installed, and then brings everything back in place.

<p align="center">
  <a href="https://github.com/SrTermax/intacto/releases/latest"><b>⬇ Download Intacto</b></a> · free, no install, a single program
</p>

<!-- To play the video inline: edit this README on github.com, drag docs/readme/intacto.mp4
     into the text box and replace the block below with the link GitHub generates. -->
<p align="center">
  <a href="https://srtermax.github.io/intacto/#en"><img src="docs/readme/video-en.jpg" alt="Watch the presentation video (1 min 50 s, English subtitles)" width="80%"></a>
</p>

## How it works

<p align="center"><img src="docs/readme/passos-en.png" alt="1 Save this PC, 2 Swap from the USB drive, 3 Bring everything back" width="100%"></p>

1. **Save this PC.** Intacto finds your documents, browser history, app logins and even game saves that aren't in the cloud. You tick what goes, pick where to keep it (USB drive, external HDD or another disk) and set a password.
2. **Swap from the USB drive.** Intacto creates a boot USB drive from the Windows 10 or 11 ISO you choose. From the USB drive you pick which Windows goes: the new one takes its place on the same disk, without formatting, and your Steam and Epic libraries stay installed.
3. **Bring everything back.** On the new Windows, open the backup with your password and pick what comes back. Files, history and logins go back where they belong.

Once you're sure everything is fine, delete the previous Windows to free up the space.

## Why you can trust it

- **Nothing is deleted during the swap.** The current Windows folders are only renamed and kept in `Intacto.troca` on the same disk. If a step fails, Intacto undoes it on its own. If the power goes out or you change your mind, boot from the USB drive and choose to go back to the previous Windows.
- **Locked backup.** Your password goes through Argon2id and every part of the backup is encrypted with ChaCha20-Poly1305. A swapped, tampered or truncated file is always detected. You get a recovery code in case you forget the password.
- **Checked file by file.** At the end of the backup everything is read back and compared (BLAKE3) before you format or swap anything.
- **Nothing from Microsoft is bundled.** The USB drive is built from the official ISO you choose.
- **Open source.** You can read every line, build it yourself and check what the program does.

<details>
<summary><b>What it finds and takes</b></summary>

- **Personal files:** Desktop, Documents, Pictures, Videos, Music, Downloads and any folder you add.
- **Browsers:** Helium, Chrome, Edge, Brave, Vivaldi, Opera, Opera GX, Zen and Firefox (profiles, history, bookmarks and extensions).
- **Apps:** Discord, Vencord, Spotify, Telegram, Figma, Obsidian, OBS Studio, Medal, FxSound, Flameshot, Raycast, Windows Terminal.
- **Development:** VS Code, Cursor, Antigravity, Postman, DBeaver, MongoDB Compass, Git and GitHub, SSH keys, npm, Cargo, Claude Code, Codex and Gemini CLI.
- **Games:** Steam settings, the Epic games list and local saves (including Unreal Engine games).
- **Logins:** credentials saved in Windows Credential Manager and keys Windows ties to the machine, tied again to the new Windows on restore.

Programs need to be installed again: the backup includes a page with a link to each one.
</details>

<details>
<summary><b>Requirements</b></summary>

- Windows 10 or 11, 64-bit.
- For the backup: a USB drive, external HDD or another disk that won't be formatted.
- To swap Windows: a 64-bit Windows 10 (1809 or newer) or 11 ISO, and a USB drive with room for the ISO plus about 2 GB (8 GB is usually enough). The USB drive is erased.
- A UEFI PC. Creating the USB drive asks for administrator permission.
</details>

<details>
<summary><b>FAQ</b></summary>

**Windows shows "Windows protected your PC".**
The program doesn't have a paid code-signing certificate yet. Click *More info* and then *Run anyway*. If you prefer, build it yourself from source.

**My disk uses BitLocker.**
Suspend BitLocker protection in Windows before swapping. Intacto shows the disk as locked and won't touch it.

**Do Chrome passwords come along?**
Chrome, Edge and Brave tie saved passwords to the current Windows with their own protection (App-Bound), which Intacto doesn't try to break. The profile comes along without the saved passwords: use your browser account's sync for those.

**My disk doesn't show up on the USB drive.**
PCs with RAID or Intel VMD only show the disk with the controller's driver.

**What if the power goes out during the swap?**
Every step is written down before it happens. Boot from the USB drive again and choose *Go back to the previous Windows*.

**Is it available in Portuguese?**
Yes. Click the flag at the top of the home screen. The USB drive opens in the language of whoever created it.
</details>

<details>
<summary><b>Build from source</b></summary>

You need [Rust](https://rustup.rs) and the Visual Studio Build Tools (C++).

```powershell
git clone https://github.com/SrTermax/intacto
cd intacto
powershell -ExecutionPolicy Bypass -File tools\entrega.ps1   # builds dist\ with a ready Intacto.exe
cargo test -p intacto                                       # engine tests
```

`tools\entrega.ps1` downloads wimlib, builds with the C++ runtime embedded (the exe runs on a freshly formatted Windows) and gathers the third-party licenses. For the credits it uses [cargo-about](https://github.com/EmbarkStudios/cargo-about): `cargo install cargo-about --features cli`.

The code has two parts: `src/` is the engine (backup, vault, USB drive, swap) and `app/` is the [Slint](https://slint.dev) UI. New on-screen text needs a translation in `i18n/en.json`; `cargo test -p intacto --test i18n` fails if one is missing. The source code and comments are in Portuguese.
</details>

## License

Intacto is free software under the [GNU GPL-3.0](LICENSE): you can use, study, modify and redistribute it, as long as modified versions stay open under the same license.

## Credits

Intacto exists thanks to these open-source projects:

| Project | What for | License |
|---|---|---|
| [Rust](https://www.rust-lang.org) | Programming language | MIT / Apache-2.0 |
| [Slint](https://slint.dev) | User interface | GPL-3.0 |
| [wimlib](https://wimlib.net) | Reading and applying the Windows image (shipped in `ferramentas/`) | GPL-3.0+ / LGPL-2.1+ |
| [RustCrypto](https://github.com/RustCrypto) (argon2, chacha20poly1305) | Backup password and encryption | MIT / Apache-2.0 |
| [BLAKE3](https://github.com/BLAKE3-team/BLAKE3) | File verification | CC0 / Apache-2.0 |
| [zstd](https://github.com/facebook/zstd) | Compression | BSD-3-Clause |
| [rfd](https://github.com/PolyMeilex/rfd), [winit](https://github.com/rust-windowing/winit), [serde](https://serde.rs), [rayon](https://github.com/rayon-rs/rayon), [windows-sys](https://github.com/microsoft/windows-rs) | Dialogs, window, data, parallelism and Windows API | MIT / Apache-2.0 |

The full list, with all 281 libraries and each license, is in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md). The download includes the full texts in `THIRD-PARTY-LICENSES.html`.

**Presentation video:** made with [HyperFrames](https://hyperframes.heygen.com) and [GSAP](https://gsap.com), narration and music generated with [ElevenLabs](https://elevenlabs.io), mixed with [FFmpeg](https://ffmpeg.org). Rust logo © Rust Foundation ([CC-BY 4.0](https://creativecommons.org/licenses/by/4.0/)).

Windows, BitLocker, Edge and Visual Studio are trademarks of Microsoft. Steam, Epic Games, Chrome and the other names mentioned are trademarks of their owners. Intacto is not affiliated with any of these companies.

<p align="center"><sub>Made by <a href="https://github.com/SrTermax">SrTermax</a></sub></p>
