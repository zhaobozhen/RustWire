# Use only normal dependencies of shipped binaries for this platform.
function Write-Notices([string]$Target, [string]$Destination) {
    $roots = @('-p', 'rustwire-ui')
    if ($Target -eq 'x86_64-pc-windows-msvc') {
        $roots += @('-p', 'rustwire-service', '-p', 'rustwire-glasswire')
    }
    $metadata = cargo metadata --locked --format-version 1 --filter-platform $Target | ConvertFrom-Json -AsHashtable
    $graph = cargo tree --locked --offline --color never --target $Target @roots --edges normal --prefix none --format '{p}'
    $catalog = @{}
    foreach ($pkg in $metadata.packages) {
        if ($pkg.source) { $catalog["$($pkg.name) v$($pkg.version)"] = $pkg }
    }
    $used = foreach ($line in $graph) {
        if (!$line.Trim() -or $line -match '^rustwire-[a-z]+ v') { continue }
        if ($line -notmatch '^(\S+ v\S+)' -or !$catalog.ContainsKey($Matches[1])) {
            throw "Unresolved package in cargo tree: $line"
        }
        $Matches[1]
    }
    $texts = [ordered]@{}
    $lines = foreach ($id in ($used | Sort-Object -Unique)) {
        $pkg = $catalog[$id]
        $dir = Split-Path -LiteralPath $pkg.manifest_path
        $files = Get-ChildItem -LiteralPath $dir -File |
            Where-Object { $_.Name -match '^(licen[cs]e|notice|copyright|copying|unlicense)([._-]|$)' } |
            Sort-Object Name
        if (!$pkg.license -and !$files) { throw "No license declaration for $id" }
        $refs = foreach ($file in $files) {
            if ($file.LinkType) { throw "Unexpected symlink for $id" }
            $body = [IO.File]::ReadAllText($file.FullName).Trim()
            if (!$body) { continue }
            if (!$texts.Contains($body)) { $texts[$body] = $texts.Count + 1 }
            "[$($texts[$body])]"
        }
        $source = "https://crates.io/crates/$($pkg.name)/$($pkg.version)"
        if (!$refs) { Write-Warning "$id lacks a top-level license text. Review $source before distribution." }
        "$id  $($pkg.license)  $source  $($refs -join ' ')"
    }
    if (!$lines -or !$texts.Count) { throw 'No dependency notices found' }
    $output = @(
        "RustWire third-party notices ($Target)"
        "Normal dependencies from Cargo.lock. References point to license and notice files supplied by the crates."
        $lines
        foreach ($item in $texts.GetEnumerator()) { ''; "[$($item.Value)]"; $item.Key }
        Get-Content -Raw -Encoding utf8 docs/IP_GEOLOCATION.txt
    )
    $output | Set-Content -LiteralPath $Destination -Encoding utf8NoBOM
}
