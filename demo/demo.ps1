# SPDX-License-Identifier: GPL-2.0-only
# Démonstration de bout en bout : compile en release, régénère le WAV de
# démonstration à partir de parametres.toml, l'analyse, compare aux
# valeurs attendues et écrit obtenu.txt et obtenu.json.
# Usage (depuis la racine du dépôt ou ce dossier) : pwsh demo/demo.ps1
# Ajoutez -Interface pour ouvrir ensuite l'application sur le WAV.
param([switch]$Interface)
$ErrorActionPreference = "Stop"
# les programmes écrivent en UTF-8 : décoder leur sortie comme telle
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$demo = $PSScriptRoot
$racine = Split-Path $demo -Parent
Set-Location $racine

Write-Host "[1/4] Compilation en release…"
cargo build --release -p tg-cli -p tg-app
if ($LASTEXITCODE -ne 0) { throw "échec de la compilation" }
$ext = if ($IsWindows -or $env:OS -eq "Windows_NT") { ".exe" } else { "" }
$cli = Join-Path $racine "target/release/tg-cli$ext"
$app = Join-Path $racine "target/release/tg-rust$ext"
$wav = "demo/montre_demo.wav"

Write-Host "[2/4] Génération du WAV (paramètres de parametres.toml)…"
& $cli synth --out $wav --sr 44100 --bph 28800 --rate 6.5 --be 0.4 --amp 275 --la 52 --noise 0.02 --duration 30 --seed 2026
if ($LASTEXITCODE -ne 0) { throw "échec de la synthèse" }

Write-Host "[3/4] Analyse : tg-cli analyze montre_demo.wav --la 52"
$texte = & $cli analyze $wav --la 52
$json = & $cli analyze $wav --la 52 --json
$texte | Set-Content -Encoding utf8 (Join-Path $demo "obtenu.txt")
$json | Set-Content -Encoding utf8 (Join-Path $demo "obtenu.json")
$texte | ForEach-Object { Write-Host "    $_" }

Write-Host "[4/4] Comparaison avec attendu.txt…"
$m = ($json | ConvertFrom-Json).measurement
$ok = $true
$controles = @(
    @{ nom = "Cadence (bph)"; obtenu = $m.bph; attendu = 28800; tol = 0 },
    @{ nom = "Marche (s/j)"; obtenu = $m.rate_s_per_day; attendu = 6.5; tol = 0.5 },
    @{ nom = "Beat error (ms)"; obtenu = $m.beat_error_ms; attendu = 0.4; tol = 0.1 },
    @{ nom = "Amplitude (°)"; obtenu = $m.amplitude_deg; attendu = 275; tol = 5 }
)
foreach ($c in $controles) {
    $ecart = [math]::Abs($c.obtenu - $c.attendu)
    $etat = if ($ecart -le $c.tol) { "OK" } else { $ok = $false; "ÉCHEC" }
    Write-Host ("    {0,-16} attendu {1,8}  obtenu {2,10:0.000}  écart {3,7:0.000}  (tolérance {4})  {5}" -f $c.nom, $c.attendu, $c.obtenu, $ecart, $c.tol, $etat)
}
if ($Interface) { Start-Process $app -ArgumentList "`"$wav`"" }
if ($ok) { Write-Host "Démonstration réussie." } else { Write-Host "Démonstration en échec."; exit 1 }
