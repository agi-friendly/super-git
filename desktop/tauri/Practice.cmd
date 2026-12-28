@echo off
setlocal
py -3 -I -B "%~dp0practice.py" %*
exit /b %errorlevel%
