#Requires -Version 7.2
# Maintainer only. Input: https://registry.npmjs.org/flag-icons/-/flag-icons-7.10.0.tgz
param([Parameter(Mandatory)][string]$Archive)
$ErrorActionPreference = 'Stop'
if ((Get-FileHash -LiteralPath $Archive).Hash -ne 'C2D5C433157B9ACC4B712559AD4333405F781D77BE14925E787A8E5885D1872B') {
    throw 'Expected the pinned flag-icons 7.10.0 archive'
}
$ui = Join-Path $PSScriptRoot '../../crates/rustwire-ui'
$codes = Get-Content "$ui/src/connections/map/places.tsv" | ForEach-Object { $_.Split("`t")[0] } |
    Where-Object { $_ -cmatch '^[A-Z]{2}$' } | Sort-Object
# Extract only the pinned upstream directory into the ignored build area.
$stage = Join-Path $PSScriptRoot '../../target/flag-icons-7.10.0'
New-Item -ItemType Directory -Force $stage | Out-Null
tar -xf $Archive -C $stage package/flags/4x3
if ($LASTEXITCODE) { throw 'Could not extract flag-icons' }
$flags = [ordered]@{}
foreach ($code in $codes) {
    $name = $code.ToLowerInvariant()
    $svg = [IO.File]::ReadAllText("$stage/package/flags/4x3/$name.svg")
    if (!$svg.Contains("flag-icons-$name") -or $flags.Contains($code)) { throw "Invalid flag: $code" }
    $flags[$code] = $svg
}
$data = [Text.Encoding]::UTF8.GetBytes(($flags | ConvertTo-Json -Compress))
$buffer = [IO.MemoryStream]::new()
$gzip = [IO.Compression.GZipStream]::new($buffer, [IO.Compression.CompressionLevel]::SmallestSize, $true)
try { $gzip.Write($data, 0, $data.Length) } finally { $gzip.Dispose() }
[IO.File]::WriteAllBytes("$ui/assets/flags.json.gz", $buffer.ToArray())
$buffer.Dispose()
Write-Output "$($flags.Count) flags in assets/flags.json.gz"
