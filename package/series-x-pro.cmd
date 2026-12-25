@echo off
rem A Series X with the settings of a PS5 Pro: for cards with 12 GB or more.
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0bin\launch.ps1" -Pro %*
pause
