; The installer for Windows, made with Inno Setup (https://jrsoftware.org/isinfo.php).
; .github/workflows/installers.yml builds it from a folder with everything inside:
;   ISCC /DVersion=0.1.0 /DContents=C:\path\to\folder packaging\windows\installer.iss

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

[Tasks]
Name: desktopicon; Description: "{cm:CreateDesktopIcon}"
Name: openwith; Description: "Offer Clover Notebook under ""Open with"" for C and C++ files"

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
