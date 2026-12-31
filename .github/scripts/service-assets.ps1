#Requires -Version 7.2
# Maintainer tool only. Supply the V2Fly and CompaniesDB archives in docs/IP_GEOLOCATION.txt.
# No network, package installation, user data or runtime dependency.
param([Parameter(Mandatory)][string]$Archives)
$ErrorActionPreference = 'Stop'
$assets = Join-Path $PSScriptRoot '../../crates/rustwire-ui/assets/services'
$archivesByHash = @{
    'domain-list-community' = 'C0709257F623D5FF04AD9CEB7DE8B978EC82FC14F45F08DA9064C8C61F0DA500'
    'companiesdb' = '7F4102DBAEA42A99861E8C40813735D77C66E06AAFC6C7121185E20CD2D7639E'
}
$stage = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString())
foreach ($id in $archivesByHash.Keys) {
    $archive = Join-Path $Archives "$id.tgz"
    if ((Get-FileHash $archive).Hash -ne $archivesByHash[$id]) { throw "Unexpected archive: $id" }
    New-Item -ItemType Directory "$stage/$id" | Out-Null
    tar -xf $archive -C "$stage/$id" --strip-components=1
    if ($LASTEXITCODE) { throw "Cannot extract $id" }
}
# Rust resolves the artwork column to Pictogram constants at compile time.
$count = 0
foreach ($line in Get-Content "$assets/catalog.txt") {
    if ($line.StartsWith('#')) { continue }
    $name, $null, $sources, $rules = $line.Split('|')
    $count++
    $allowed = foreach ($src in $sources.Split(' ')) {
        Get-Content "$stage/domain-list-community/data/$src" | ForEach-Object { ($_ -split '\s+')[0] -replace '^full:', '=' }
    }
    foreach ($rule in $rules.Split(' ')) {
        if ($rule -in $allowed) { continue }
        # Overrides may narrow a reviewed suffix, never widen an exact rule.
        $suffix = $rule.TrimStart('=')
        while ($suffix -notin $allowed -and $suffix.Contains('.')) { $suffix = $suffix.Split('.',2)[1] }
        if ($suffix -notin $allowed) { throw "Unverified rule: $name / $rule" }
    }
}

# Only reviewed company fields; do not assign tracker categories to whole brands.
$t = Get-Content "$stage/companiesdb/dist/trackers.json" -Raw | ConvertFrom-Json -AsHashtable
$c = Get-Content "$stage/companiesdb/dist/companies.json" -Raw | ConvertFrom-Json -AsHashtable
$categories = @{audio_video_player='影音'; site_analytics='网站分析'; email='电子邮件'}
$metadata = foreach ($domain in @(
    'apple.com','baidu.com','bing.com','chatgpt.com','cloudflare.com','facebook.com',
    'github.com','gmail.com','google.com','google-analytics.com','icloud.com','instagram.com',
    'jetbrains.com','microsoft.com','mozilla.org','netflix.com','notion.so','openai.com',
    'qq.com','sentry.io','spotify.com','twitch.tv','ubuntu.com','windowsupdate.com','xiaomi.com','youtube.com'
)) {
    $entry = $t.trackers[$t.trackerDomains[$domain]]
    $company = $c.companies[$entry.companyId].name
    if (!$company) { throw "Company missing: $domain" }
    $category = $categories[$t.categories[[string]$entry.categoryId]]
    "$domain|$company|$category"
}
@('# Adapted from AdGuard CompaniesDB, CC BY-SA 4.0; see docs/IP_GEOLOCATION.txt') + $metadata |
    Set-Content "$assets/companies.txt"
Write-Output "$count services, $($metadata.Count) company entries. Extracted sources: $stage"
