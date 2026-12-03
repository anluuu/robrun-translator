@echo off
rem Inicia o tradutor de voz PT-EN. Argumentos extras sao repassados (ex.: --listar-dispositivos).
cd /d "%~dp0"
chcp 65001 >nul
set PYTHONUTF8=1
set HF_HOME=%LOCALAPPDATA%\tts-robrun\hf
set HF_HUB_OFFLINE=1
"%LOCALAPPDATA%\tts-robrun\venv\Scripts\python.exe" -m tradutor %*
if errorlevel 1 pause
