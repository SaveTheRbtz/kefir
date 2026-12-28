# Record a short interval on a running checker without changing its executable.
param(
    [Parameter(Mandatory)][int]$ProcessId,
    [Parameter(Mandatory)][string]$Checker,
    [Parameter(Mandatory)][string]$Symbols,
    [Parameter(Mandatory)][string]$Directory,
    [ValidateRange(100, 30000)][int]$Milliseconds = 8000,
    [string]$RepairLog,
    [switch]$Stacks,
    [string]$Collector = "$PSScriptRoot\live.exe"
)
$ErrorActionPreference = 'Stop'
$image = (Resolve-Path -LiteralPath $Checker).Path
$probe = (Resolve-Path -LiteralPath $Collector).Path
$digest = (Get-FileHash -LiteralPath $image).Hash.ToLowerInvariant()
$pdb = (Get-FileHash -LiteralPath $Symbols).Hash
$dir = New-Item -ItemType Directory -Path $Directory
$proc = Get-Process -Id $ProcessId
if ($RepairLog) { $RepairLog = (Resolve-Path -LiteralPath $RepairLog).Path }
function Get-RepairAnnotation {
    if (!$RepairLog) { return }
    # Only a hint from this process. Ignore incomplete, stale and closed
    # entries. Other diagnostics may have pushed the marker out of view.
    $line = Get-Content -LiteralPath $RepairLog -Encoding UTF8 -Tail 64 |
        Where-Object { $_.StartsWith("PROOF_REPAIR $ProcessId ") } |
        Select-Object -Last 1
    if ($line -match "^PROOF_REPAIR $ProcessId (\d{1,15}) (\d{1,20}) (.{1,192})$") {
        $ms = [long]$Matches[1]
        if ($ms -ge ([DateTimeOffset]$proc.StartTime).ToUnixTimeMilliseconds() -and
            $ms -le [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()) {
            return $line
        }
    }
}
$exe = $proc.MainModule
if ($exe.FileName -ne $image) { throw 'The PID does not match the requested checker' }
$threads = ($proc.Threads | ForEach-Object { $_.Id } | Sort-Object) -join ' '
$control = "$ProcessId $Milliseconds $($exe.BaseAddress.ToInt64()) $($exe.ModuleMemorySize) $threads"
Push-Location -LiteralPath $dir.FullName
try {
    $marker = Get-RepairAnnotation
    $utc = [DateTime]::UtcNow.ToString('o')
    $before = $proc.CPU
    $options = @()
    if ($Stacks) { $options += '--stacks' }
    $control | & $probe @options
    if ($LASTEXITCODE) { throw "ETW recording failed ($LASTEXITCODE)" }
    $proc.Refresh()
    $after = ($proc.Threads | ForEach-Object { $_.Id } | Sort-Object) -join ' '
    if ($proc.HasExited -or $threads -ne $after) { throw 'Thread set changed during recording' }
    $name = 'Live checker'
    if ($marker -and $marker -ceq (Get-RepairAnnotation)) {
        $fields = $marker -split ' ', 5
        $name = "Repair #$($fields[3]) $($fields[4])"
    }
    $info = [pscustomobject]@{
        name = $name
        pid = $ProcessId
        utc = $utc
        checker_sha256 = $digest
        symbols = $pdb
        threads = $proc.Threads.Count
        stacks = [bool]$Stacks
        cpu = $proc.CPU - $before
        ws = $proc.WorkingSet64
    } | ConvertTo-Json
    [IO.File]::WriteAllText((Join-Path $dir.FullName 'slice.json'), $info)
} finally {
    Pop-Location
}
