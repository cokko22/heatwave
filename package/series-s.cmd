@echo off
rem The game sees an Xbox Series S: for cards of 8 GB or less.
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0bin\launch.ps1" -SeriesS -Log play-new.log -Set "LARP_UPSCALER=fsr;LARP_UPSCALER_SCALE=quality;LARP_FSR_VERSION=4.1;LARP_SHARPENING=off;LARP_WORLD_FPS=60;LARP_ASYNC_COMPUTE=1;LARP_TITLE_ORDERS_QUEUES=1;LARP_JOIN_SENDS=1;LARP_GATHER_DRAWS=0" %*
pause
