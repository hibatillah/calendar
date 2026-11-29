//! Embeds the Brief app icon (resource id 1, which GPUI uses for the window class) and version
//! info into `brief-ui.exe`.

#[cfg(windows)]
fn main() {
    use std::{env, fs, path::PathBuf};

    let manifest_directory = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let brand_directory = manifest_directory.join("../../assets/brand");
    let icon = brand_directory.join("brief.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    println!("cargo:rerun-if-changed=build.rs");

    let version = env::var("CARGO_PKG_VERSION").unwrap();
    let mut parts = version
        .split('.')
        .map(|part| part.parse::<u16>().unwrap_or(0));
    let numbers = [(); 4].map(|()| parts.next().unwrap_or(0));
    let resource = format!(
        r#"1 ICON "{icon}"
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
      VALUE "FileDescription", "Brief - Calendar and Mail"
      VALUE "OriginalFilename", "brief-ui.exe"
      VALUE "InternalName", "brief-ui"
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
        icon = icon.display().to_string().replace('\\', "/"),
        a = numbers[0],
        b = numbers[1],
        c = numbers[2],
        d = numbers[3],
    );
    let resource_path = PathBuf::from(env::var("OUT_DIR").unwrap()).join("brief-ui.rc");
    fs::write(&resource_path, resource).unwrap();
    embed_resource::compile(&resource_path, embed_resource::NONE)
        .manifest_required()
        .unwrap();
}

#[cfg(not(windows))]
fn main() {}
