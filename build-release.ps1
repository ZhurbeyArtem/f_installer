# Builds f_installer.exe without your Windows user name in it.
# Plain "cargo build" leaves paths such as C:\Users\<name>\.cargo in the exe.
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
if (-not $env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR = Join-Path $env:TEMP 'f_installer-target' }

$env:CARGO_ENCODED_RUSTFLAGS = @(
    "--remap-path-prefix=$env:USERPROFILE=home"
    "--remap-path-prefix=$PSScriptRoot=src"
    "--remap-path-prefix=$env:CARGO_TARGET_DIR=build"
) -join [char]0x1f

Push-Location $PSScriptRoot
cargo build --release -q
$code = $LASTEXITCODE
Pop-Location
if ($code) { exit $code }

$out = Join-Path $PSScriptRoot 'f_installer.exe'
Copy-Item (Join-Path $env:CARGO_TARGET_DIR 'release\f_installer.exe') $out -Force
$text = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($out))
if ($text -match "Users\\$([regex]::Escape($env:USERNAME))") { throw 'The exe still contains your user name.' }
"Built $out"
"SHA-256 $((Get-FileHash $out).Hash)"
