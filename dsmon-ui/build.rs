use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// The two executables this crate produces, each with its own version
/// resource and manifest link arguments.
const BINS: [Bin; 2] = [
    Bin {
        name: "dsmon2",
        description: "DeepSeek Balance Monitor",
    },
    Bin {
        name: "dsmon2-widget",
        description: "DeepSeek Balance Monitor desktop widget",
    },
];

struct Bin {
    name: &'static str,
    description: &'static str,
}

fn main() {
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=../assets/app.ico");

    let target = env::var("TARGET").unwrap_or_default();
    if !target.contains("windows-msvc") {
        return;
    }

    let manifest = PathBuf::from(
        env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR must be set by Cargo"),
    )
    .join("app.manifest");
    // The application's icon lives with the other shared artwork, one
    // directory above this crate.
    let icon = manifest
        .parent()
        .and_then(|directory| directory.parent())
        .expect("manifest path must sit inside the repository")
        .join("assets/app.ico");

    let host = env::var("HOST").unwrap_or_default();
    if host.contains("windows") {
        for bin in BINS {
            let resources = compile_resources(&manifest, &icon, &bin)
                .expect("failed to compile Windows resources");
            println!(
                "cargo:rustc-link-arg-bin={}={}",
                bin.name,
                resources.display()
            );
        }
    } else {
        for bin in BINS {
            println!("cargo:rustc-link-arg-bin={}=/MANIFEST:EMBED", bin.name);
            println!(
                "cargo:rustc-link-arg-bin={}=/MANIFESTINPUT:{}",
                bin.name,
                manifest.display()
            );
        }
    }
}

fn compile_resources(manifest: &Path, icon: &Path, bin: &Bin) -> Result<PathBuf, String> {
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").ok_or("OUT_DIR is not set")?);
    let rc_path = out_dir.join(format!("{}.rc", bin.name));
    let res_path = out_dir.join(format!("{}.res", bin.name));
    let version = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".to_owned());
    let numeric = version_numbers(&version);
    fs::write(
        &rc_path,
        format!(
            "1 ICON \"{}\"\n\
             1 24 \"{}\"\n\
             1 VERSIONINFO\n\
             FILEVERSION {numeric},0\n\
             PRODUCTVERSION {numeric},0\n\
             FILEOS 0x40004\n\
             FILETYPE 0x1\n\
             BEGIN\n\
               BLOCK \"StringFileInfo\"\n\
               BEGIN\n\
                 BLOCK \"040904B0\"\n\
                 BEGIN\n\
                   VALUE \"CompanyName\", \"wenyinos\"\n\
                   VALUE \"FileDescription\", \"{}\"\n\
                   VALUE \"FileVersion\", \"{}\"\n\
                   VALUE \"InternalName\", \"{}\"\n\
                   VALUE \"OriginalFilename\", \"{}.exe\"\n\
                   VALUE \"ProductName\", \"DeepSeek Balance Monitor\"\n\
                   VALUE \"ProductVersion\", \"{}\"\n\
                 END\n\
               END\n\
               BLOCK \"VarFileInfo\"\n\
               BEGIN\n\
                 VALUE \"Translation\", 0x409, 1200\n\
               END\n\
             END\n",
            resource_path(icon),
            resource_path(manifest),
            bin.description,
            version,
            bin.name,
            bin.name,
            version,
        ),
    )
    .map_err(|e| e.to_string())?;

    let compiler = find_resource_compiler().ok_or("rc.exe or llvm-rc.exe was not found")?;
    let status = Command::new(compiler)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res_path)
        .arg(&rc_path)
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(format!("{compiler} exited with {status}"));
    }

    Ok(res_path)
}

fn version_numbers(version: &str) -> String {
    let mut parts: Vec<u16> = version
        .split(['.', '-', '+'])
        .take(3)
        .filter_map(|part| part.parse::<u16>().ok())
        .collect();
    while parts.len() < 3 {
        parts.push(0);
    }
    parts
        .into_iter()
        .map(|part| part.to_string())
        .collect::<Vec<_>>()
        .join(",")
}

fn resource_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn find_resource_compiler() -> Option<&'static str> {
    ["rc.exe", "llvm-rc.exe", "rc", "llvm-rc"]
        .into_iter()
        .find(|&compiler| {
            Command::new(compiler)
                .arg("/?")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok()
        })
}
