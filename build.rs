//! Embeds the OxiCode icon and version metadata into the Windows executable.
//!
//! Resource compilation needs an external resource compiler (`rc.exe` from the
//! Windows SDK, or `windres` from MinGW), so it only runs for Windows targets;
//! every other platform builds without any extra tools.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(target_os = "windows")]
    embed_windows_resources();
}

#[cfg(target_os = "windows")]
fn embed_windows_resources() {
    let manifest_dir =
        std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let out_dir = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("out dir"));
    let icon = manifest_dir
        .join("assets")
        .join("brand")
        .join("oxicode.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    let version = std::env::var("CARGO_PKG_VERSION").expect("package version");
    let icon = icon.to_string_lossy().replace('\\', "/");
    let rc_path = out_dir.join("oxicode.rc");
    std::fs::write(&rc_path, resource_script(&version, &icon)).expect("write oxicode.rc");
    let _ = embed_resource::compile(&rc_path, embed_resource::NONE);
}

/// The `rc` script for the executable: the OxiCode icon and a VERSIONINFO block.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn resource_script(version: &str, icon: &str) -> String {
    let file_version = version_quad(version)
        .iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "1 ICON \"{icon}\"\r\n\
         1 VERSIONINFO\r\n\
         FILEVERSION {file_version}\r\n\
         PRODUCTVERSION {file_version}\r\n\
         FILEFLAGSMASK 0x3fL\r\n\
         FILEFLAGS 0x0L\r\n\
         FILEOS 0x40004L\r\n\
         FILETYPE 0x1L\r\n\
         FILESUBTYPE 0x0L\r\n\
         BEGIN\r\n\
         \x20 BLOCK \"StringFileInfo\"\r\n\
         \x20 BEGIN\r\n\
         \x20   BLOCK \"040904b0\"\r\n\
         \x20   BEGIN\r\n\
         \x20     VALUE \"CompanyName\", \"OxiCode\"\r\n\
         \x20     VALUE \"FileDescription\", \"OxiCode\"\r\n\
         \x20     VALUE \"FileVersion\", \"{version}\"\r\n\
         \x20     VALUE \"InternalName\", \"OxiCode\"\r\n\
         \x20     VALUE \"OriginalFilename\", \"OxiCode.exe\"\r\n\
         \x20     VALUE \"ProductName\", \"OxiCode\"\r\n\
         \x20     VALUE \"ProductVersion\", \"{version}\"\r\n\
         \x20   END\r\n\
         \x20 END\r\n\
         \x20 BLOCK \"VarFileInfo\"\r\n\
         \x20 BEGIN\r\n\
         \x20   VALUE \"Translation\", 0x409, 1200\r\n\
         \x20 END\r\n\
         END\r\n"
    )
}

/// `"0.1.22"` becomes `[0, 1, 22, 0]` for the fixed numeric version fields.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn version_quad(version: &str) -> [u16; 4] {
    let mut quad = [0u16; 4];
    for (slot, part) in quad.iter_mut().zip(
        version
            .trim_start_matches('v')
            .split(|c: char| !c.is_ascii_digit()),
    ) {
        *slot = part.parse().unwrap_or(0);
    }
    quad
}
