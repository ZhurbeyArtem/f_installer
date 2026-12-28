# f_installer

A small Windows app that installs the programs you pick from their official sources. Before running an installer, it checks the digital signature and the publisher.

Programs: Discord, Steam, NVIDIA App, WinRAR, Google Chrome, Mozilla Firefox, Telegram Desktop, Epic Games Launcher, LibreOffice, Node.js (with npm), Python, Git, Claude Code, Claude.

Requires 64-bit Windows 10 or 11. Installs run silently, so license terms are usually accepted without being shown.

## Your own programs

Click **+ Add program** and give a name, a direct `https://` link to an `.exe` or `.msi` (or a file on your computer) and, if you know them, silent install arguments.

- Only installers with a valid digital signature are run. Unsigned files are blocked.
- The first time, the app shows who signed the file and asks you to confirm. If the publisher changes later, the install stops.
- The list is kept in `%APPDATA%\f_installer\programs.json`.
- **Export list** saves your links to a file you can share. Local files are left out. **Import list** adds links from such a file, and you confirm every publisher yourself.

## Build
You need Rust with the `x86_64-pc-windows-gnu` toolchain. Visual Studio is not required.

```powershell
powershell -ExecutionPolicy Bypass -File .\build-release.ps1
```

The script creates `f_installer.exe` and keeps your Windows user name out of it.

Keep `Cargo.lock` and do not run `cargo update`: newer versions of some libraries need a full MinGW toolset.

## Check without installing

Downloads the installers and checks their signatures, but runs nothing. With no names, it checks every program.

```powershell
.\f_installer.exe --check winrar git | Out-String
```

## Add a program

Add an entry to `APPS` in `src/apps.rs`: the address, silent install arguments, the publisher from the digital signature, and the name shown in the Windows list of installed programs.
