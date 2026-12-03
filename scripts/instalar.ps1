# Cria o ambiente Python do tradutor fora do OneDrive e instala as dependências.
$ErrorActionPreference = 'Stop'
$base = Join-Path $env:LOCALAPPDATA 'tts-robrun'
$venv = Join-Path $base 'venv'
$projeto = Split-Path -Parent $PSScriptRoot

New-Item -ItemType Directory -Force $base | Out-Null
if (-not (Test-Path (Join-Path $venv 'Scripts\python.exe'))) {
    Write-Host "Criando ambiente em $venv ..."
    & py -3.12 -m venv $venv
}
$py = Join-Path $venv 'Scripts\python.exe'
& $py -m pip install --upgrade pip
& $py -m pip install -e "$projeto[dev]"
Write-Host "Pronto. Python do projeto: $py"
