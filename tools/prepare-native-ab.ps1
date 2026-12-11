# Prepare a side-by-side copy of the amd-4.6.1 package, including its save data.
param(
    [Parameter(Mandatory)][string]$Package,
    [Parameter(Mandatory)][string]$Destination,
    [string]$Executable = (Join-Path $PSScriptRoot '../target/native-opt/larp.exe')
)
$ErrorActionPreference = 'Stop'
$Package = (Resolve-Path -LiteralPath $Package).Path
$Executable = (Resolve-Path -LiteralPath $Executable).Path
$Destination = [IO.Path]::GetFullPath($Destination)
if ((Test-Path -LiteralPath $Destination) -or $Destination.StartsWith("$Package\", [StringComparison]::OrdinalIgnoreCase)) {
    throw 'Choose a new folder outside the release package.'
}
$launch = Get-Content -LiteralPath (Join-Path $Package 'bin/launch.ps1') -Raw
function Replace-Line([string]$old, [string]$new) {
    if ([regex]::Matches($script:launch, [regex]::Escape($old)).Count -ne 1) {
        throw "Unexpected release launcher at $old"
    }
    $script:launch = $script:launch.Replace($old, $new)
}
Replace-Line 'param([switch]$Intro, [switch]$SeriesS)' @'
param([switch]$Intro, [switch]$SeriesS, [switch]$Stock, [ValidateRange(5,8)][int]$Workers = 6,
      [ValidateSet('hybrid','fast','free','title')][string]$Cores, [switch]$ShowSettings)
'@
Replace-Line "-notin 'fast', 'free', 'title'" "-notin 'hybrid', 'fast', 'free', 'title'"
Replace-Line 'cpu_cores is fast, free or title' 'cpu_cores is hybrid, fast, free or title'
Replace-Line 'Get-ChildItem env:LARP_* | ForEach-Object' @'
Get-ChildItem env:LARP_* | Where-Object { $_.Name -notin 'LARP_OPT_BARRIER_MERGE','LARP_OPT_SUBRENDER_SHARDS','LARP_OPT_SUBMIT_TABLES','LARP_OPT_REGIONS_FAST','LARP_OPT_DRAW_SCRATCH','LARP_OPT_HOT_FLAGS','LARP_OPT_SHADOW_RCU','LARP_OPT_BIND_ELISION','LARP_OPT_SHAPE_HASH','LARP_OPT_DSP_SIMD','LARP_OPT_SAFECOPY_AVX2','LARP_OPT_HEAPFEED_COALESCE','LARP_OPT_BYTEVIEW_CACHE','LARP_OPT_DRAW_FASTPATH','LARP_OPT_LOCKFREE_HOT','LARP_OPT_RT_COMPACT','LARP_OPT_COALESCE_SENDS','LARP_OPT_FENCE_WAIT','LARP_HEAP_GAP','LARP_DENORMALS','LARP_DRAW_SCALE','LARP_CROWD_DENSITY','LARP_TRAFFIC_DENSITY','LARP_HYBRID_BG_E','LARP_DSP_CONVOLVE','LARP_INPUT_SCRIPT','LARP_MIMALLOC','LARP_KEPT_MIPS_MB','LARP_HYBRID_RECORDING_MASK','LARP_HOST_FLOAT','LARP_HOST_NVIDIA','LARP_XESS_FG','LARP_XESS_PLUGIN','LARP_XESS_PLUGIN_WAIT_MS','LARP_EVEN_PACING' } | ForEach-Object
'@
Replace-Line 'if ($opt[''cpu_cores''] -ne ''fast'') { $env:LARP_CORES = $opt[''cpu_cores''] }' @'
$env:LARP_CORES = if ($Cores) { $Cores } elseif ($Stock) { 'free' } else { $opt['cpu_cores'] }
if (-not $env:LARP_EVEN_PACING) { $env:LARP_EVEN_PACING = '1' }
$env:LARP_SUBRENDER_WORKERS = "$Workers"
$program = if ($Stock) { 'larp.exe' } else { 'larp-native.exe' }
'@
Replace-Line '$logs = Join-Path $here ''logs''' @'
if ($ShowSettings) {
    Write-Output "binary=$program cores=$env:LARP_CORES workers=$env:LARP_SUBRENDER_WORKERS pacing=$env:LARP_EVEN_PACING gpu_debug=$($opt['gpu_debug']) cache=$env:LARP_CACHE_DIR data=$env:LARP_DATA_DIR"
    return
}
$logs = Join-Path $here 'logs'
'@
Replace-Line "(Join-Path `$bin 'larp.exe') -ArgumentList" '(Join-Path $bin $program) -ArgumentList'
Replace-Line 'Write-Host "exit $($p.ExitCode)"' @'
$archive = "$(Get-Date -Format yyyyMMdd-HHmmss)-$program-$env:LARP_CORES-w$Workers.log"
Copy-Item -LiteralPath $log -Destination (Join-Path $logs $archive)
Write-Host "exit $($p.ExitCode), log $archive"
'@
$options = Get-Content -LiteralPath (Join-Path $Package 'options.ini') -Raw
$options = $options -replace '(?m)^gpu_debug\s*=.*$', 'gpu_debug = off' -replace '(?m)^cpu_cores\s*=.*$', 'cpu_cores = hybrid'
New-Item -ItemType Directory -Path $Destination | Out-Null
foreach ($name in 'bin','data','game-dir.txt','bindings.ini','series-s.cmd') {
    Copy-Item -LiteralPath (Join-Path $Package $name) -Destination $Destination -Recurse
}
$bin = Join-Path $Destination 'bin'
Copy-Item -LiteralPath (Join-Path $bin 'larp.exe') -Destination (Join-Path $bin 'larp.exe.bak')
Copy-Item -LiteralPath $Executable -Destination (Join-Path $bin 'larp-native.exe')
Set-Content -LiteralPath (Join-Path $Destination 'options.ini') -Value $options -Encoding utf8
[System.IO.File]::WriteAllText((Join-Path $bin 'launch.ps1'), $launch, [System.Text.UTF8Encoding]::new($true))
