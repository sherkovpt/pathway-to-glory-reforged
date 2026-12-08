@echo off
rem Pathway to Glory: Reforged - setup launcher (pick game files, build, HD textures, play).
start "PTG Reforged Launcher" /min powershell.exe -NoProfile -ExecutionPolicy Bypass -STA -File "%~dp0tools\launcher\launcher.ps1"
