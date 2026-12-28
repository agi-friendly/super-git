@echo off
setlocal
py -3 -I -B "%~dp0changes-practice\launcher.py" %*
exit /b %errorlevel%
