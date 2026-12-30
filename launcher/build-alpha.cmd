@echo off
rem Builds HeatwaveAlpha.exe (isolated Alpha identity with Electric Cyan accent & badge).
setlocal
cd /d "%~dp0"
set NET=%WINDIR%\Microsoft.NET\Framework64\v4.0.30319
"%NET%\csc.exe" /nologo /target:winexe /platform:x64 /optimize+ /define:ALPHA /out:HeatwaveAlpha.exe /win32icon:art\alpha.ico /win32manifest:app.manifest ^
  /resource:Window.xaml,Window.xaml /resource:art\alpha.ico,heatwave.ico /resource:art\alpha-logo.png,logo.png /resource:menu.tsv,menu.tsv /resource:keys.tsv,keys.tsv /resource:art\title.png,title.png /resource:art\scene.jpg,scene.jpg /resource:art\heatwave-menu.asi,heatwave-menu.asi ^
  /lib:"%NET%\WPF" /r:PresentationFramework.dll /r:PresentationCore.dll /r:WindowsBase.dll /r:System.Xaml.dll /r:System.Drawing.dll /r:System.IO.Compression.dll /r:System.IO.Compression.FileSystem.dll /r:System.Management.dll Heatwave.cs Keys.cs Files.cs Memory.cs Pad.cs Nav.cs WingVInFeatures.cs BenchAdvisor.cs UpdatesPage.cs BenchReportWindow.cs BenchPad.cs PerfOverlay.cs ModUpdater.cs LauncherTheme.cs MacroRecorder.cs NoExcuseFg.cs
