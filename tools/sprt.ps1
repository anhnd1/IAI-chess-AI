<#
.SYNOPSIS
  SPRT match: is the patched Andy stronger than the baseline?

.DESCRIPTION
  Plays the two builds against each other from balanced openings, every opening twice
  with colors swapped and the own book off, until the sequential probability ratio
  test accepts H1 (the change gains at least Elo1: keep it) or H0 (it gains Elo0 at
  most: drop it). Use Elo0=0 Elo1=5 for gains (Elo1=10 early on) and Elo0=-5 Elo1=0
  for simplifications.

.EXAMPLE
  tools\sprt.ps1 -Dev D:\tools\andy\andy-dev.exe -Base D:\tools\andy\andy-base.exe
#>
param(
    [string]$Dev = "D:\tools\andy\andy-dev.exe",
    [string]$Base = "D:\tools\andy\andy-base.exe",
    [string]$Fastchess = "D:\tools\fastchess\fastchess-windows-x86-64\fastchess.exe",
    [string]$Openings = "D:\tools\openings\8moves_v3.pgn",
    [double]$Elo0 = 0,
    [double]$Elo1 = 5,
    [string]$Tc = "10+0.1",
    [int]$Concurrency = 10,
    [int]$MaxRounds = 20000,
    [string]$Out = "D:\tools\results"
)

$ErrorActionPreference = "Stop"
New-Item -ItemType Directory -Force $Out | Out-Null
$stamp = Get-Date -Format "yyyyMMdd-HHmmss"

$fcArgs = @(
    "-engine", "cmd=$Dev", "name=dev",
    "-engine", "cmd=$Base", "name=base",
    "-each", "proto=uci", "tc=$Tc", "option.OwnBook=false", "option.Hash=16",
    "-openings", "file=$Openings", "format=pgn", "order=random",
    "-rounds", "$MaxRounds", "-games", "2", "-repeat",
    "-concurrency", "$Concurrency", "-recover",
    "-sprt", "elo0=$Elo0", "elo1=$Elo1", "alpha=0.05", "beta=0.05", "model=logistic",
    "-report", "penta=true",
    "-ratinginterval", "50",
    "-pgnout", "file=$Out\sprt-$stamp.pgn"
)

# fastchess writes its resume state (config.json) to the working directory.
Push-Location $Out
try {
    & $Fastchess @fcArgs 2>&1 | Tee-Object -FilePath "$Out\sprt-$stamp.log"
} finally {
    Pop-Location
}
