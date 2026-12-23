# Polls the GeyserMC Global API for one XUID and logs each change of the stored skin with a timestamp.
# Used with start-stack.ps1 -Diag to measure upload time (Geyser starts the upload -> API returns the skin).
# Usage: .\scripts\skin-poll.ps1 -Xuid 2535400000001234   (Ctrl-C to stop; also written to run\skin-poll.log)
param(
    [Parameter(Mandatory = $true)][string]$Xuid,
    [double]$IntervalSeconds = 1
)
$log = Join-Path (Resolve-Path "$PSScriptRoot\..").Path 'run\skin-poll.log'
$last = $null
while ($true) {
    $t = Get-Date -Format 'HH:mm:ss.fff'
    try {
        $body = (Invoke-WebRequest -UseBasicParsing -TimeoutSec 5 "https://api.geysermc.org/v2/skin/$Xuid").Content
    } catch {
        $body = "ERROR $($_.Exception.Message)"
    }
    if ($body -ne $last) {
        $summary = if ($body -eq '{}') { 'empty' } elseif ($body -match '"texture_id"\s*:\s*"([0-9a-f]+)"') { "texture_id=$($Matches[1])" } else { "changed ($($body.Length) bytes)" }
        if ($body -match '"last_update"\s*:\s*(\d+)') { $summary += " last_update=$($Matches[1])" }
        $line = "$t $summary"
        Write-Host $line
        Add-Content -Path $log -Value $line
        $last = $body
    }
    Start-Sleep -Milliseconds ([int]($IntervalSeconds * 1000))
}
