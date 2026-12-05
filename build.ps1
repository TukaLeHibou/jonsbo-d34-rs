# Builds Jonsbo D34 Mon RS for Windows and Linux. Everything it needs lands in .toolchain\ next to this script:
# nothing is installed on the PC, nothing goes to the user profile. Delete .toolchain\ to undo it all.
#   powershell -ExecutionPolicy Bypass -File build.ps1 [-SkipInstaller] [-SkipLinux]
# Output: dist\ - JonsboD34MonRS.<version>.<fr|en|ru>.msi, .portable.zip,
#         jonsbo-d34-rs_<version>_amd64.deb, jonsbo-d34-rs-<version>-linux-x86_64.tar.gz and SHA256SUMS.txt.
# Needs: Windows 10/11 x64 and, for the MSI only, a .NET SDK 8+ (dotnet) already on the PC.
# The Linux build is a static musl binary, linked by Rust's own rust-lld: no Linux toolchain needed.
param([switch]$SkipInstaller, [switch]$SkipLinux)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$root = $PSScriptRoot
$tc = Join-Path $root '.toolchain'
$dist = Join-Path $root 'dist'

# Pinned downloads: an unexpected file stops the build.
$rustVersion = '1.100.1'
$rustUrl = "https://static.rust-lang.org/dist/2026-11-27/rust-$rustVersion-x86_64-pc-windows-gnu.tar.gz"
$rustSha = 'e1769cee5abab191c2c223364aecdae4a61fb79110cc7463713d1dd4062e4cb6'
$muslUrl = "https://static.rust-lang.org/dist/2026-11-27/rust-std-$rustVersion-x86_64-unknown-linux-musl.tar.gz"
$muslSha = '5cd530036c54266a16d25ced0bc4ee3e7ceb8fafddff22086b353f9542339673'
$pawnUrl ='https://github.com/namazso/PawnIO.Setup/releases/download/2.2.0/PawnIO_setup.exe'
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
# Linux target: just its standard library (with musl's libc and crt objects inside).
if (-not $SkipLinux -and -not (Test-Path "$rust\lib\rustlib\x86_64-unknown-linux-musl")) {
    $tgz = Join-Path $tc 'dl\rust-std-musl.tar.gz'
    Get-Pinned $muslUrl $tgz $muslSha
    $unpack = Join-Path $tc 'dl\unpack-musl'
    if (Test-Path $unpack) { Remove-Item $unpack -Recurse -Force }
    New-Item -ItemType Directory -Force $unpack | Out-Null
    tar -xzf $tgz -C $unpack
    if ($LASTEXITCODE) { throw 'musl target unpack failed' }
    Copy-Item "$unpack\rust-std-$rustVersion-x86_64-unknown-linux-musl\rust-std-x86_64-unknown-linux-musl\lib\rustlib\x86_64-unknown-linux-musl" "$rust\lib\rustlib\" -Recurse -Force
    Remove-Item $unpack -Recurse -Force
}
$env:CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER = 'rust-lld'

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
    if (-not $SkipLinux) {
        cargo build --release --target x86_64-unknown-linux-musl
        if ($LASTEXITCODE) { throw 'cargo build (Linux) failed' }
    }
} finally { Pop-Location }
$targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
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

# 6. Linux: the static binary in a .tar.gz (with install.sh) and a .deb. Both are assembled here: Windows' own
#    tar.exe (libarchive) writes the archives from mtree lists, which carry the Unix modes and root ownership.
if (-not $SkipLinux) {
    $bsdtar = Join-Path $env:SystemRoot 'System32\tar.exe'
    $linBin = Join-Path $targetDir 'x86_64-unknown-linux-musl\release\jonsbo-d34-rs'
    $pk = Join-Path $root 'packaging\linux'
    $work = Join-Path $tc 'stage-linux'
    if (Test-Path $work) { Remove-Item $work -Recurse -Force }
    New-Item -ItemType Directory -Force $work | Out-Null
    $lf = { param($text, $file) [IO.File]::WriteAllText($file, ($text -replace "`r`n", "`n"), [Text.UTF8Encoding]::new($false)) }
    # entries: @(path in archive, mode, source file or $null for a directory)
    $archive = {
        param($entries, $out)
        $esc = { param($p) ($p -replace '\\', '/') -replace ' ', '\040' }
        $lines = @('#mtree')
        $now = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
        foreach ($e in $entries) {
            if ($e[2]) { $lines += "$(& $esc $e[0]) type=file mode=$($e[1]) uid=0 gid=0 uname=root gname=root contents=$(& $esc $e[2])" }
            else { $lines += "$(& $esc $e[0]) type=dir mode=$($e[1]) uid=0 gid=0 uname=root gname=root time=$now.0" }
        }
        $spec = "$out.mtree"
        # The final newline matters: libarchive drops an mtree line without one.
        & $lf (($lines -join "`n") + "`n") $spec
        & $bsdtar -czf $out "@$spec"
        if ($LASTEXITCODE) { throw "tar failed for $out" }
        Remove-Item $spec
    }

    # The tarball, for any distribution with systemd.
    $tgzName = "jonsbo-d34-rs-$version-linux-x86_64"
    $t = "./$tgzName"
    & $archive @(
        @($t, '0755', $null),
        @("$t/jonsbo-d34-rs", '0755', $linBin),
        @("$t/install.sh", '0755', "$pk\install.sh"),
        @("$t/uninstall.sh", '0755', "$pk\uninstall.sh"),
        @("$t/jonsbo-d34-rs.service", '0644', "$pk\jonsbo-d34-rs.service"),
        @("$t/jonsbo-d34-rs.conf", '0644', "$pk\jonsbo-d34-rs.conf"),
        @("$t/README.txt", '0644', "$pk\README.txt"),
        @("$t/LICENSE", '0644', "$root\LICENSE")
    ) (Join-Path $dist "$tgzName.tar.gz")

    # The .deb: an ar archive of debian-binary, control.tar.gz and data.tar.gz, in that order.
    $data = @(
        @('.', '0755', $null), @('./usr', '0755', $null), @('./usr/bin', '0755', $null),
        @('./usr/bin/jonsbo-d34-rs', '0755', $linBin),
        @('./usr/lib', '0755', $null), @('./usr/lib/systemd', '0755', $null), @('./usr/lib/systemd/system', '0755', $null),
        @('./usr/lib/systemd/system/jonsbo-d34-rs.service', '0644', "$pk\jonsbo-d34-rs.service"),
        @('./etc', '0755', $null), @('./etc/jonsbo-d34-rs.conf', '0644', "$pk\jonsbo-d34-rs.conf"),
        @('./usr/share', '0755', $null), @('./usr/share/doc', '0755', $null), @('./usr/share/doc/jonsbo-d34-rs', '0755', $null),
        @('./usr/share/doc/jonsbo-d34-rs/copyright', '0644', "$root\LICENSE"),
        @('./usr/share/doc/jonsbo-d34-rs/README.txt', '0644', "$pk\README.txt")
    )
    $kib = [Math]::Ceiling((($data | Where-Object { $_[2] } | ForEach-Object { (Get-Item $_[2]).Length }) | Measure-Object -Sum).Sum / 1024)
    $control = [IO.File]::ReadAllText("$pk\deb\control").Replace('@VERSION@', $version).Replace('@SIZE@', "$kib")
    & $lf $control "$work\control"
    & $archive @(
        @('.', '0755', $null),
        @('./control', '0644', "$work\control"),
        @('./conffiles', '0644', "$pk\deb\conffiles"),
        @('./postinst', '0755', "$pk\deb\postinst"),
        @('./prerm', '0755', "$pk\deb\prerm"),
        @('./postrm', '0755', "$pk\deb\postrm")
    ) "$work\control.tar.gz"
    & $archive $data "$work\data.tar.gz"
    & $lf "2.0`n" "$work\debian-binary"

    $deb = [IO.File]::Create((Join-Path $dist "jonsbo-d34-rs_$($version)_amd64.deb"))
    try {
        $put = { param($s) $b = [Text.Encoding]::ASCII.GetBytes($s); $deb.Write($b, 0, $b.Length) }
        & $put "!<arch>`n"
        foreach ($m in 'debian-binary', 'control.tar.gz', 'data.tar.gz') {
            $bytes = [IO.File]::ReadAllBytes("$work\$m")
            # name(16) mtime(12) uid(6) gid(6) mode(8) size(10) then the 2-byte magic "`" + LF
            & $put ($m.PadRight(16) + '0'.PadRight(12) + '0'.PadRight(6) + '0'.PadRight(6) + '100644'.PadRight(8) + "$($bytes.Length)".PadRight(10) + [char]0x60 + "`n")
            $deb.Write($bytes, 0, $bytes.Length)
            if ($bytes.Length % 2) { & $put "`n" }
        }
    } finally { $deb.Close() }
}

# 7. Checksums for the release page.
Get-ChildItem $dist -File | Where-Object { $_.Extension -in '.msi', '.zip', '.deb', '.gz' } | ForEach-Object {
    "$((Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower())  $($_.Name)"
} | Set-Content (Join-Path $dist 'SHA256SUMS.txt') -Encoding ASCII
Get-ChildItem $dist
