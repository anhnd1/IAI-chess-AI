<#
.SYNOPSIS
  Rates Andy against Stockfish at fixed strength levels (UCI_LimitStrength + UCI_Elo).

.DESCRIPTION
  Plays a gauntlet: Andy against each Stockfish level, every opening twice with colors
  swapped, Andy's own book off. Stockfish's UCI_Elo (1320-3190) is calibrated to
  CCRL Blitz ratings at a 60+0.6 time control, so keep that time control for a rating.
  Andy's rating from one level: level - 400 * log10(1/score - 1); use levels where
  Andy scores between 20% and 80%.

  Development tool only: Andy and the app never use Stockfish.

.EXAMPLE
  tools\gauntlet.ps1 -Andy D:\tools\andy\andy-base.exe -Levels 2100,2400,2700 -Rounds 50
#>
param(
    [string]$Andy = "D:\tools\andy\andy-base.exe",
    [string]$Stockfish = "D:\tools\stockfish\stockfish.exe",
    [string]$Fastchess = "D:\tools\fastchess\fastchess-windows-x86-64\fastchess.exe",
    [string]$Openings = "D:\tools\openings\8moves_v3.pgn",
    [int[]]$Levels = @(2100, 2400, 2700),
    # Game pairs per level (each pair = one opening, both colors).
    [int]$Rounds = 50,
    [string]$Tc = "60+0.6",
    [int]$Concurrency = 5,
    [string]$Out = "D:\tools\results"
)

$ErrorActionPreference = "Stop"
New-Item -ItemType Directory -Force $Out | Out-Null
$stamp = Get-Date -Format "yyyyMMdd-HHmmss"
$name = [IO.Path]::GetFileNameWithoutExtension($Andy)

$fcArgs = @(
    "-engine", "cmd=$Andy", "name=$name", "option.OwnBook=false", "option.Hash=64"
)
foreach ($level in $Levels) {
    $fcArgs += @(
        "-engine", "cmd=$Stockfish", "name=sf$level",
        "option.UCI_LimitStrength=true", "option.UCI_Elo=$level",
        "option.Threads=1", "option.Hash=16"
    )
}
$fcArgs += @(
    "-tournament", "gauntlet", "-seeds", "1",
    "-each", "proto=uci", "tc=$Tc",
    "-openings", "file=$Openings", "format=pgn", "order=random",
    "-rounds", "$Rounds", "-games", "2", "-repeat",
    "-concurrency", "$Concurrency", "-recover",
    "-resign", "movecount=3", "score=1000", "twosided=true",
    "-draw", "movenumber=40", "movecount=8", "score=10",
    "-ratinginterval", "20",
    "-pgnout", "file=$Out\gauntlet-$name-$stamp.pgn"
)

# fastchess writes its resume state (config.json) to the working directory.
Push-Location $Out
try {
    & $Fastchess @fcArgs 2>&1 | Tee-Object -FilePath "$Out\gauntlet-$name-$stamp.log"
} finally {
    Pop-Location
}
