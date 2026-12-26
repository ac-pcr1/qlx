QLX portable. No install, no admin rights, no registry.

RUN
1. Copy the QLX folder to a LOCAL disk (D:\QLX or C:\Users\<you>\QLX). Do not run it from a network share or \\host\C$ path.
2. If the zip came from a download or a share: in PowerShell, in the QLX folder:
     Get-ChildItem -Recurse | Unblock-File
3. Start QLX.exe. First start offers demo shows; the show is data\show.qlx.json and qlx-engine.exe runs on port 8080.

DATA
qlx-data.txt (one line) names the data folder. Default: .\data (beside QLX.exe).
Show, accounts, backups, TLS certificate, server.json and the WebView profile are all in it.
Another folder: edit qlx-data.txt (absolute path), or start with --data=<folder>, or set QLX_DATA.
Window size and position are remembered per Windows account (%APPDATA%\io.wds.qlx.desktop).

OPTIONS
QLX.exe --server=http://host:8080/   open a network server, no local engine
QLX.exe --choose-server              CONNECT page
QLX.exe --data=<folder>              data folder for this run

NEEDS
Windows 10 or 11 x64, WebView2 runtime (in Windows 11 and current Windows 10). Port 8080 free.
Server only, no window: qlx-engine.exe --data=<folder> --port=8080 (browser to http://localhost:8080/).
Update: close QLX, replace QLX.exe and qlx-engine.exe, keep data\ and qlx-data.txt.
