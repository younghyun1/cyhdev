//! Cache identity, compiler flags and shell delegation without optimized builds.

use std::{path::Path, process::Command};

use super::{container, state::CompiledStage};

fn arguments(command: &Command) -> Vec<&std::ffi::OsStr> {
    command.get_args().collect()
}

#[test]
fn same_compiler_reuses_cache_and_new_nightly_changes_the_builder_input() -> crate::TaskResult<()> {
    let root = Path::new("/repository with spaces");
    let build = |date| container::builder_command(root, "123", "synthetic-builder", date);
    let current = build(Some("nightly-2026-10-06"));
    assert_eq!(
        arguments(&current),
        arguments(&build(Some("nightly-2026-10-06")))
    );
    assert_ne!(
        arguments(&current),
        arguments(&build(Some("nightly-2026-10-07")))
    );
    let args = arguments(&current);
    assert!(
        args.windows(2)
            .any(|pair| pair == ["--build-arg", "CYHDEV_BUILD_TOOLCHAIN=nightly-2026-10-06"])
    );
    assert!(args.contains(&std::ffi::OsStr::new("--pull")));
    assert!(
        !args
            .iter()
            .any(|arg| arg.to_string_lossy().starts_with("--no-cache"))
    );
    assert_eq!(current.get_current_dir(), Some(root));
    let pinned = build(None);
    assert!(
        !arguments(&pinned)
            .iter()
            .any(|arg| { arg.to_string_lossy().starts_with("CYHDEV_BUILD_TOOLCHAIN=") })
    );
    let dockerfile = include_str!("../../../../rust-be-template/Dockerfile");
    let stage = match dockerfile.split_once(" AS optimization-builder\n") {
        Some((_, stage)) => stage,
        None => return Err(crate::TaskError("missing optimization builder".into())),
    };
    let declaration = stage.find("ARG CYHDEV_BUILD_TOOLCHAIN=${OPTIMIZATION_RUST_TOOLCHAIN}");
    let install = stage.find("rustup toolchain install \"$RUSTUP_TOOLCHAIN\"");
    let native_packages = stage.find("apt-get install");
    assert!(
        matches!((native_packages, declaration), (Some(packages), Some(declaration)) if packages < declaration)
    );
    assert!(
        matches!((declaration, install), (Some(declaration), Some(install)) if declaration < install)
    );
    assert!(stage.contains("RUSTUP_TOOLCHAIN=\"${CYHDEV_BUILD_TOOLCHAIN}\""));
    Ok(())
}

#[test]
fn pgo_stages_preserve_cpu_frame_pointer_and_relocation_flags() -> crate::TaskResult<()> {
    let run = Path::new("/native run");
    let baseline = container::encoded_flags(run, CompiledStage::Baseline, "znver3", None)?;
    assert_eq!(
        baseline.split('\u{1f}').collect::<Vec<_>>(),
        [
            "-Ctarget-cpu=znver3",
            "-Cforce-frame-pointers=yes",
            "-Clink-arg=-Wl,--emit-relocs"
        ]
    );
    let runtime = "/sysroot/lib/libprofiler_builtins-0.rlib";
    let instrumented =
        container::encoded_flags(run, CompiledStage::Instrumented, "znver3", Some(runtime))?;
    assert_eq!(
        instrumented,
        format!(
            "{baseline}\u{1f}-Cprofile-generate=/native run/raw/pgo\u{1f}-Zno-profiler-runtime\u{1f}-Clink-arg={runtime}"
        )
    );
    // Only the instrumented build links the runtime, and it cannot omit it.
    assert!(container::encoded_flags(run, CompiledStage::Instrumented, "znver3", None).is_err());
    assert!(
        container::encoded_flags(run, CompiledStage::Baseline, "znver3", Some(runtime)).is_err()
    );
    assert!(container::encoded_flags(run, CompiledStage::Pgo, "znver3", Some(runtime)).is_err());
    let pgo = container::encoded_flags(run, CompiledStage::Pgo, "znver3", None)?;
    assert_eq!(
        pgo,
        format!(
            "{baseline}\u{1f}-Cprofile-use=/optimize/pgo.profdata\u{1f}-Cllvm-args=-pgo-warn-missing-function"
        )
    );
    Ok(())
}

/// A container's PID 1 ignores the signals the Docker client proxies unless an
/// init process forwards them, so every campaign container starts one.
#[cfg(unix)]
#[test]
fn campaign_containers_run_under_an_init_that_forwards_cancellation() -> crate::TaskResult<()> {
    let command = container::base("sha256:synthetic", Path::new("/native run"))?;
    let args = arguments(&command);
    let position = |wanted: &str| args.iter().position(|argument| *argument == wanted);
    assert_eq!(command.get_program(), "docker");
    assert_eq!(position("run"), Some(0));
    assert!(matches!(
        (position("--init"), position("sha256:synthetic")),
        (Some(init), Some(image)) if init < image
    ));
    assert!(position("--rm").is_some());
    Ok(())
}

/// A signal that lands between steps only sets the cancellation flag, so the
/// next container must refuse to start: its Docker client would never see the
/// signal, and the container could outlive the campaign.
#[test]
fn no_campaign_container_starts_after_cancellation() {
    let refusal =
        match container::base_unless("sha256:synthetic", Path::new("/native run"), &|| true) {
            Ok(command) => format!("started {:?}", command.get_program()),
            Err(error) => error.to_string(),
        };
    assert_eq!(refusal, "campaign interrupted");
}

#[cfg(unix)]
#[test]
fn wrapper_preserves_root_arguments_freshness_request_and_exit_status()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{fs, os::unix::fs::PermissionsExt};
    struct Fixture(std::path::PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) {
            if let Err(error) = fs::remove_dir_all(&self.0) {
                eprintln!("wrapper fixture cleanup failed: {error}");
            }
        }
    }
    let directory =
        std::env::temp_dir().join(format!("cyhdev-build-wrapper-{}", std::process::id()));
    fs::create_dir(&directory)?;
    let fixture = Fixture(directory);
    let root = fixture.0.join("repository with spaces");
    let bin = fixture.0.join("bin");
    fs::create_dir(&root)?;
    fs::create_dir(&bin)?;
    fs::create_dir(root.join("tools"))?;
    fs::write(
        root.join("tools/build-nightly.sh"),
        include_str!("../../../build-nightly.sh"),
    )?;
    for (name, source) in [
        ("curl", "#!/bin/sh\nprintf %s 2026-12-04\n"),
        (
            "rustup",
            "#!/bin/sh\ntest \"$*\" = 'toolchain install nightly-2026-12-04 --profile minimal --no-self-update'\n",
        ),
    ] {
        let path = bin.join(name);
        fs::write(&path, source)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
    }
    let script = root.join("build_pgo_and_bolt.sh");
    fs::write(&script, include_str!("../../../../build_pgo_and_bolt.sh"))?;
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755))?;
    let cargo = bin.join("cargo");
    fs::write(
        &cargo,
        "#!/bin/sh\nprintf '%s\\n' \"$PWD\" \"$CYHDEV_OPT_LATEST_NIGHTLY\" \"$@\"\nexit 23\n",
    )?;
    fs::set_permissions(&cargo, fs::Permissions::from_mode(0o755))?;
    for (passed, expected) in [
        (vec![], vec![]),
        (
            vec!["inputs with spaces/config.json"],
            vec!["inputs with spaces/config.json"],
        ),
        (
            vec!["config.json", "unexpected"],
            vec!["config.json", "unexpected"],
        ),
    ] {
        let output = Command::new(&script)
            .args(&passed)
            .current_dir(&fixture.0)
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
            .env("CYHDEV_OPT_LATEST_NIGHTLY", "0")
            .output()?;
        assert_eq!(output.status.code(), Some(23));
        let stdout = String::from_utf8(output.stdout)?;
        let mut lines = stdout.lines();
        assert_eq!(lines.next(), root.to_str());
        assert_eq!(lines.next(), Some("1"));
        assert_eq!(
            lines.take(8).collect::<Vec<_>>(),
            [
                "run",
                "--quiet",
                "--locked",
                "--release",
                "--package",
                "xtask",
                "--",
                "build-pgo-and-bolt"
            ]
        );
        assert_eq!(stdout.lines().skip(10).collect::<Vec<_>>(), expected);
    }
    let regular = root.join("build.sh");
    fs::write(&regular, include_str!("../../../../build.sh"))?;
    for script in [&regular, &script] {
        let invoke = || {
            Command::new("sh")
                .arg(script)
                .current_dir(&fixture.0)
                .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
                .env("RUSTUP_TOOLCHAIN", "stable")
                .output()
        };
        fs::write(
            &cargo,
            "#!/bin/sh\nprintf '%s %s' \"$RUSTUP_TOOLCHAIN\" \"$CYHDEV_BUILD_TOOLCHAIN\"\n",
        )?;
        let result = invoke()?;
        assert!(result.status.success());
        assert_eq!(result.stdout, b"nightly-2026-12-04 nightly-2026-12-04");
        let curl = bin.join("curl");
        fs::write(&curl, "#!/bin/sh\nexit 22\n")?;
        let failed = invoke()?;
        assert_eq!(failed.status.code(), Some(22));
        assert!(failed.stdout.is_empty());
        fs::write(curl, "#!/bin/sh\nprintf %s 2026-12-04\n")?;
    }
    Ok(())
}

#[test]
fn operator_helpers_use_release_with_locked_inputs_and_root_relative_paths() {
    let root = Path::new("/repository with spaces");
    let output = root.join("target/optimization-inputs/surface.json");
    let fixture = super::bootstrap::fixture_build_command(root);
    let exporter = super::inventory::export_command(root, &output);
    for command in [&fixture, &exporter] {
        let args = arguments(command);
        assert!(args.contains(&std::ffi::OsStr::new("--release")));
        assert!(args.contains(&std::ffi::OsStr::new("--locked")));
        assert_eq!(command.get_current_dir(), Some(root));
    }
    assert!(
        arguments(&fixture)
            .windows(2)
            .any(|pair| pair == ["--package", "optimization-fixtures"])
    );
    assert!(
        arguments(&exporter)
            .windows(2)
            .any(|pair| pair == ["--bin", "openapi-contracts"])
    );
    assert_eq!(
        arguments(&exporter).last().copied(),
        Some(output.as_os_str())
    );
}
