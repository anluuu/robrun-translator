@echo off
setlocal
rem Inicia o tradutor de voz PT-EN. Argumentos extras sao repassados (ex.: --listar-dispositivos).
cd /d "%~dp0" 2>nul
if errorlevel 1 (
  echo [ERRO] Nao consegui entrar na pasta do tradutor: "%~dp0"
  pause
  exit /b 1
)
rem Fica fora do AppData: apps da Microsoft Store (como o Claude) gravam o AppData num lugar so deles.
set "BASE=%USERPROFILE%\.tts-robrun"
set "PY=%BASE%\venv\Scripts\python.exe"
if not exist "%PY%" (
  echo [ERRO] Nao achei o Python do tradutor.
  echo   procurado em: %PY%
  echo   pasta do bat: %~dp0
  echo Rode scripts\instalar.ps1 e depois scripts\baixar_modelos.ps1.
  pause
  exit /b 1
)
chcp 65001 >nul
set PYTHONUTF8=1
set "HF_HOME=%BASE%\hf"
set HF_HUB_OFFLINE=1
"%PY%" -m tradutor %*
if errorlevel 1 pause
endlocal
