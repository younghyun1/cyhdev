//! A single immutable builder and fixed container paths for every compilation.

use std::{path::Path, process::Command};

use crate::{TaskError, TaskResult, run_command};

use super::{nightly, process, state::CompiledStage};

pub(super) const TARGET: &str = "x86_64-unknown-linux-gnu";

pub(super) fn prepare(root: &Path, run: &Path, epoch: &str, name: &str) -> TaskResult<String> {
    // The image build is the first container work; a cancellation before it ends here.
    process::check_interrupted()?;
    let tag = format!("cyhdev-optimization:{name}");
    let toolchain = nightly::requested()?;
    run_command(&mut builder_command(
        root,
        epoch,
        &tag,
        toolchain.as_deref(),
    ))?;
    let image = process::output(
        Command::new("docker").args(["image", "inspect", "--format", "{{.Id}}", &tag]),
    )?;
    if !image.starts_with("sha256:") || image.len() != 71 {
        return Err(TaskError(
            "Docker did not return an immutable image identity".into(),
        ));
    }
    run_command(base(&image, run)?.args(["sh", "-eu", "-c", TOOLCHAIN_RECEIPT]))?;
    Ok(image)
}

/// Only the resolved compiler date varies; matching inputs retain Docker's cache.
pub(super) fn builder_command(
    root: &Path,
    epoch: &str,
    tag: &str,
    toolchain: Option<&str>,
) -> Command {
    let mut command = Command::new("docker");
    command
        .args([
            "build",
            "--pull",
            "--platform",
            "linux/amd64",
            "--file",
            "rust-be-template/Dockerfile",
            "--target",
            "optimization-builder",
            "--tag",
            tag,
            "--build-arg",
            &format!("APP_BUILD_EPOCH={epoch}"),
        ])
        .env("DOCKER_BUILDKIT", "1")
        .current_dir(root);
    if let Some(toolchain) = toolchain {
        command.args([
            "--build-arg",
            &format!("CYHDEV_BUILD_TOOLCHAIN={toolchain}"),
        ]);
    }
    command.arg(".");
    command
}

const TOOLCHAIN_RECEIPT: &str = r#"
rustc -Vv > /optimize/toolchain.txt
host=$(rustc -Vv | sed -n 's/^host: //p')
profdata="$(rustc --print sysroot)/lib/rustlib/$host/bin/llvm-profdata"
test -x "$profdata"
"$profdata" --version >> /optimize/toolchain.txt
/usr/lib/llvm-19/bin/llvm-bolt --version >> /optimize/toolchain.txt
test -s /usr/lib/llvm-19/lib/libbolt_rt_instr.a
sha256sum /usr/lib/llvm-19/bin/llvm-bolt "$profdata" /usr/lib/llvm-19/lib/libbolt_rt_instr.a >> /optimize/toolchain.txt
dpkg-query -W > /optimize/packages.txt
"#;

/// Network is disabled after locked dependencies and assets enter the image.
///
/// `--init` puts a small init process at PID 1. The kernel does not deliver
/// SIGINT or SIGTERM to a container's PID 1 unless that process installs
/// handlers, and Cargo installs none, so without it a cancelled campaign would
/// leave its release build running. The init forwards the signal the Docker
/// client proxies, and the container exits with the compiler.
///
/// A signal that arrives while no container runs (while profiles are hashed,
/// say) only sets the cancellation flag. Every container starts here, so this
/// is where the campaign stops instead of starting the next one, which would
/// never see that signal and could outlive the campaign.
pub(super) fn base(image: &str, run: &Path) -> TaskResult<Command> {
    base_unless(image, run, &process::interrupted)
}

/// [`base`] with the cancellation check supplied by the caller, so a test can
/// cancel without setting the process-wide flag that other tests read.
pub(super) fn base_unless(
    image: &str,
    run: &Path,
    cancelled: &dyn Fn() -> bool,
) -> TaskResult<Command> {
    if cancelled() {
        return Err(TaskError("campaign interrupted".into()));
    }
    let run_path = match run.to_str() {
        Some(path) if !path.contains(',') => path,
        _ => {
            return Err(TaskError(
                "optimization path must be UTF-8 without commas".into(),
            ));
        }
    };
    let mut command = Command::new("docker");
    command.args(["run", "--rm", "--init", "--network", "none"]);
    #[cfg(unix)]
    {
        let uid = process::output(Command::new("id").arg("-u"))?;
        let gid = process::output(Command::new("id").arg("-g"))?;
        command.args(["--user", &format!("{uid}:{gid}")]);
    }
    command.args([
        "--mount",
        &format!("type=bind,source={run_path},target=/optimize"),
        "--workdir",
        "/workspace",
        image,
    ]);
    Ok(command)
}

pub(super) fn compile(
    image: &str,
    run: &Path,
    stage: CompiledStage,
    cpu: &str,
    epoch: &str,
) -> TaskResult<()> {
    let flags = encoded_flags(run, stage, cpu)?;
    let stage = stage.stage();
    // All variants share CPU, linker, standard-library, LTO and panic settings.
    run_command(base(image, run)?.args([
        "env",
        &format!("CARGO_ENCODED_RUSTFLAGS={flags}"),
        &format!("CFLAGS=-march={cpu} -O3"),
        "CARGO_PROFILE_RELEASE_STRIP=false",
        "CARGO_INCREMENTAL=0",
        "CARGO_BUILD_JOBS=2",
        &format!("APP_BUILD_EPOCH={epoch}"),
        "cargo",
        "build",
        "--offline",
        "--locked",
        "--release",
        "--package",
        "rust-be-template",
        "--package",
        "minecraft-seed",
        "--bin",
        "rust-be-template",
        "--bin",
        "minecraft-seed",
        "--target",
        TARGET,
        "--target-dir",
        &format!("/optimize/cargo-{stage}"),
        "-Z",
        "build-std=core,alloc,std,panic_unwind",
        "-Z",
        "build-std-features=backtrace,panic-unwind",
    ]))?;
    for (binary, staged) in [
        ("rust-be-template", stage.binary()),
        ("minecraft-seed", stage.seed_binary()),
    ] {
        super::files::copy(
            &run.join(format!("cargo-{stage}/{TARGET}/release/{binary}")),
            &run.join(staged),
        )?;
    }
    super::artifacts::verify_elf(image, run, stage.binary(), false)
}

/// The prediction subprocess clears its environment, so its embedded default
/// must name the native run directory. Cargo's encoded argv preserves spaces.
pub(super) fn encoded_flags(run: &Path, stage: CompiledStage, cpu: &str) -> TaskResult<String> {
    let mut flags = vec![
        format!("-Ctarget-cpu={cpu}"),
        "-Cforce-frame-pointers=yes".into(),
        "-Clink-arg=-Wl,--emit-relocs".into(),
    ];
    match stage {
        CompiledStage::Baseline => {}
        CompiledStage::Instrumented => {
            flags.push(format!("-Cprofile-generate={}/raw/pgo", run.display()));
        }
        CompiledStage::Pgo => flags.extend([
            "-Cprofile-use=/optimize/pgo.profdata".into(),
            "-Cllvm-args=-pgo-warn-missing-function".into(),
        ]),
    }
    if flags.iter().any(|flag| flag.contains('\u{1f}')) {
        return Err(TaskError(
            "optimization paths cannot contain the argv separator".into(),
        ));
    }
    Ok(flags.join("\u{1f}"))
}

pub(super) fn merge_pgo(image: &str, run: &Path, profiles: &[String]) -> TaskResult<()> {
    let script = r#"host=$(rustc -Vv | sed -n 's/^host: //p'); exec "$(rustc --print sysroot)/lib/rustlib/$host/bin/llvm-profdata" merge --failure-mode=any -o /optimize/pgo.profdata "$@""#;
    run_command(
        base(image, run)?
            .args(["sh", "-eu", "-c", script, "profdata"])
            .args(profiles),
    )
}
