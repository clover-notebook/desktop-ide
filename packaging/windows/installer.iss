; The installer for Windows, made with Inno Setup (https://jrsoftware.org/isinfo.php).
; .github/workflows/installers.yml builds it from a folder with everything inside:
;   ISCC /DVersion=0.1.0 /DContents=C:\path\to\folder packaging\windows\installer.iss

#define ForAll "SYSTEM\CurrentControlSet\Control\Session Manager\Environment"

[Setup]
; Never change the id: an update finds the installed version by it.
AppId={{8C0B1B4E-6A57-4E0B-9C1E-5E6C2F1D7A43}
AppName=Clover Notebook
AppVersion={#Version}
AppPublisher=Clover Notebook
AppPublisherURL=https://clover-notebook.net
AppSupportURL=https://github.com/clover-notebook/desktop-ide/issues
DefaultDirName={autopf}\Clover Notebook
DisableProgramGroupPage=yes
DisableDirPage=auto
; For the person who installs it, so that nobody needs an administrator.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog commandline
; Processors for ARM run it too, as Windows translates it.
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
LicenseFile={#Contents}\LICENSE.txt
OutputBaseFilename=clover-notebook-{#Version}-windows-x64-setup
SetupIconFile=clover.ico
UninstallDisplayIcon={app}\clover-notebook.exe
UninstallDisplayName=Clover Notebook
WizardStyle=modern
WizardSmallImageFile=wizard-58.bmp,wizard-116.bmp,wizard-174.bmp
Compression=lzma2/ultra64
SolidCompression=yes
LZMAUseSeparateProcess=yes
CloseApplications=yes
ChangesAssociations=yes
ChangesEnvironment=yes

[Tasks]
Name: desktopicon; Description: "{cm:CreateDesktopIcon}"
Name: openwith; Description: "Offer Clover Notebook under ""Open with"" for C and C++ files"
Name: terminal; Description: "Add the command ""clover"" to terminals, which builds and runs programs"

[InstallDelete]
; An update must not mix two versions of the compiler.
Type: filesandordirs; Name: "{app}\toolchain"
Type: filesandordirs; Name: "{app}\safe-box"
Type: filesandordirs; Name: "{app}\build-tools"

[Files]
Source: "{#Contents}\*"; DestDir: "{app}"; Flags: recursesubdirs createallsubdirs ignoreversion

[Icons]
Name: "{autoprograms}\Clover Notebook"; Filename: "{app}\clover-notebook.exe"
Name: "{autodesktop}\Clover Notebook"; Filename: "{app}\clover-notebook.exe"; Tasks: desktopicon

[Registry]
; Links that start with clover-notebook: open the app. Browsers ask before.
Root: HKA; Subkey: "Software\Classes\clover-notebook"; ValueType: string; ValueData: "URL:Clover Notebook"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\clover-notebook"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\clover-notebook\DefaultIcon"; ValueType: string; ValueData: "{app}\clover-notebook.exe,0"
Root: HKA; Subkey: "Software\Classes\clover-notebook\shell\open\command"; ValueType: string; ValueData: """{app}\clover-notebook.exe"" ""%1"""
; The command `clover` for every terminal: for this person, or for the whole computer.
Root: HKCU; Subkey: "Environment"; ValueType: expandsz; ValueName: "Path"; ValueData: "{code:PathWithApp|HKCU}"; Tasks: terminal; Check: not IsAdminInstallMode
Root: HKLM; Subkey: "{#ForAll}"; ValueType: expandsz; ValueName: "Path"; ValueData: "{code:PathWithApp|HKLM}"; Tasks: terminal; Check: IsAdminInstallMode
; Only an offer: the program that opens these files today stays the one that does.
Root: HKA; Subkey: "Software\Classes\Applications\clover-notebook.exe"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "Clover Notebook"; Flags: uninsdeletekey; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\Applications\clover-notebook.exe\shell\open\command"; ValueType: string; ValueData: """{app}\clover-notebook.exe"" ""%1"""; Tasks: openwith
#define Offer(str Ending) \
  'Root: HKA; Subkey: "Software\Classes\Applications\clover-notebook.exe\SupportedTypes"; ValueType: string; ValueName: "' + Ending + '"; ValueData: ""; Tasks: openwith' + NewLine + \
  'Root: HKA; Subkey: "Software\Classes\' + Ending + '\OpenWithList\clover-notebook.exe"; Flags: uninsdeletekey; Tasks: openwith'
#emit Offer(".c")
#emit Offer(".h")
#emit Offer(".cpp")
#emit Offer(".cc")
#emit Offer(".cxx")
#emit Offer(".hpp")

[Run]
Filename: "{app}\clover-notebook.exe"; Description: "{cm:LaunchProgram,Clover Notebook}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
; Compiled programs, which can be made again. Settings and unsaved text stay.
Type: filesandordirs; Name: "{localappdata}\Clover Notebook"

[Code]
{ The folders in `Path` without the one of the app. }
function PathWithout(Root: Integer; Subkey, Folder: String): String;
var
  Rest, Part: String;
  Place: Integer;
begin
  Result := '';
  if not RegQueryStringValue(Root, Subkey, 'Path', Rest) then
    Exit;
  Rest := Rest + ';';
  repeat
    Place := Pos(';', Rest);
    Part := Copy(Rest, 1, Place - 1);
    Rest := Copy(Rest, Place + 1, Length(Rest));
    if (Part <> '') and (CompareText(RemoveBackslashUnlessRoot(Part), Folder) <> 0) then
    begin
      if Result <> '' then
        Result := Result + ';';
      Result := Result + Part;
    end;
  until Rest = '';
end;

{ It comes last, so that no program of the person is hidden by one of ours. }
function PathWithApp(Param: String): String;
begin
  if Param = 'HKLM' then
    Result := PathWithout(HKEY_LOCAL_MACHINE, '{#ForAll}', ExpandConstant('{app}'))
  else
    Result := PathWithout(HKEY_CURRENT_USER, 'Environment', ExpandConstant('{app}'));
  if Result <> '' then
    Result := Result + ';';
  Result := Result + ExpandConstant('{app}');
end;

procedure RemoveFromPath(Root: Integer; Subkey: String);
var
  Before, After: String;
begin
  if not RegQueryStringValue(Root, Subkey, 'Path', Before) then
    Exit;
  After := PathWithout(Root, Subkey, ExpandConstant('{app}'));
  { Somebody else's empty parts are no reason to write. }
  if Pos(Lowercase(ExpandConstant('{app}')), Lowercase(Before)) > 0 then
    RegWriteExpandStringValue(Root, Subkey, 'Path', After);
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
begin
  if Step <> usPostUninstall then
    Exit;
  if IsAdminInstallMode then
    RemoveFromPath(HKEY_LOCAL_MACHINE, '{#ForAll}')
  else
    RemoveFromPath(HKEY_CURRENT_USER, 'Environment');
end;
