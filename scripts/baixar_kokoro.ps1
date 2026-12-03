# Baixa o modelo e as vozes do Kokoro (kokoro-onnx) para fora do OneDrive.
$ErrorActionPreference = 'Stop'
$destino = Join-Path $env:USERPROFILE '.tts-robrun\modelos\kokoro'
$url = 'https://github.com/thewh1teagle/kokoro-onnx/releases/download/model-files-v1.0'
New-Item -ItemType Directory -Force $destino | Out-Null
foreach ($arquivo in 'kokoro-v1.0.onnx', 'voices-v1.0.bin') {
    $alvo = Join-Path $destino $arquivo
    if (Test-Path $alvo) { Write-Host "Já existe: $arquivo"; continue }
    Write-Host "Baixando $arquivo ..."
    $tmp = "$alvo.part"
    Invoke-WebRequest -Uri "$url/$arquivo" -OutFile $tmp -UseBasicParsing
    Move-Item $tmp $alvo
}
Get-ChildItem $destino | Select-Object Name, @{n='MB';e={[math]::Round($_.Length/1MB,1)}}
