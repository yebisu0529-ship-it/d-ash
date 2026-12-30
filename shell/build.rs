// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Puts into the program what Windows shows of it: the icon, its name and version, and the manifest.

use std::path::{Path, PathBuf};
use std::process::Command;

const KIT: &str = "../kit/src/lib.rs";
const COPYRIGHT: &str = "Copyright (C) 2026 Studio Yebisu. GPL-3.0-or-later";

fn main() {
    let folder = PathBuf::from(variable("CARGO_MANIFEST_DIR"));
    let out = PathBuf::from(variable("OUT_DIR"));
    let version = variable("CARGO_PKG_VERSION");
    let name = name_of_the_program(&read(&folder.join(KIT)));

    let manifest = read(&folder.join("res/koma.manifest"));
    let manifest = manifest.replace("{NAME}", &name).replace("{VERSION}", &version);
    write(&out.join("program.manifest"), &manifest);
    // The libraries of Windows come from Windows, whatever has the same name in the folder of the program.
    link("/DEPENDENTLOADFLAG:0x800");
    link("/MANIFEST:EMBED");
    link(&format!("/MANIFESTINPUT:{}", out.join("program.manifest").display()));

    let icon = folder.join("res/icon.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    write(&out.join("program.rc"), &resources(&name, &version, &icon));
    compile(&out);
    link(&out.join("program.res").display().to_string());
}

fn variable(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("cargo has not set {name}"))
}

fn read(file: &Path) -> String {
    println!("cargo:rerun-if-changed={}", file.display());
    std::fs::read_to_string(file).unwrap_or_else(|e| panic!("{}: {e}", file.display()))
}

fn write(file: &Path, text: &str) {
    std::fs::write(file, text).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
}

fn link(argument: &str) {
    println!("cargo:rustc-link-arg-bins={argument}");
}

/// The first text in quotation marks behind the head of the macro.
fn name_of_the_program(kit: &str) -> String {
    let name = kit.split_once("macro_rules! name").and_then(|(_, rest)| rest.split('"').nth(1));
    name.unwrap_or_else(|| panic!("{KIT} has changed: the macro with the name of the program is not in it"))
        .into()
}

/// What Explorer shows on its page of details, and the Task Manager and the volume mixer beside the icon.
fn resources(name: &str, version: &str, icon: &Path) -> String {
    let numbers = version.replace('.', ",");
    let icon = icon.display().to_string().replace('\\', "/");
    format!(
        r#"1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {numbers},0
PRODUCTVERSION {numbers},0
FILEOS 0x40004
FILETYPE 1
{{
  BLOCK "StringFileInfo"
  {{
    BLOCK "041104B0"
    {{
      VALUE "FileDescription", "{name} - 動画プレーヤー"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "{name}"
      VALUE "LegalCopyright", "{COPYRIGHT}"
      VALUE "OriginalFilename", "{name}.exe"
      VALUE "ProductName", "{name}"
      VALUE "ProductVersion", "{version}"
    }}
  }}
  BLOCK "VarFileInfo"
  {{
    VALUE "Translation", 0x411, 1200
  }}
}}
"#
    )
}

/// LLVM brings the program for that. Whoever has it in another place says so in `KOMA_LLVM`, as for `tools/build.py`.
fn compile(folder: &Path) {
    println!("cargo:rerun-if-env-changed=KOMA_LLVM");
    let llvm = std::env::var_os("KOMA_LLVM").unwrap_or_else(|| r"C:\Program Files\LLVM\bin".into());
    let compiler = Path::new(&llvm).join("llvm-rc.exe");
    let mut command = Command::new(&compiler);
    let done = command.args(["/C", "65001", "/FO", "program.res", "program.rc"]).current_dir(folder).output();
    let done =
        done.unwrap_or_else(|e| panic!("{} (set KOMA_LLVM to the folder of LLVM): {e}", compiler.display()));
    let said = String::from_utf8_lossy(&[done.stdout, done.stderr].concat()).into_owned();
    assert!(done.status.success(), "llvm-rc: {said}");
}
