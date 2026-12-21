#ifndef AppVersion
  #error AppVersion must be supplied by build-windows.ps1
#endif
#ifndef StageDir
  #error StageDir must be supplied by build-windows.ps1
#endif
#ifndef OutputDir
  #error OutputDir must be supplied by build-windows.ps1
#endif

[Setup]
AppId={{{#ProductId}}
AppName={#ProductName}
AppVersion={#AppVersion}
AppPublisher=Yanguiyuan
AppPublisherURL=https://github.com/yanguiyuan/gpui-glint
DefaultDirName={localappdata}\Programs\{#ProductName}
DefaultGroupName={#ProductName}
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
DisableProgramGroupPage=yes
OutputDir={#OutputDir}
OutputBaseFilename={#FilePrefix}-{#AppVersion}-windows-x64-setup
SetupIconFile={#StageDir}\{#IconName}
UninstallDisplayIcon={app}\{#Executable}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
RestartApplications=no
#ifndef AssociateMarkdown
  #define AssociateMarkdown "0"
#endif
#if AssociateMarkdown == "1"
ChangesAssociations=yes
#endif

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Files]
Source: "{#StageDir}\{#Executable}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\MicrosoftEdgeWebview2Setup.exe"; DestDir: "{tmp}"; Flags: deleteafterinstall; Check: NeedsWebView2

[Icons]
Name: "{userdesktop}\{#ProductName}"; Filename: "{app}\{#Executable}"; WorkingDir: "{app}"; IconFilename: "{app}\{#Executable}"; AppUserModelID: "{#ModelId}"
Name: "{userprograms}\{#ProductName}\{#ProductName}"; Filename: "{app}\{#Executable}"; WorkingDir: "{app}"; IconFilename: "{app}\{#Executable}"; AppUserModelID: "{#ModelId}"

#if AssociateMarkdown == "1"
[Tasks]
Name: "associate_md"; Description: "Set {#ProductName} as the default Markdown (.md, .markdown) editor"

[Registry]
; ProgID definition for Markdown documents
Root: HKCU; Subkey: "Software\Classes\GlintWorkbench.Markdown"; ValueType: string; ValueName: ""; ValueData: "Markdown Document"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\GlintWorkbench.Markdown\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\{#Executable},0"
Root: HKCU; Subkey: "Software\Classes\GlintWorkbench.Markdown\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#Executable}"" ""%1"""

; Application registration for Explorer "Open with" & Windows Default Apps
Root: HKCU; Subkey: "Software\Classes\Applications\{#Executable}"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "{#ProductName}"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\{#Executable}\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\{#Executable},0"
Root: HKCU; Subkey: "Software\Classes\Applications\{#Executable}\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#Executable}"" ""%1"""
Root: HKCU; Subkey: "Software\Classes\Applications\{#Executable}\SupportedTypes"; ValueType: string; ValueName: ".md"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\Applications\{#Executable}\SupportedTypes"; ValueType: string; ValueName: ".markdown"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\Applications\{#Executable}\SupportedTypes"; ValueType: string; ValueName: ".mdown"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\Applications\{#Executable}\SupportedTypes"; ValueType: string; ValueName: ".mkd"; ValueData: ""

; Windows RegisteredApplications & Capabilities for Settings -> Default apps
Root: HKCU; Subkey: "Software\{#ProductName}\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "{#ProductName}"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\{#ProductName}\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "{#ProductName} Markdown Editor"
Root: HKCU; Subkey: "Software\{#ProductName}\Capabilities\FileAssociations"; ValueType: string; ValueName: ".md"; ValueData: "GlintWorkbench.Markdown"
Root: HKCU; Subkey: "Software\{#ProductName}\Capabilities\FileAssociations"; ValueType: string; ValueName: ".markdown"; ValueData: "GlintWorkbench.Markdown"
Root: HKCU; Subkey: "Software\{#ProductName}\Capabilities\FileAssociations"; ValueType: string; ValueName: ".mdown"; ValueData: "GlintWorkbench.Markdown"
Root: HKCU; Subkey: "Software\{#ProductName}\Capabilities\FileAssociations"; ValueType: string; ValueName: ".mkd"; ValueData: "GlintWorkbench.Markdown"
Root: HKCU; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "{#ProductName}"; ValueData: "Software\{#ProductName}\Capabilities"; Flags: uninsdeletevalue

; Register OpenWithProgids so Glint Workbench always appears in "Open with"
Root: HKCU; Subkey: "Software\Classes\.md\OpenWithProgids"; ValueType: string; ValueName: "GlintWorkbench.Markdown"; ValueData: ""; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.markdown\OpenWithProgids"; ValueType: string; ValueName: "GlintWorkbench.Markdown"; ValueData: ""; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.mdown\OpenWithProgids"; ValueType: string; ValueName: "GlintWorkbench.Markdown"; ValueData: ""; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.mkd\OpenWithProgids"; ValueType: string; ValueName: "GlintWorkbench.Markdown"; ValueData: ""; Flags: uninsdeletevalue

; Bind default ProgID when the optional task is checked
Root: HKCU; Subkey: "Software\Classes\.md"; ValueType: string; ValueName: ""; ValueData: "GlintWorkbench.Markdown"; Tasks: associate_md; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.markdown"; ValueType: string; ValueName: ""; ValueData: "GlintWorkbench.Markdown"; Tasks: associate_md; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.mdown"; ValueType: string; ValueName: ""; ValueData: "GlintWorkbench.Markdown"; Tasks: associate_md; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.mkd"; ValueType: string; ValueName: ""; ValueData: "GlintWorkbench.Markdown"; Tasks: associate_md; Flags: uninsdeletevalue
#endif

[Run]
Filename: "{app}\{#Executable}"; Description: "Launch {#ProductName}"; Flags: nowait postinstall skipifsilent

[Code]
function HasWebView2(Root: Integer; Key: String): Boolean;
var
  Version: String;
begin
  Result := RegQueryStringValue(Root, Key, 'pv', Version) and (Version <> '') and (Version <> '0.0.0.0');
end;

function NeedsWebView2: Boolean;
var
  Key: String;
begin
  Key := 'SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}';
  Result := not (HasWebView2(HKLM32, Key) or HasWebView2(HKLM64, Key) or HasWebView2(HKCU, Key));
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  ExitCode: Integer;
begin
  Result := '';
  if not NeedsWebView2 then
    Exit;
  ExtractTemporaryFile('MicrosoftEdgeWebview2Setup.exe');
  if not Exec(ExpandConstant('{tmp}\MicrosoftEdgeWebview2Setup.exe'), '/silent /install', '', SW_HIDE, ewWaitUntilTerminated, ExitCode) then
    Result := 'Unable to start WebView2 installation. Please install Microsoft Edge WebView2 Runtime and retry.'
  else if NeedsWebView2 then
    Result := 'WebView2 Runtime could not be installed. Check your internet connection and retry.';
end;
