@echo off
setlocal
py -3 -I -B "%~dp0organizer.py" organizer %*
exit /b %errorlevel%
