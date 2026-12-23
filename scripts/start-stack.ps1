# Starts the full PoC stack for a manual test with a real Bedrock client:
#   Bedrock client --UDP 19134--> Geyser Standalone (floodgate, +skin tap) --> shim :30066 --> Java server :25570 (+agent)
# Usage (PowerShell, from the AuthSorter folder):
#   .\scripts\start-stack.ps1 -Type vanilla
# Each component opens in its own console window. Press Enter here to stop everything.
param(
    [ValidateSet('vanilla','paper','spigot','fabric','neoforge','forge','youer')]
    [string]$Type = 'vanilla',
    [switch]$Diag,  # also load tools/geyser-diag into Geyser and poll the Global API (skin-upload timing)
    [string]$JavaHome = $env:JAVA_HOME  # a JDK 25+ (set JAVA_HOME or pass -JavaHome)
)
$ErrorActionPreference = 'Stop'
if (-not $JavaHome) { throw 'Set JAVA_HOME to a JDK 25+ (or pass -JavaHome)' }
$root = (Resolve-Path "$PSScriptRoot\..").Path
$java = Join-Path $JavaHome 'bin\java.exe'
$run = Join-Path $root 'run'
$srv = Join-Path $root "servers\$Type"
$geyser = Join-Path $root 'servers\geyser'
$agent = "-javaagent:$root\agent\build\authsorter-agent.jar=control=127.0.0.1:30067;secret=$run\authsorter.secret"

if (-not (Select-String -Path (Join-Path $srv 'eula.txt') -Pattern 'eula=true' -Quiet -ErrorAction SilentlyContinue)) {
    throw "Set eula=true in $srv\eula.txt first (Minecraft EULA: https://aka.ms/MinecraftEULA)"
}

switch ($Type) {
    { $_ -in 'vanilla','fabric','youer' } { $args2 = @($agent, '-Xmx2G', '-jar', 'server.jar', 'nogui') }
    { $_ -in 'paper','spigot' }           { $args2 = @($agent, '-Xmx2G', '-jar', 'server.jar', '--nogui') }
    { $_ -in 'neoforge','forge' } {
        # The newest installed version's argument file (its path contains the Forge/NeoForge version).
        $argFile = Get-ChildItem -Path (Join-Path $srv 'libraries\net') -Recurse -Filter 'win_args.txt' | Sort-Object LastWriteTime | Select-Object -Last 1
        if (-not $argFile) { throw "No win_args.txt in $srv (run the $Type installer first)" }
        $args2 = @($agent, '@user_jvm_args.txt', "@$($argFile.FullName)", 'nogui')
    }
}

# First run: create the Floodgate key and the shared secret (the server's agent reads the secret at startup).
$rng = New-Object System.Security.Cryptography.RNGCryptoServiceProvider
$keyFile = Join-Path $run 'key.pem'; $secretFile = Join-Path $run 'authsorter.secret'
if (-not (Test-Path $keyFile)) { $b = New-Object byte[] 16; $rng.GetBytes($b); [IO.File]::WriteAllBytes($keyFile, $b) }
if (-not (Test-Path $secretFile)) { $b = New-Object byte[] 32; $rng.GetBytes($b); [IO.File]::WriteAllText($secretFile, (($b | ForEach-Object { $_.ToString('x2') }) -join '')) }

$shimExe = Join-Path $root 'shim\target\release\authsorter-shim.exe'
$p1 = Start-Process -FilePath $java -ArgumentList $args2 -WorkingDirectory $srv -PassThru
$p2 = Start-Process -FilePath $shimExe -ArgumentList @('--listen','127.0.0.1:30066','--server','127.0.0.1:25570','--control','127.0.0.1:30067','--key','key.pem','--secret','authsorter.secret','--log',"$run\shim-stack.log",'--status',"$run\shim-status.json") -WorkingDirectory $run -PassThru
Copy-Item (Join-Path $run 'key.pem') (Join-Path $geyser 'key.pem') -Force
# Geyser also loads the AuthSorter agent as a skin tap: it reports Geyser's skin upload results to the
# shim, which holds the login (split login, up to 5 s) so the server gets the skin on the first join.
$tap = "-javaagent:$root\agent\build\authsorter-agent.jar=role=geyser;control=127.0.0.1:30067;secret=$run\authsorter.secret"
$gargs = @($tap, '-jar','Geyser-Standalone.jar','--nogui')
if ($Diag) { $gargs = @("-javaagent:$root\tools\geyser-diag\build\geyser-diag.jar") + $gargs }
$p3 = Start-Process -FilePath $java -ArgumentList $gargs -WorkingDirectory $geyser -PassThru

Write-Host "Started: server=$($p1.Id) shim=$($p2.Id) geyser=$($p3.Id)"
Write-Host "Logs: shim $run\shim-stack.log (appended per run), skin tap status $run\shim-status.json,"
Write-Host "      agents $srv\logs\authsorter-agent.log and $geyser\logs\authsorter-agent.log"
Write-Host "Bedrock client: add server <this PC's IP> port 19134. Press Enter to stop all."
[void][Console]::ReadLine()
foreach ($p in @($p3, $p2, $p1)) { if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force } }
