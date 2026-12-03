@echo off
rem Like play.cmd, but everyone on the same Wi-Fi/network can play too.
rem The window shows the address to open on their phone or computer.
call "%~dp0play.cmd" --lan
