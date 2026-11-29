//! Embeds the Brief app icon (id 1) and the two tray glyphs (ids 2 and 3, for a dark and a light
//! taskbar) plus version info into `brief.exe`.

#[cfg(windows)]
fn main() {
    use std::{env, fs, path::PathBuf};

    let manifest_directory = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let brand_directory = manifest_directory.join("../../assets/brand");
    let icon_path = |name: &str| {
        let path = brand_directory.join(name);
        println!("cargo:rerun-if-changed={}", path.display());
        path.display().to_string().replace('\\', "/")
    };
    let icon = icon_path("brief.ico");
    let tray_dark = icon_path("tray-dark-taskbar.ico");
    let tray_light = icon_path("tray-light-taskbar.ico");
    println!("cargo:rerun-if-changed=build.rs");

    let version = env::var("CARGO_PKG_VERSION").unwrap();
    let mut parts = version
        .split('.')
        .map(|part| part.parse::<u16>().unwrap_or(0));
    let numbers = [(); 4].map(|()| parts.next().unwrap_or(0));
    let resource = format!(
        r#"1 ICON "{icon}"
2 ICON "{tray_dark}"
3 ICON "{tray_light}"
1 VERSIONINFO
FILEVERSION {a},{b},{c},{d}
PRODUCTVERSION {a},{b},{c},{d}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "ProductName", "Brief"
      VALUE "FileDescription", "Brief tray"
      VALUE "OriginalFilename", "brief.exe"
      VALUE "InternalName", "brief"
      VALUE "ProductVersion", "{version}"
      VALUE "FileVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x0409, 0x04B0
  END
END
"#,
        icon = icon,
        tray_dark = tray_dark,
        tray_light = tray_light,
        a = numbers[0],
        b = numbers[1],
        c = numbers[2],
        d = numbers[3],
    );
    let resource_path = PathBuf::from(env::var("OUT_DIR").unwrap()).join("brief.rc");
    fs::write(&resource_path, resource).unwrap();
    embed_resource::compile(&resource_path, embed_resource::NONE)
        .manifest_required()
        .unwrap();
}

#[cfg(not(windows))]
fn main() {}
