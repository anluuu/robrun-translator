@echo off
setlocal
rem Inicia o tradutor de voz PT-EN. Argumentos extras sao repassados (ex.: --listar-dispositivos).
cd /d "%~dp0" 2>nul
if errorlevel 1 (
  echo [ERRO] Nao consegui entrar na pasta do tradutor: "%~dp0"
  echo Abra o iniciar.bat direto da pasta tts-robrun, nao de um atalho de rede ou copia.
  pause
  exit /b 1
)
set "BASE=%LOCALAPPDATA%\tts-robrun"
if not exist "%BASE%\venv\Scripts\python.exe" set "BASE=%USERPROFILE%\AppData\Local\tts-robrun"
if not exist "%BASE%\venv\Scripts\python.exe" set "BASE=C:\Users\luanc\AppData\Local\tts-robrun"
set "PY=%BASE%\venv\Scripts\python.exe"
if not exist "%PY%" (
  echo [ERRO] Nao achei o Python do tradutor.
  echo   procurado em: %PY%
  echo   usuario do Windows: %USERNAME%
  echo   LOCALAPPDATA: %LOCALAPPDATA%
  echo   pasta do bat: %~dp0
  echo Se abriu como administrador com outra conta, abra com duplo clique normal.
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
