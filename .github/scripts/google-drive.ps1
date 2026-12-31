# Only installed-app client values belong in a distributed desktop binary.
# Never log the configured values or put them on the command line.
function Get-DesktopOAuthMode([switch]$Required) {
    $id = $env:RUSTWIRE_GOOGLE_CLIENT_ID
    $secret = $env:RUSTWIRE_GOOGLE_CLIENT_SECRET
    if (!$Required -and !$id -and !$secret) { return 'manual' }
    if ($id -cnotmatch '\A[a-zA-Z0-9-]{1,199}\.apps\.googleusercontent\.com\z' -or
        $secret -cnotmatch '\A[!-~]{1,512}\z') {
        throw 'Expected a Google desktop OAuth client ID and secret. Check the main branch packaging secrets or opt out of bundling.'
    }
    return 'bundled'
}

function Assert-DesktopOAuth([string]$Executable, [string]$Mode) {
    if ($Mode -ne 'bundled') { return }
    # Check the staged executable, not the build environment. The overlap
    # also covers constants split across a read boundary.
    $reader = [IO.File]::OpenRead($Executable)
    try {
        $buffer = [byte[]]::new(1MB)
        $tail = ''
        $idFound = $secretFound = $false
        while (($count = $reader.Read($buffer, 0, $buffer.Length)) -gt 0) {
            $chunk = $tail + [Text.Encoding]::ASCII.GetString($buffer, 0, $count)
            $idFound = $idFound -or $chunk.Contains($env:RUSTWIRE_GOOGLE_CLIENT_ID)
            $secretFound = $secretFound -or $chunk.Contains($env:RUSTWIRE_GOOGLE_CLIENT_SECRET)
            if ($idFound -and $secretFound) { return }
            $tail = $chunk.Substring([Math]::Max(0, $chunk.Length - 512))
        }
        throw 'Staged desktop executable lacks the requested Google desktop client.'
    } finally { $reader.Dispose() }
}
