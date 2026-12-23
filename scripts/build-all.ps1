# Builds the shim (cargo, release) and the agent jar (javac + jar from a JDK 25).
# Stop a running stack first: Windows keeps authsorter-shim.exe and authsorter-agent.jar locked while they run.
# Usage (PowerShell, from the AuthSorter folder): .\scripts\build-all.ps1
param(
    [string]$JavaHome = $env:JAVA_HOME  # a JDK 25+ (set JAVA_HOME or pass -JavaHome)
)
# Native tools (cargo) write progress to stderr; Windows PowerShell 5.1 would turn that into errors
# under 'Stop', so exit codes are checked explicitly instead.
$ErrorActionPreference = 'Continue'
if (-not $JavaHome) { throw 'Set JAVA_HOME to a JDK 25+ (or pass -JavaHome)' }
$root = (Resolve-Path "$PSScriptRoot\..").Path

cargo build --release --manifest-path "$root\shim\Cargo.toml"
if ($LASTEXITCODE -ne 0) { throw "shim build failed (is the stack still running?)" }

$javac = Join-Path $JavaHome 'bin\javac.exe'
$jar = Join-Path $JavaHome 'bin\jar.exe'
$agent = Join-Path $root 'agent'
$b = Join-Path $agent 'build'
if (Test-Path $b) { Remove-Item -Recurse -Force $b -ErrorAction Stop }
New-Item -ItemType Directory -Force "$b\bridge", "$b\main", "$b\res" | Out-Null
& $javac --release 25 -d "$b\bridge" (Get-ChildItem -Recurse "$agent\src\bridge\java" -Filter *.java | ForEach-Object FullName)
if ($LASTEXITCODE -ne 0) { throw "bridge compile failed" }
& $jar --create --file "$b\res\authsorter-bridge.jar" -C "$b\bridge" .
& $javac --release 25 -d "$b\main" (Get-ChildItem -Recurse "$agent\src\main\java" -Filter *.java | ForEach-Object FullName)
if ($LASTEXITCODE -ne 0) { throw "agent compile failed" }
Copy-Item "$b\res\authsorter-bridge.jar" "$b\main\"
@"
Premain-Class: authsorter.agent.AuthSorterAgent
Agent-Class: authsorter.agent.AuthSorterAgent
Can-Redefine-Classes: false
Can-Retransform-Classes: false
Implementation-Title: AuthSorter agent (PoC)
"@ | Set-Content -Encoding ascii "$b\MANIFEST.MF"
& $jar --create --file "$b\authsorter-agent.jar" --manifest "$b\MANIFEST.MF" -C "$b\main" .
if ($LASTEXITCODE -ne 0) { throw "agent jar failed" }
Write-Host "built $root\shim\target\release\authsorter-shim.exe and $b\authsorter-agent.jar"
