@echo off
rem A Series X with the settings of a PS5 Pro: for cards with 12 GB or more.
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0bin\launch.ps1" -Pro -Set "LARP_ASYNC_COMPUTE=1;LARP_TITLE_ORDERS_QUEUES=1;LARP_JOIN_SENDS=1" %*
pause
