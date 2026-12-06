//! Exercise Cargo argv encoding and profile flushing without inherited environment.

use std::{fs, path::PathBuf, process::Command};

use super::{artifacts, container, state::CompiledStage};

struct Fixture(PathBuf);

impl Drop for Fixture {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            eprintln!("profile fixture cleanup failed: {error}");
        }
    }
}

/// The seed supervisor clears environment variables. The compiled fallback
/// must still flush into the native run, including checkout paths with spaces.
#[test]
fn environment_cleared_child_flushes_to_native_path_with_spaces()
-> Result<(), Box<dyn std::error::Error>> {
    let directory =
        std::env::temp_dir().join(format!("cyhdev-profile-probe-{}", std::process::id()));
    fs::create_dir(&directory)?;
    let fixture = Fixture(directory);
    let run = fixture.0.join("native run");
    fs::create_dir_all(run.join("raw/pgo"))?;
    let project = fixture.0.join("project");
    fs::create_dir_all(project.join("src"))?;
    fs::write(
        project.join("Cargo.toml"),
        "[package]\nname = \"profile-probe\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[workspace]\n",
    )?;
    fs::write(
        project.join("src/main.rs"),
        "fn main() { println!(\"{}\", std::env::args().count()); }\n",
    )?;
    crate::run_command(
        Command::new("cargo")
            .args(["generate-lockfile", "--offline"])
            .current_dir(&project),
    )?;
    let runtime = host_profiler_runtime()?;
    crate::run_command(
        Command::new("cargo")
            .args([
                "build",
                "--offline",
                "--locked",
                "--target",
                container::TARGET,
            ])
            .env(
                "CARGO_ENCODED_RUSTFLAGS",
                container::encoded_flags(
                    &run,
                    CompiledStage::Instrumented,
                    "x86-64",
                    Some(&runtime),
                )?,
            )
            .current_dir(&project),
    )?;
    let output = Command::new(
        project
            .join("target")
            .join(container::TARGET)
            .join("debug/profile-probe"),
    )
    .env_clear()
    .output()?;
    assert!(output.status.success());
    assert_eq!(output.stdout, b"1\n");
    assert_eq!(artifacts::profiles(&run, "pgo")?.len(), 1);
    assert!(artifacts::has_default_profile(&run)?);
    Ok(())
}

/// The host toolchain's prebuilt profiler runtime, which the instrumented
/// flags link in place of rustc's per-crate injection.
fn host_profiler_runtime() -> Result<String, Box<dyn std::error::Error>> {
    let sysroot = Command::new("rustc")
        .args(["--print", "sysroot"])
        .output()?;
    let library = PathBuf::from(String::from_utf8(sysroot.stdout)?.trim())
        .join("lib/rustlib")
        .join(container::TARGET)
        .join("lib");
    let mut runtimes = Vec::new();
    for entry in fs::read_dir(&library)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if name.starts_with("libprofiler_builtins-") && name.ends_with(".rlib") {
            runtimes.push(library.join(name).display().to_string());
        }
    }
    match runtimes.as_slice() {
        [runtime] => Ok(runtime.clone()),
        _ => Err(format!("expected one profiler runtime in {}", library.display()).into()),
    }
}

/// A unit separator would create another compiler flag rather than a path.
#[test]
fn profile_path_cannot_inject_an_encoded_argument() {
    assert!(
        container::encoded_flags(
            std::path::Path::new("/tmp/a\u{1f}-Cpanic=abort"),
            CompiledStage::Instrumented,
            "x86-64",
            Some("/sysroot/libprofiler_builtins.rlib")
        )
        .is_err()
    );
}
