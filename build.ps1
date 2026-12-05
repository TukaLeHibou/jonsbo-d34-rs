# Builds Jonsbo D34 Mon RS and its installers. Everything it needs lands in .toolchain\ next to this script:
# nothing is installed on the PC, nothing goes to the user profile. Delete .toolchain\ to undo it all.
#   powershell -ExecutionPolicy Bypass -File build.ps1 [-SkipInstaller]
# Output: dist\ - JonsboD34MonRS.<version>.<fr|en|ru>.msi, .portable.zip and SHA256SUMS.txt.
# Needs: Windows 10/11 x64 and, for the MSI only, a .NET SDK 8+ (dotnet) already on the PC.
param([switch]$SkipInstaller)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$root = $PSScriptRoot
$tc = Join-Path $root '.toolchain'
$dist = Join-Path $root 'dist'

# Pinned downloads: an unexpected file stops the build.
$rustVersion = '1.100.1'
$rustUrl = "https://static.rust-lang.org/dist/2026-11-27/rust-$rustVersion-x86_64-pc-windows-gnu.tar.gz"
$rustSha = 'e1769cee5abab191c2c223364aecdae4a61fb79110cc7463713d1dd4062e4cb6'
$pawnUrl = 'https://github.com/namazso/PawnIO.Setup/releases/download/2.2.0/PawnIO_setup.exe'
$pawnSha = '1f519a22e47187f70a1379a48ca604981c4fcf694f4e65b734aaa74a9fba3032'

function Get-Pinned($url, $file, $sha) {
    if ((Test-Path $file) -and (Get-FileHash $file -Algorithm SHA256).Hash -eq $sha) { return }
    New-Item -ItemType Directory -Force (Split-Path $file) | Out-Null
    Write-Host "Downloading $url"
    Invoke-WebRequest $url -OutFile $file -UseBasicParsing
    $got = (Get-FileHash $file -Algorithm SHA256).Hash
    if ($got -ne $sha) { Remove-Item $file; throw "Checksum mismatch for $url ($got)" }
}

# 1. Rust: the standalone GNU toolchain (its own linker, no Visual Studio, no rustup, no registry entry).
$rust = Join-Path $tc 'rust'
if (-not (Test-Path "$rust\bin\cargo.exe")) {
    $tgz = Join-Path $tc 'dl\rust.tar.gz'
    Get-Pinned $rustUrl $tgz $rustSha
    $unpack = Join-Path $tc 'dl\unpack'
    if (Test-Path $unpack) { Remove-Item $unpack -Recurse -Force }
    New-Item -ItemType Directory -Force $unpack | Out-Null
    tar -xzf $tgz -C $unpack
    if ($LASTEXITCODE) { throw 'Rust unpack failed' }
    $src = Join-Path $unpack "rust-$rustVersion-x86_64-pc-windows-gnu"
    foreach ($c in 'rustc', 'cargo', 'rustfmt-preview', 'rust-std-x86_64-pc-windows-gnu', 'rust-mingw-x86_64-pc-windows-gnu') {
        if (Test-Path "$src\$c") { Copy-Item "$src\$c\*" $rust -Recurse -Force -Exclude 'manifest.in' }
    }
    Remove-Item $unpack -Recurse -Force
}
$env:CARGO_HOME = Join-Path $tc 'cargo-home'
$env:PATH = "$rust\bin;$env:PATH"

# 2. PawnIO's official signed setup, shipped in the MSI and the portable zip.
$redist = Join-Path $tc 'redist'
Get-Pinned $pawnUrl (Join-Path $redist 'PawnIO_setup.exe') $pawnSha

# 3. The app.
$version = (Select-String -Path "$root\Cargo.toml" -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
Push-Location $root
try {
    cargo test --release --lib
    if ($LASTEXITCODE) { throw 'tests failed' }
    cargo build --release
    if ($LASTEXITCODE) { throw 'cargo build failed' }
} finally { Pop-Location }
$app = if ($env:CARGO_TARGET_DIR) { Join-Path $env:CARGO_TARGET_DIR 'release' } else { Join-Path $root 'target\release' }
New-Item -ItemType Directory -Force $dist | Out-Null
Get-ChildItem $dist -File | Remove-Item

# 4. The MSI, one per language (WiX 5 through the .NET SDK; its packages and caches stay in .toolchain).
if (-not $SkipInstaller) {
    $env:NUGET_PACKAGES = Join-Path $tc 'nuget\packages'
    $env:NUGET_HTTP_CACHE_PATH = Join-Path $tc 'nuget\http-cache'
    $env:NUGET_PLUGINS_CACHE_PATH = Join-Path $tc 'nuget\plugins-cache'
    $env:DOTNET_CLI_HOME = Join-Path $tc 'dotnet-home'
    $env:DOTNET_CLI_TELEMETRY_OPTOUT = '1'
    $env:DOTNET_NOLOGO = '1'
    $env:DOTNET_SKIP_FIRST_TIME_EXPERIENCE = '1'
    $env:DOTNET_ADD_GLOBAL_TOOLS_TO_PATH = '0'
    $env:DOTNET_GENERATE_ASPNET_CERTIFICATE = '0'
    $env:MSBUILDDISABLENODEREUSE = '1'

    # License page of the setup wizard: installer\License.txt -> License.rtf (non-ASCII as \uN escapes).
    $rtf = New-Object Text.StringBuilder
    [void]$rtf.Append('{\rtf1\ansi\ansicpg1252\deff0{\fonttbl{\f0\fswiss Segoe UI;}}\viewkind4\uc1\pard\sa120\f0\fs18 ')
    $lines = [IO.File]::ReadAllLines("$root\installer\License.txt", [Text.Encoding]::UTF8)
    for ($i = 0; $i -lt $lines.Count; $i++) {
        if ($i -gt 0) { [void]$rtf.Append('\par ') }
        $bold = $i -eq 0
        if ($bold) { [void]$rtf.Append('\b ') }
        foreach ($ch in $lines[$i].ToCharArray()) {
            $c = [int]$ch
            if ($c -gt 127) { [void]$rtf.Append('\u' + $c + '?') }
            elseif ('\{}'.Contains($ch)) { [void]$rtf.Append('\' + $ch) }
            else { [void]$rtf.Append($ch) }
        }
        if ($bold) { [void]$rtf.Append('\b0 ') }
    }
    [void]$rtf.Append('\par }')
    [IO.File]::WriteAllText("$root\installer\License.rtf", $rtf.ToString(), [Text.Encoding]::ASCII)

    dotnet build "$root\installer\JonsboD34MonRS.Installer.wixproj" -c Release -nodeReuse:false `
        "-p:AppDir=$app" "-p:Redist=$redist" "-p:Version=$version"
    if ($LASTEXITCODE) { throw 'installer build failed' }
    foreach ($c in @{ 'fr-FR' = 'fr'; 'en-US' = 'en'; 'ru-RU' = 'ru' }.GetEnumerator()) {
        Copy-Item "$root\installer\bin\Release\$($c.Key)\JonsboD34MonRS.msi" (Join-Path $dist "JonsboD34MonRS.$version.$($c.Value).msi") -Force
    }
}

# 5. Portable zip: the same exe + portable marker (settings next to the exe) + PawnIO setup + licenses.
$stage = Join-Path $tc "stage\Jonsbo D34 Mon RS $version"
if (Test-Path (Split-Path $stage)) { Remove-Item (Split-Path $stage) -Recurse -Force }
New-Item -ItemType Directory -Force $stage | Out-Null
Copy-Item "$app\jonsbo-d34-rs.exe", "$root\portable\jonsbo-d34-rs.portable", "$root\portable\README.txt",
          "$redist\PawnIO_setup.exe", "$root\THIRD-PARTY-NOTICES.md", "$root\assets\DSEG-LICENSE.txt" $stage
Copy-Item "$root\LICENSE" "$stage\LICENSE.txt"
Copy-Item "$root\vendor\pawnio-modules\COPYING" "$stage\PawnIO-Modules-LICENSE.txt"
Compress-Archive -Path $stage -DestinationPath (Join-Path $dist "JonsboD34MonRS.$version.portable.zip") -CompressionLevel Optimal

# 6. Checksums for the release page.
Get-ChildItem $dist -File | Where-Object { $_.Extension -in '.msi', '.zip' } | ForEach-Object {
    "$((Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower())  $($_.Name)"
} | Set-Content (Join-Path $dist 'SHA256SUMS.txt') -Encoding ASCII
Get-ChildItem $dist
