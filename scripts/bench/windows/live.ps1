# Record a short interval on a running checker without changing its executable.
param(
    [Parameter(Mandatory)][int]$ProcessId,
    [Parameter(Mandatory)][string]$Checker,
    [Parameter(Mandatory)][string]$Symbols,
    [Parameter(Mandatory)][string]$Directory,
    [ValidateRange(100, 30000)][int]$Milliseconds = 8000,
    [string]$Collector = "$PSScriptRoot\live.exe"
)
$ErrorActionPreference = 'Stop'
$image = (Resolve-Path -LiteralPath $Checker).Path
$probe = (Resolve-Path -LiteralPath $Collector).Path
$digest = (Get-FileHash -LiteralPath $image).Hash.ToLowerInvariant()
$pdb = (Get-FileHash -LiteralPath $Symbols).Hash
$dir = New-Item -ItemType Directory -Path $Directory
$proc = Get-Process -Id $ProcessId
$exe = $proc.MainModule
if ($exe.FileName -ne $image) { throw 'The PID does not match the requested checker' }
$threads = ($proc.Threads | ForEach-Object { $_.Id } | Sort-Object) -join ' '
$control = "$ProcessId $Milliseconds $($exe.BaseAddress.ToInt64()) $($exe.ModuleMemorySize) $threads"
Push-Location -LiteralPath $dir.FullName
try {
    $utc = [DateTime]::UtcNow.ToString('o')
    $before = $proc.CPU
    $control | & $probe
    if ($LASTEXITCODE) { throw "ETW recording failed ($LASTEXITCODE)" }
    $proc.Refresh()
    $after = ($proc.Threads | ForEach-Object { $_.Id } | Sort-Object) -join ' '
    if ($proc.HasExited -or $threads -ne $after) { throw 'Thread set changed during recording' }
    [pscustomobject]@{
        name = 'Live checker'
        pid = $ProcessId
        utc = $utc
        checker_sha256 = $digest
        symbols = $pdb
        threads = $proc.Threads.Count
        cpu = $proc.CPU - $before
        ws = $proc.WorkingSet64
    } | ConvertTo-Json | Set-Content -Encoding ascii 'slice.json'
} finally {
    Pop-Location
}
