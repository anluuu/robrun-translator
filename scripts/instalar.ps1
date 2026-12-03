# Cria o ambiente Python do tradutor fora do OneDrive e instala as dependências.
# Depois rode scripts\baixar_modelos.ps1 para baixar os modelos.
$ErrorActionPreference = 'Stop'
$base = Join-Path $env:USERPROFILE '.tts-robrun'
$venv = Join-Path $base 'venv'
$projeto = Split-Path -Parent $PSScriptRoot

function Invoke-Passo([string]$descricao, [scriptblock]$comando) {
    & $comando
    if ($LASTEXITCODE -ne 0) { throw "Falhou: $descricao (código $LASTEXITCODE)" }
}

New-Item -ItemType Directory -Force $base | Out-Null
if (-not (Test-Path (Join-Path $venv 'Scripts\python.exe'))) {
    Write-Host "Criando ambiente em $venv ..."
    Invoke-Passo 'criar venv (precisa do Python 3.12: winget install Python.Python.3.12)' { & py -3.12 -m venv $venv }
}
$py = Join-Path $venv 'Scripts\python.exe'
Invoke-Passo 'atualizar pip' { & $py -m pip install --upgrade pip }
Invoke-Passo 'instalar dependências' { & $py -m pip install -e "$projeto[dev]" }
# kokoro-onnx e faster-whisper dependem de "onnxruntime" (CPU), que conflita com o onnxruntime-gpu.
& $py -m pip uninstall -y onnxruntime
Invoke-Passo 'reinstalar onnxruntime-gpu' { & $py -m pip install --force-reinstall --no-deps "onnxruntime-gpu==1.22.*" }
Write-Host "Pronto. Python do projeto: $py"
Write-Host "Próximo passo: scripts\baixar_modelos.ps1"
