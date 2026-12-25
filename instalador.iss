; Instalador de HDR Snip (Inno Setup 6.6 o posterior). Se crea con empaquetar.ps1.
; Instala solo para el usuario actual: no pide permisos de administrador.
#ifndef AppVersion
  #error Falta la version: usa empaquetar.ps1
#endif
#ifndef Exe
  #define Exe "target\release\hdr-snip.exe"
#endif
; Las pruebas cambian estos valores para no tocar una instalacion de verdad.
#ifndef AppName
  #define AppName "HDR Snip"
  #define AppGuid "7E0B5C52-6F0E-4C39-9D0B-2B1E4B7A93D1"
  #define WndClass "HdrSnipMainHiddenWnd"
  #define Mutex "Local\HdrSnipSingleInstanceMutex"
#endif

[Setup]
AppId={{{#AppGuid}}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=crozasc
AppPublisherURL=https://github.com/crozasc/HDR-snip
PrivilegesRequired=lowest
DefaultDirName={userpf}\{#AppName}
DisableProgramGroupPage=yes
DisableReadyPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.18362
WizardStyle=modern dynamic
SetupIconFile=assets\icono.ico
UninstallDisplayIcon={app}\hdr-snip.exe
OutputDir=target\publicar
OutputBaseFilename=HDR-Snip-Instalador
SolidCompression=yes
; Pregunta el idioma con el ingles elegido; al actualizar, con el de la instalacion anterior.
ShowLanguageDialog=yes
LanguageDetectionMethod=none
; El programa se cierra desde [Code].
CloseApplications=no

[Languages]
; El primero es el predeterminado. Los nombres son los valores de "idioma" en hdr-snip.ini.
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"

[CustomMessages]
es.Autostart=Iniciar con Windows
en.Autostart=Start with Windows
es.StillOpen=No se pudo cerrar HDR Snip. Ciérralo desde su icono de la bandeja e inténtalo otra vez.
en.StillOpen=HDR Snip could not be closed. Close it from its tray icon and try again.

[Tasks]
; Al actualizar no se pregunta: se respeta lo elegido en el menu del programa.
Name: "autostart"; Description: "{cm:Autostart}"; Check: FirstInstall

[Files]
Source: "{#Exe}"; DestDir: "{app}"; DestName: "hdr-snip.exe"; Flags: ignoreversion
Source: "LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\{#AppName}"; Filename: "{app}\hdr-snip.exe"; WorkingDir: "{app}"; Check: FirstInstall
Name: "{userstartup}\{#AppName}"; Filename: "{app}\hdr-snip.exe"; WorkingDir: "{app}"; Tasks: autostart

[Run]
Filename: "{app}\hdr-snip.exe"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
Type: files; Name: "{app}\hdr-snip.ini"
Type: files; Name: "{app}\hdr-snip.log"
Type: dirifempty; Name: "{app}"

[Code]
var
  Upgrading: Boolean;
  PreviousLanguage: String;

function FirstInstall: Boolean;
begin
  Result := not Upgrading;
end;

function InitializeSetup: Boolean;
var
  Key: String;
begin
  Key := 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{' + '{#AppGuid}' + '}_is1';
  Upgrading := RegKeyExists(HKCU, Key);
  if not RegQueryStringValue(HKCU, Key, 'Inno Setup: Language', PreviousLanguage) then
    PreviousLanguage := '';
  Result := True;
end;

{ Pide al programa que se cierre y espera hasta 5 segundos. }
function CloseApp: Boolean;
var
  Wnd: HWND;
  I: Integer;
begin
  Wnd := FindWindowByClassName('{#WndClass}');
  if Wnd <> 0 then
    PostMessage(Wnd, $0010 { WM_CLOSE }, 0, 0);
  for I := 1 to 50 do
  begin
    if not CheckForMutexes('{#Mutex}') then
      Break;
    Sleep(100);
  end;
  Result := not CheckForMutexes('{#Mutex}');
end;

{ Destino de un acceso directo, o vacio si no existe. }
function LinkTarget(const Link: String): String;
var
  Shell: Variant;
begin
  Result := '';
  if FileExists(Link) then
  try
    Shell := CreateOleObject('WScript.Shell');
    Result := Shell.CreateShortcut(Link).TargetPath;
  except
    Log('No se pudo leer ' + Link);
  end;
end;

{ Si ya se usaba la version portatil, conserva sus ajustes y retira su acceso directo. }
procedure ReplacePortable(const Link: String);
var
  Target, Ini: String;
begin
  Target := LinkTarget(Link);
  if CompareText(ExtractFileName(Target), 'hdr-snip.exe') <> 0 then
    Exit;
  Ini := ExtractFilePath(Target) + 'hdr-snip.ini';
  if FileExists(Ini) and ForceDirectories(ExpandConstant('{app}')) then
    CopyFile(Ini, ExpandConstant('{app}\hdr-snip.ini'), True);
  DeleteFile(Link);
end;

{ El programa usa el idioma del instalador. Al actualizar, solo si se eligio otro distinto:
  si no, se respeta el del menu del programa. }
procedure SaveLanguage;
var
  Ini: String;
begin
  if Upgrading and (ActiveLanguage = PreviousLanguage) then
    Exit;
  Ini := ExpandConstant('{app}\hdr-snip.ini');
  { Una instalacion silenciosa no pregunta: conserva el idioma de la version portatil. }
  if FirstInstall and WizardSilent and FileExists(Ini) then
    Exit;
  { Se anade al final, sin tocar el resto: el programa usa la ultima linea y luego lo reescribe. }
  if not SaveStringToFile(Ini, #13#10 + 'idioma=' + ActiveLanguage + #13#10, True) then
    Log('No se pudo guardar el idioma');
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  if CloseApp then
    Result := ''
  else
    Result := CustomMessage('StillOpen');
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssInstall) and FirstInstall then
  begin
    ReplacePortable(ExpandConstant('{userprograms}\{#AppName}.lnk'));
    ReplacePortable(ExpandConstant('{userstartup}\{#AppName}.lnk'));
  end;
  if CurStep = ssPostInstall then
    SaveLanguage;
end;

function InitializeUninstall: Boolean;
begin
  Result := CloseApp;
  if not Result then
    SuppressibleMsgBox(CustomMessage('StillOpen'), mbError, MB_OK, IDOK);
end;

{ Los accesos directos tambien se crean desde el menu del programa: se borran si son de esta copia. }
procedure RemoveOwnLink(const Link: String);
begin
  if CompareText(LinkTarget(Link), ExpandConstant('{app}\hdr-snip.exe')) = 0 then
    DeleteFile(Link);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
  begin
    RemoveOwnLink(ExpandConstant('{userprograms}\{#AppName}.lnk'));
    RemoveOwnLink(ExpandConstant('{userstartup}\{#AppName}.lnk'));
  end;
end;
