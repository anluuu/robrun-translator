# Converte o Opus-MT (Marian) PT→EN para CTranslate2 int8.
# Usa um venv temporário com transformers+torch (CPU) que é apagado no final;
# o app em si continua sem PyTorch.
param([string]$Modelo = 'Helsinki-NLP/opus-mt-ROMANCE-en')
$ErrorActionPreference = 'Stop'
$destino = Join-Path $env:LOCALAPPDATA 'tts-robrun\modelos\opus-mt-ROMANCE-en-ct2'
$tmp = Join-Path $env:TEMP 'tts-robrun-conv'
if (Test-Path (Join-Path $destino 'model.bin')) { Write-Host "Já convertido em $destino"; exit 0 }

& py -3.12 -m venv $tmp
$py = Join-Path $tmp 'Scripts\python.exe'
try {
    & $py -m pip install --quiet --upgrade pip
    & $py -m pip install --quiet torch --index-url https://download.pytorch.org/whl/cpu
    & $py -m pip install --quiet transformers sentencepiece ctranslate2
    $env:HF_HOME = Join-Path $env:LOCALAPPDATA 'tts-robrun\hf'
    & (Join-Path $tmp 'Scripts\ct2-transformers-converter.exe') --model $Modelo --output_dir $destino --quantization int8 --copy_files source.spm target.spm --force
    if ($LASTEXITCODE -ne 0) { throw "conversão falhou ($LASTEXITCODE)" }
    Write-Host "Convertido em $destino"
}
finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
