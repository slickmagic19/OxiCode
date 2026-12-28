//! Windows shell integration: "Open with OxiCode" verbs and the file types
//! OxiCode appears under in Explorer's Open with list.
//!
//! Everything lives under `HKCU\Software\Classes`, so no administrator rights
//! are required, and `uninstall` removes only the keys and values this module
//! created. Registry writes go through `reg.exe` with `CREATE_NO_WINDOW` so
//! the app never flashes a console; the edit plans and command strings are
//! pure functions so they can be tested without touching the registry.

use std::sync::Mutex;

/// ProgID registered for files OxiCode opens.
pub const PROG_ID: &str = "OxiCode.Document";
/// Executable name under `Applications`.
pub const APP_EXE: &str = "OxiCode.exe";
/// Hive-relative root every edit is scoped to.
pub const CLASSES: &str = r"HKCU\Software\Classes";

/// File types offered in the Open with list. Adding to `OpenWithProgids`
/// leaves the user's existing default handler untouched.
pub const FILE_EXTENSIONS: &[&str] = &[
    "md", "txt", "rs", "ts", "tsx", "js", "jsx", "json", "jsonc", "toml", "yaml", "yml", "py",
    "go", "c", "h", "cpp", "hpp", "cs", "java", "kt", "html", "css", "scss", "xml", "svg", "sh",
    "ps1", "bat", "cmd", "sql", "lua", "rb", "php", "ini", "cfg", "csv", "log", "tex", "mdx",
    "vue", "svelte", "zig", "dart",
];

/// One `reg.exe` mutation. Kept as data so the whole install/uninstall plan
/// is inspectable and unit-testable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegEdit {
    /// Set the key's default (unnamed) value to a REG_SZ string.
    Default { key: String, data: String },
    /// Set a named REG_SZ value.
    String {
        key: String,
        name: String,
        data: String,
    },
    /// Create a named value with empty data, for marker lists such as
    /// `OpenWithProgids` and `SupportedTypes`.
    Marker { key: String, name: String },
    /// Delete a key and everything under it.
    DeleteTree { key: String },
    /// Delete one named value.
    DeleteValue { key: String, name: String },
}

/// Command line stored in a shell verb for opening one file.
pub fn open_with_file_command(exe: &str) -> String {
    format!("\"{exe}\" \"%1\"")
}

/// Command line stored in a shell verb for opening one folder.
pub fn open_with_folder_command(exe: &str) -> String {
    format!("\"{exe}\" \"%V\"")
}

/// Icon reference for a ProgID or verb: the app executable's own icon.
pub fn icon_command(exe: &str) -> String {
    format!("\"{exe}\",0")
}

fn classes(sub: &str) -> String {
    format!(r"{CLASSES}\{sub}")
}

/// Every edit `Install` performs, in order.
pub fn install_plan(exe: &str) -> Vec<RegEdit> {
    let mut plan = Vec::new();
    let prog = classes(PROG_ID);
    plan.push(RegEdit::Default {
        key: prog.clone(),
        data: "OxiCode Document".into(),
    });
    plan.push(RegEdit::String {
        key: prog.clone(),
        name: "FriendlyTypeName".into(),
        data: "OxiCode Document".into(),
    });
    plan.push(RegEdit::Default {
        key: classes(&format!(r"{PROG_ID}\DefaultIcon")),
        data: icon_command(exe),
    });
    plan.push(RegEdit::Default {
        key: classes(&format!(r"{PROG_ID}\shell\open\command")),
        data: open_with_file_command(exe),
    });

    let app = classes(&format!(r"Applications\{APP_EXE}"));
    plan.push(RegEdit::String {
        key: app.clone(),
        name: "FriendlyAppName".into(),
        data: "OxiCode".into(),
    });
    plan.push(RegEdit::Default {
        key: format!(r"{app}\DefaultIcon"),
        data: icon_command(exe),
    });
    plan.push(RegEdit::Default {
        key: format!(r"{app}\shell\open\command"),
        data: open_with_file_command(exe),
    });
    for ext in FILE_EXTENSIONS {
        let dot = format!(".{ext}");
        plan.push(RegEdit::Marker {
            key: classes(&format!(r"{dot}\OpenWithProgids")),
            name: PROG_ID.into(),
        });
        plan.push(RegEdit::Marker {
            key: format!(r"{app}\SupportedTypes"),
            name: dot,
        });
    }

    for base in ["Directory", r"Directory\Background"] {
        let verb = classes(&format!(r"{base}\shell\OxiCode"));
        plan.push(RegEdit::Default {
            key: verb.clone(),
            data: "Open with OxiCode".into(),
        });
        plan.push(RegEdit::String {
            key: verb.clone(),
            name: "Icon".into(),
            data: icon_command(exe),
        });
        plan.push(RegEdit::Default {
            key: format!(r"{verb}\command"),
            data: open_with_folder_command(exe),
        });
    }
    plan
}

/// Every removal `Uninstall` performs. Only keys and values created by
/// `install_plan` are touched.
pub fn uninstall_plan() -> Vec<RegEdit> {
    let mut plan: Vec<RegEdit> = [
        classes(PROG_ID),
        classes(&format!(r"Applications\{APP_EXE}")),
        classes(r"Directory\shell\OxiCode"),
        classes(r"Directory\Background\shell\OxiCode"),
    ]
    .into_iter()
    .map(|key| RegEdit::DeleteTree { key })
    .collect();
    for ext in FILE_EXTENSIONS {
        plan.push(RegEdit::DeleteValue {
            key: classes(&format!(r".{ext}\OpenWithProgids")),
            name: PROG_ID.into(),
        });
    }
    plan
}

/// The argument list handed to `reg.exe` for one edit.
pub fn reg_args(edit: &RegEdit) -> Vec<String> {
    match edit {
        RegEdit::Default { key, data } => vec![
            "add".into(),
            key.clone(),
            "/ve".into(),
            "/d".into(),
            data.clone(),
            "/f".into(),
        ],
        RegEdit::String { key, name, data } => vec![
            "add".into(),
            key.clone(),
            "/v".into(),
            name.clone(),
            "/d".into(),
            data.clone(),
            "/f".into(),
        ],
        RegEdit::Marker { key, name } => vec![
            "add".into(),
            key.clone(),
            "/v".into(),
            name.clone(),
            "/d".into(),
            String::new(),
            "/f".into(),
        ],
        RegEdit::DeleteTree { key } => vec!["delete".into(), key.clone(), "/f".into()],
        RegEdit::DeleteValue { key, name } => {
            vec![
                "delete".into(),
                key.clone(),
                "/v".into(),
                name.clone(),
                "/f".into(),
            ]
        }
    }
}

static STATUS: Mutex<Option<bool>> = Mutex::new(None);

/// Cached installed state for UI frames; `reg query` runs at most once until
/// an install or uninstall changes it.
pub fn cached_status() -> bool {
    if let Ok(mut slot) = STATUS.lock() {
        if let Some(value) = *slot {
            return value;
        }
        let value = query_installed();
        *slot = Some(value);
        return value;
    }
    query_installed()
}

/// Drop the cached state so the next status read checks the registry again.
pub fn invalidate_status() {
    if let Ok(mut slot) = STATUS.lock() {
        *slot = None;
    }
}

/// True when this module's ProgID key exists for the current user.
pub fn query_installed() -> bool {
    #[cfg(windows)]
    {
        let args = vec!["query".to_string(), classes(PROG_ID), "/ve".to_string()];
        run_reg(&args).is_ok()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Register OxiCode for the current Windows user. This is the only entry
/// point that writes the registry, and it runs only from a user click.
pub fn install() -> Result<(), String> {
    #[cfg(windows)]
    {
        let exe = std::env::current_exe()
            .map_err(|e| format!("could not find the OxiCode executable: {e}"))?;
        let exe = exe.to_string_lossy().to_string();
        for edit in install_plan(&exe) {
            run_reg(&reg_args(&edit))?;
        }
        invalidate_status();
        Ok(())
    }
    #[cfg(not(windows))]
    {
        Err("Shell integration is only available on Windows".into())
    }
}

/// Remove the keys and values `install` created. Absent entries are ignored
/// so uninstalling twice is harmless.
pub fn uninstall() -> Result<(), String> {
    #[cfg(windows)]
    {
        for edit in uninstall_plan() {
            // A missing key or value makes reg.exe exit non-zero; that is the
            // desired end state, so only a spawn failure is an error.
            if let Err(e) = run_reg(&reg_args(&edit)) {
                if !e.starts_with("reg.exe") {
                    return Err(e);
                }
            }
        }
        invalidate_status();
        Ok(())
    }
    #[cfg(not(windows))]
    {
        Err("Shell integration is only available on Windows".into())
    }
}

#[cfg(windows)]
fn run_reg(args: &[String]) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = std::process::Command::new("reg.exe")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("reg.exe could not be started: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() {
            format!("reg.exe exited with {}", out.status)
        } else {
            err
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = r"C:\Program Files\OxiCode\OxiCode.exe";

    fn find_default(plan: &[RegEdit], key: &str) -> Option<String> {
        plan.iter().find_map(|e| match e {
            RegEdit::Default { key: k, data } if k == key => Some(data.clone()),
            _ => None,
        })
    }

    #[test]
    fn command_strings_quote_exe_and_placeholder() {
        assert_eq!(
            open_with_file_command(EXE),
            r#""C:\Program Files\OxiCode\OxiCode.exe" "%1""#
        );
        assert_eq!(
            open_with_folder_command(EXE),
            r#""C:\Program Files\OxiCode\OxiCode.exe" "%V""#
        );
        assert_eq!(
            icon_command(EXE),
            r#""C:\Program Files\OxiCode\OxiCode.exe",0"#
        );
    }

    #[test]
    fn install_plan_registers_progid_applications_and_verbs() {
        let plan = install_plan(EXE);
        let prog_cmd = classes(r"OxiCode.Document\shell\open\command");
        assert_eq!(
            find_default(&plan, &prog_cmd).as_deref(),
            Some(r#""C:\Program Files\OxiCode\OxiCode.exe" "%1""#)
        );
        assert_eq!(
            find_default(&plan, &classes(r"OxiCode.Document\DefaultIcon")).as_deref(),
            Some(r#""C:\Program Files\OxiCode\OxiCode.exe",0"#)
        );
        let app_cmd = classes(r"Applications\OxiCode.exe\shell\open\command");
        assert_eq!(
            find_default(&plan, &app_cmd).as_deref(),
            Some(r#""C:\Program Files\OxiCode\OxiCode.exe" "%1""#)
        );
        for base in ["Directory", r"Directory\Background"] {
            let cmd = classes(&format!(r"{base}\shell\OxiCode\command"));
            assert_eq!(
                find_default(&plan, &cmd).as_deref(),
                Some(r#""C:\Program Files\OxiCode\OxiCode.exe" "%V""#)
            );
        }
        for ext in ["md", "txt", "rs", "ts", "json"] {
            let key = classes(&format!(r".{ext}\OpenWithProgids"));
            assert!(
                plan.contains(&RegEdit::Marker {
                    key: key.clone(),
                    name: "OxiCode.Document".into(),
                }),
                "missing OpenWithProgids marker for .{ext}"
            );
            assert!(plan.contains(&RegEdit::Marker {
                key: classes(r"Applications\OxiCode.exe\SupportedTypes"),
                name: format!(".{ext}"),
            }));
        }
    }

    #[test]
    fn every_install_key_stays_in_hkcu_classes() {
        for edit in install_plan(EXE) {
            let key = match &edit {
                RegEdit::Default { key, .. }
                | RegEdit::String { key, .. }
                | RegEdit::Marker { key, .. }
                | RegEdit::DeleteTree { key }
                | RegEdit::DeleteValue { key, .. } => key,
            };
            assert!(
                key.starts_with(r"HKCU\Software\Classes\"),
                "edit escaped HKCU\\Software\\Classes: {key}"
            );
        }
    }

    #[test]
    fn uninstall_plan_only_removes_what_install_added() {
        let plan = uninstall_plan();
        for edit in &plan {
            match edit {
                RegEdit::DeleteTree { key } => {
                    let owned = key == &classes(PROG_ID)
                        || key == &classes(r"Applications\OxiCode.exe")
                        || key == &classes(r"Directory\shell\OxiCode")
                        || key == &classes(r"Directory\Background\shell\OxiCode");
                    assert!(owned, "unexpected key delete: {key}");
                }
                RegEdit::DeleteValue { key, name } => {
                    assert_eq!(name, PROG_ID);
                    assert!(key.ends_with(r"\OpenWithProgids"));
                }
                other => panic!("uninstall should only delete, got {other:?}"),
            }
        }
        assert!(plan.iter().any(|e| matches!(
            e,
            RegEdit::DeleteValue { name, .. } if name == PROG_ID
        )));
    }

    #[test]
    fn reg_args_shapes_for_each_edit_kind() {
        assert_eq!(
            reg_args(&RegEdit::Default {
                key: r"HKCU\Software\Classes\X".into(),
                data: "value".into(),
            }),
            vec![
                "add",
                r"HKCU\Software\Classes\X",
                "/ve",
                "/d",
                "value",
                "/f"
            ]
        );
        assert_eq!(
            reg_args(&RegEdit::String {
                key: r"HKCU\Software\Classes\X".into(),
                name: "Icon".into(),
                data: "\"exe\",0".into(),
            }),
            vec![
                "add",
                r"HKCU\Software\Classes\X",
                "/v",
                "Icon",
                "/d",
                "\"exe\",0",
                "/f"
            ]
        );
        assert_eq!(
            reg_args(&RegEdit::Marker {
                key: r"HKCU\Software\Classes\.rs\OpenWithProgids".into(),
                name: "OxiCode.Document".into(),
            }),
            vec![
                "add",
                r"HKCU\Software\Classes\.rs\OpenWithProgids",
                "/v",
                "OxiCode.Document",
                "/d",
                "",
                "/f"
            ]
        );
        assert_eq!(
            reg_args(&RegEdit::DeleteTree {
                key: r"HKCU\Software\Classes\OxiCode.Document".into(),
            }),
            vec!["delete", r"HKCU\Software\Classes\OxiCode.Document", "/f"]
        );
        assert_eq!(
            reg_args(&RegEdit::DeleteValue {
                key: r"HKCU\Software\Classes\.md\OpenWithProgids".into(),
                name: "OxiCode.Document".into(),
            }),
            vec![
                "delete",
                r"HKCU\Software\Classes\.md\OpenWithProgids",
                "/v",
                "OxiCode.Document",
                "/f"
            ]
        );
    }
}
