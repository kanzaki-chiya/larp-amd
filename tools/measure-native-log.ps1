# Report-window statistics for matched high-draw stretches of a Series S run.
param([Parameter(Mandatory)][string[]]$Path, [int]$MinDraws = 8000, [int]$MaxDraws = 15000)
$ErrorActionPreference = 'Stop'
function Percentile($values, [double]$share) {
    $sorted = @($values | Sort-Object)
    $sorted[[math]::Max(0, [math]::Ceiling($sorted.Count * $share) - 1)]
}
foreach ($file in $Path) {
    $timing = $null
    $rows = @(foreach ($line in Get-Content -LiteralPath $file) {
        if ($line -match 'times between presents over \d+ frames:.*?99th ([\d.]+),.*?change from one to the next:.*?95th percentile ([\d.]+)') {
            $timing = @([double]$Matches[1], [double]$Matches[2])
        } elseif ($line -match '([\d.]+) fps, [\d.]+ ms/frame \(([\d.]+) ms preparing:.*? (\d+) draws/frame') {
            $draws = [int]$Matches[3]
            if ($timing -and $draws -ge $MinDraws -and $draws -le $MaxDraws) {
                [pscustomobject]@{ FPS = [double]$Matches[1]; Prep = [double]$Matches[2]; Jit95 = $timing[1]; Frame99 = $timing[0] }
            }
            $timing = $null
        }
    })
    if (!$rows.Count) { Write-Warning "No paired frame reports for $MinDraws–$MaxDraws draws in $file"; continue }
    [pscustomobject]@{
        Log = Split-Path -Leaf $file
        Reports = $rows.Count
        NativeFPSMedian = Percentile $rows.FPS 0.5
        PreparingMedianMs = Percentile $rows.Prep 0.5
        PreparingP95Ms = Percentile $rows.Prep 0.95
        Jit95MedianMs = Percentile $rows.Jit95 0.5
        FrameP99MedianMs = Percentile $rows.Frame99 0.5
    }
}
