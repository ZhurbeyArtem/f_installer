# f_installer

A small Windows app that installs the programs you pick from their official sources. Before running an installer, it checks the digital signature and the publisher.

Programs: Discord, Steam, NVIDIA App, WinRAR, Google Chrome, Mozilla Firefox, Telegram Desktop, Epic Games Launcher, LibreOffice, Node.js (with npm), Python, Git, Claude Code, Claude.

Requires 64-bit Windows 10 or 11. Installs run silently, so license terms are usually accepted without being shown.

## Download

1. Open the [latest release](https://github.com/ZhurbeyArtem/f_installer/releases/latest).
2. Under **Assets**, click `f_installer.exe`. You do not need the "Source code" files.
3. Run the downloaded file. Nothing has to be installed or unpacked.

The app is not code-signed, so Windows may show "Windows protected your PC". If you downloaded the file from this page, click **More info**, then **Run anyway**.

To make sure the file was not changed, run this in the folder with the file and compare the result with the SHA-256 in the release notes:

```powershell
Get-FileHash .\f_installer.exe
```

## Use

1. Tick the programs you want. Those you already have are marked **Already installed**.
2. Click **Install** and allow the changes when Windows asks. It may ask several times.
3. If something fails, hover over the error to see why, then click **Retry**.

## Drivers

Open the **Drivers** tab. The app detects your PC and asks Windows Update which drivers fit its hardware.

1. Everything found is ticked, except firmware (such as a BIOS update). Untick what you do not want.
2. Click **Install** and allow the changes once. Restart Windows if the app asks.

- Drivers come only from Windows Update. They may be older than those on the manufacturer's website. For NVIDIA graphics cards, install NVIDIA App from the **Programs** tab.
- **Not found** means that a device has no driver and Windows Update does not offer one. Look on the website of the PC maker.

To see the list without installing anything:

```powershell
.\f_installer.exe --drivers | Out-String
```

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
