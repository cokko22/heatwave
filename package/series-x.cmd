@echo off
rem The game sees an Xbox Series X: for cards with more than 8 GB.
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0bin\launch.ps1" %*
pause
