@echo off
rem Starts the tray process (one instance, keeps syncing) and opens the Brief window.
start "" "%~dp0brief.exe"
start "" "%~dp0brief-ui.exe"
