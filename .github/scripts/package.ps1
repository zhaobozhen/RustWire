#Requires -Version 7.4
[CmdletBinding()]
param([Parameter(Mandatory)][ValidatePattern('^0\.[0-9]+\.[0-9]+$')][string]$Version, [switch]$RequireGoogleDrive)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
. "$PSScriptRoot/notices.ps1"
. "$PSScriptRoot/google-drive.ps1"
$googleMode = Get-DesktopOAuthMode -Required:$RequireGoogleDrive

function Get-Digest([string]$File) {
    (Get-FileHash -LiteralPath $File -Algorithm SHA256).Hash.ToLowerInvariant()
}

function Write-Hashes([string]$Folder, [string[]]$Files) {
    $lines = foreach ($file in $Files) {
        "$(Get-Digest (Join-Path $Folder $file))  $file"
    }
    $lines | Set-Content -LiteralPath (Join-Path $Folder 'SHA256SUMS.txt') -Encoding utf8NoBOM
}

function New-WindowsPackage {
    $target = 'x86_64-pc-windows-msvc'
    $bin = "target/$target/release"
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = '-C target-feature=+crt-static'
    cargo build --workspace --locked --release --target $target
    $digest = Get-Digest "$bin/rustwire-service.exe"
    $env:RUSTWIRE_BUNDLE_SERVICE_SHA256 = $digest
    cargo build --workspace --locked --release --target $target
    if ((Get-Digest "$bin/rustwire-service.exe") -ne $digest) { throw 'Service changed after binding' }

    # A new, explicit allowlist. Never package the workspace or a used Library.
    $stage = (New-Item -ItemType Directory -Path "$work/portable").FullName
    $programs = [ordered]@{
        'RustWire.exe' = 'rustwire-desktop.exe'
        'RustWire-CLI.exe' = 'rustwire.exe'
        'RustWire-Service.exe' = 'rustwire-service.exe'
    }
    foreach ($file in $programs.Keys) {
        Copy-Item -LiteralPath "$bin/$($programs[$file])" -Destination "$stage/$file"
    }
    Assert-DesktopOAuth "$stage/RustWire.exe" $googleMode
    if ((Get-Digest "$stage/RustWire-Service.exe") -ne $digest) { throw 'Wrong service staged' }
    $guide = Get-Content docs/QUICKSTART.txt -Raw -Encoding utf8
    if (!$guide.StartsWith("RustWire $Version ")) { throw 'Update docs/QUICKSTART.txt for this version' }
    $guide | Set-Content "$stage/快速开始.txt" -Encoding utf8NoBOM -NoNewline
    Write-Notices $target "$stage/THIRD-PARTY-NOTICES.txt"

    $msi = "$out/$name.msi"
    & "$bin/rustwire-package.exe" $stage $msi
    & "$bin/rustwire-package.exe" $msi

    $files = @($programs.Keys) + @('快速开始.txt', 'THIRD-PARTY-NOTICES.txt')
    Write-Hashes $stage $files
    New-Item -ItemType Directory -Path "$stage/Library" | Out-Null
    $zip = "$out/$name.zip"
    [IO.Compression.ZipFile]::CreateFromDirectory(
        $stage, $zip, [IO.Compression.CompressionLevel]::Optimal, $false, [Text.Encoding]::UTF8
    )
    $archive = [IO.Compression.ZipFile]::OpenRead($zip)
    try {
        $expected = $files + @('SHA256SUMS.txt', 'Library/')
        if (Compare-Object $expected $archive.Entries.FullName -CaseSensitive) { throw 'Unexpected ZIP entries' }
        foreach ($entry in $archive.Entries) {
            if ($entry.FullName -eq 'Library/') {
                if ($entry.Length -ne 0) { throw 'Non-empty Library' }
                continue
            }
            $stream = $entry.Open()
            try { $actual = (Get-FileHash -InputStream $stream -Algorithm SHA256).Hash }
            finally { $stream.Dispose() }
            if ($actual -ne (Get-Digest "$stage/$($entry.Name)")) { throw 'ZIP content mismatch' }
        }
    } finally { $archive.Dispose() }
    Write-Hashes $out @("$name.zip", "$name.msi", 'BUILD-INFO.txt')
}

function New-MacPackage {
    $target = 'aarch64-apple-darwin'
    cargo build --workspace --release --locked
    $bin = 'target/release'
    $notices = "$work/THIRD-PARTY-NOTICES.txt"
    Write-Notices $target $notices
    $app = "$work/RustWire.app"
    & "$bin/rustwire-package" --macos-app $bin $app docs/MAC_QUICKSTART.txt $notices
    Assert-DesktopOAuth "$app/Contents/MacOS/rustwire-desktop" $googleMode
    & "$bin/rustwire-package" --macos-dmg $bin "$out/$name.dmg" docs/MAC_QUICKSTART.txt $notices

    # Actions' artifact wrapper does not preserve execute bits. Ship a real ZIP.
    $zip = "$out/$name.zip"
    # Set the ZIP UTF-8 flag for 快速开始.txt, including on non-Apple readers.
    [IO.Compression.ZipFile]::CreateFromDirectory(
        $app, $zip, [IO.Compression.CompressionLevel]::Optimal, $true, [Text.Encoding]::UTF8
    )
    /usr/bin/ditto -x -k $zip "$work/expanded"
    $unpacked = "$work/expanded/RustWire.app"
    /usr/bin/diff -r $app $unpacked
    /bin/test -x "$unpacked/Contents/MacOS/rustwire-desktop"
    Write-Hashes $out @("$name.zip", "$name.dmg", 'BUILD-INFO.txt')
}

$commit = git rev-parse HEAD
$hostLine = (rustc -Vv) -match '^host: '
switch ($hostLine) {
    'host: aarch64-apple-darwin' { $platform = 'macos-arm64' }
    'host: x86_64-pc-windows-msvc' { $platform = 'windows-x64' }
    default { throw "Unsupported native toolchain: $hostLine" }
}
$versions = @( (cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json).packages.version | Sort-Object -Unique )
if ($versions.Count -ne 1 -or $versions[0] -ne $Version) { throw 'Workspace version mismatch' }
$name = "RustWire-$Version-$platform"
$out = (New-Item -ItemType Directory -Path 'dist/ci').FullName
$work = [IO.Directory]::CreateTempSubdirectory('rustwire-package-')
try {
    @($name, "commit=$commit", "compiler=$(rustc -V)", 'profile=release', 'publisher-signature=none', "google-drive=$googleMode") |
        Set-Content -LiteralPath "$out/BUILD-INFO.txt" -Encoding utf8NoBOM
    if ($IsWindows) { New-WindowsPackage } else { New-MacPackage }
    Get-Content "$out/SHA256SUMS.txt"
} finally {
    $work.Delete($true)
}
