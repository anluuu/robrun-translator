# Baixa tudo o que o tradutor precisa (rode uma vez, com internet, depois do instalar.ps1):
# voz Kokoro (~340MB), Whisper (~1,5GB) e o tradutor do modo 3 (~80MB, convertido localmente).
$ErrorActionPreference = 'Stop'
$base = Join-Path $env:LOCALAPPDATA 'tts-robrun'
$py = Join-Path $base 'venv\Scripts\python.exe'
if (-not (Test-Path $py)) { throw "Rode scripts\instalar.ps1 primeiro." }

& (Join-Path $PSScriptRoot 'baixar_kokoro.ps1')

Write-Host "Baixando o Whisper (modelo do config.toml)..."
$env:HF_HOME = Join-Path $base 'hf'
Remove-Item Env:HF_HUB_OFFLINE -ErrorAction SilentlyContinue
$codigo = @'
import sys
from pathlib import Path
from faster_whisper.utils import download_model
from tradutor.config import carregar_config
c = carregar_config(Path(sys.argv[1]))
for m in sorted({c.modelo_whisper, c.modelo_whisper_modo3}):
    print("  ->", m, download_model(m))
'@
& $py -c $codigo (Join-Path (Split-Path -Parent $PSScriptRoot) 'config.toml')
if ($LASTEXITCODE -ne 0) { throw "falhou ao baixar o Whisper ($LASTEXITCODE)" }

& (Join-Path $PSScriptRoot 'converter_marian.ps1')
Write-Host "Modelos prontos."
