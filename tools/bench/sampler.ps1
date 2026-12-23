# Samples CPU time and memory of labelled processes once per interval.
# Reads label=pid,pid,... lines from $PidFile on every tick (the orchestrator rewrites it as processes come and go)
# and prints CSV: epochMs,label,pid,cpuSeconds,workingSetBytes,privateBytes
param(
  [Parameter(Mandatory = $true)][string]$PidFile,
  [int]$IntervalMs = 1000
)
$ErrorActionPreference = 'SilentlyContinue'
[Console]::Out.AutoFlush = $true
while ($true) {
  $now = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
  if (Test-Path $PidFile) {
    foreach ($line in Get-Content $PidFile) {
      if ($line -notmatch '^([^=]+)=(.*)$') { continue }
      $label = $Matches[1]
      foreach ($id in ($Matches[2] -split ',')) {
        if (-not $id) { continue }
        $p = Get-Process -Id ([int]$id)
        if ($p) {
          [Console]::Out.WriteLine("$now,$label,$id,$($p.TotalProcessorTime.TotalSeconds),$($p.WorkingSet64),$($p.PrivateMemorySize64)")
        }
      }
    }
  }
  Start-Sleep -Milliseconds $IntervalMs
}
