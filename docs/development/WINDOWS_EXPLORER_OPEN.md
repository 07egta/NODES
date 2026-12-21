# Windows Explorer native project launch

## Supported contract

- Editable native project: \`.morph\` (case insensitive). A \`.morphpart\` is not automatically an editable project.
- Existing NSIS installers register an Open with ProgID whose command quotes both the executable and "%1". They do not assign the default application or change UserChoice.
- Existing ZIP packaging remains portable: users can pick NODES.exe from Explorer's Open with menu or pass a project path explicitly; no registration is introduced for ZIPs.
- Preserve the original OsString path as one argument. Do not split on whitespace or convert it to lossy UTF-8.
- Reject multiple project arguments explicitly instead of silently discarding the second.
- Existing cold-open flow loads the selected project, retaining the path, or displays a failure prompt without writing to the selected file.

## Argument fixtures

| Case | Expected |
| --- | --- |
| Japanese folder and project name | Original argument retained |
| Space in directory and filename | Original argument retained |
| Mixed-case .MORPH extension | Project selected |
| UNC location with Japanese and whitespace | Original argument retained |
| Missing .morph file | Forward to cold-open failure modal |
| Two project arguments | Argument error rather than implicit ignore |
| Unsupported extension or flag | Argument error |
| Installer-provided OpenWith | Quoted "%1", never force a default |

The startup Rust tests cover argument handling. Existing cold_open tests cover successful native load, a missing file, and a malformed document. Existing installer smoke scripts check the OpenWith registration. They do **not** prove actual Explorer double-click or Windows GUI rendering.

## Manual Windows Explorer smoke

On a disposable Windows profile, install an existing NSIS distribution or use Open with to pick NODES.exe from the ZIP. Open a known .morph through Explorer using a Japanese directory and a filename containing spaces; confirm the expected project is shown. Open a missing file by explicit command-line path and confirm the failure prompt without project modification. Confirm the installer leaves the user's default application choice intact. Do not change UserChoice as part of this test.
