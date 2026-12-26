@echo off
rem The game sees an Xbox Series X: for cards with more than 8 GB.
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0bin\launch.ps1" -Set "LARP_ASYNC_COMPUTE=1;LARP_TITLE_ORDERS_QUEUES=1;LARP_JOIN_SENDS=1" %*
pause
