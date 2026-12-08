@echo off
rem Pathway to Glory: Reforged - setup launcher (pick game files, build, HD textures, play).
rem Release downloads and built checkouts have Launcher.exe; this file is for a fresh source checkout.
if exist "%~dp0Launcher.exe" (
    start "" "%~dp0Launcher.exe"
) else (
    start "" conhost.exe --headless powershell.exe -NoProfile -ExecutionPolicy Bypass -STA -WindowStyle Hidden -File "%~dp0tools\launcher\launcher.ps1"
)
