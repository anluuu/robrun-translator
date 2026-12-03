@echo off
rem Starts the Rust version of the translator (dev build).
cd /d "%~dp0" || (echo Nao consegui entrar na pasta do programa. & pause & exit /b 1)
powershell -NoProfile -ExecutionPolicy Bypass -Command ". .\scripts\rust-env.ps1; & \"$env:CARGO_TARGET_DIR\release\rrt-app.exe\"; exit $LASTEXITCODE"
if errorlevel 1 pause
