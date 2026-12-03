<#
.SYNOPSIS
  Builds a self-contained Windows package of Andy: target/package/andy-<version>-windows-x64.zip

.DESCRIPTION
  The zip runs on any 64-bit Windows without Rust or Node installed:
    andy.exe        the engine (also usable from any UCI chess GUI)
    andy-app.exe    double-click to play in the browser
    ui/             the web UI
    assets/books/   the opening book

.PARAMETER TargetDir
  Cargo target directory to build into (default: target).
#>
param([string]$TargetDir = "target")
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$name = "andy-$version-windows-x64"
$out = Join-Path $root "target\package\$name"

Write-Host "Building UI..."
Push-Location app\ui
if (-not (Test-Path node_modules)) { npm ci; if ($LASTEXITCODE) { throw "npm ci failed" } }
npm run build; if ($LASTEXITCODE) { throw "UI build failed" }
Pop-Location

Write-Host "Building binaries..."
cargo build --release -p andy -p andy-app --target-dir $TargetDir; if ($LASTEXITCODE) { throw "cargo build failed" }

Write-Host "Assembling $name..."
if (Test-Path $out) { Remove-Item -Recurse -Force $out }
New-Item -ItemType Directory -Force "$out\assets\books" | Out-Null
Copy-Item "$TargetDir\release\andy.exe", "$TargetDir\release\andy-app.exe" $out
Copy-Item -Recurse app\ui\dist "$out\ui"
Copy-Item assets\books\final-book.bin "$out\assets\books\"
Copy-Item LICENSE "$out\LICENSE.txt"
@"
Andy $version

Play: double-click andy-app.exe. Your browser opens http://127.0.0.1:7700.
Keep the andy-app window open while playing; close it to quit.

andy.exe is the engine on its own; any UCI chess GUI can use it.
"@ | Set-Content -Encoding utf8 "$out\README.txt"

$zip = "$out.zip"
if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path "$out\*" -DestinationPath $zip
Write-Host "Done: $zip ($([math]::Round((Get-Item $zip).Length / 1MB, 1)) MB)"
