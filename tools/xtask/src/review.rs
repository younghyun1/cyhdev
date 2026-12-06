//! Deferred repository-wide verification commands.

use std::{env, path::Path, process::Command};

use crate::{
    TaskError, TaskResult, run_command, run_native_clippy, run_throughput_harness, run_wasm_clippy,
};

type ReviewStep = (&'static str, fn(&Path) -> TaskResult<()>);

/// Checks the formatting of every workspace package. With no hosted checks
/// this is the only format gate, so it takes the member list from Cargo
/// instead of naming packages: a new member is covered without an edit here.
/// The vendored EU5 checkout is excluded from the workspace and stays out.
pub(crate) fn run_format_check(root: &Path) -> TaskResult<()> {
    run_command(&mut format_check_command(root))
}

pub(crate) fn format_check_command(root: &Path) -> Command {
    let mut command = Command::new("cargo");
    command
        .args(["fmt", "--all", "--", "--check"])
        .current_dir(root);
    command
}

/// Package and feature selection for every native `cargo test` build.
///
/// Cargo unifies dependency features across the selected packages, so a
/// narrower selection compiles different dependency artifacts and relinks the
/// backend. The unit and database commands share this selection so the
/// database commands reuse the test binaries the unit suite already built.
pub(crate) const NATIVE_TEST_SELECTION: &[&str] = &[
    "--workspace",
    "--exclude",
    "block_breaker",
    "--exclude",
    "ray_tracer",
    "--all-features",
];

pub(crate) fn run_unit_tests(root: &Path) -> TaskResult<()> {
    run_command(
        Command::new("cargo")
            .args(["test", "--locked"])
            .args(NATIVE_TEST_SELECTION)
            .arg("--no-fail-fast")
            .current_dir(root),
    )
}

pub(crate) fn run_openapi_drift_check(root: &Path) -> TaskResult<()> {
    run_command(
        Command::new("cargo")
            .args([
                "run",
                "--locked",
                "--package",
                "rust-be-template",
                "--bin",
                "openapi-contracts",
                "--",
                "check",
            ])
            .current_dir(root),
    )
}

pub(crate) fn run_frontend_checks(root: &Path) -> TaskResult<()> {
    let frontend = root.join("solid-csr-spa-template");
    run_command(
        Command::new("npm")
            .args(["ci", "--no-audit", "--no-fund"])
            .current_dir(&frontend),
    )?;
    let checks: [(&str, &[&str]); 6] = [
        ("typecheck", &["run", "typecheck"]),
        // The application project does not cover the browser specs, the build
        // plugin, or the Vite and Playwright configuration; this one does.
        ("tooling typecheck", &["run", "typecheck:tooling"]),
        ("lint", &["run", "lint", "--", "--max-warnings", "0"]),
        ("unit tests", &["run", "test"]),
        ("optimization driver", &["run", "optimization:check"]),
        ("build", &["run", "build"]),
    ];
    let mut failures = Vec::new();
    for (name, arguments) in checks {
        let result = run_command(Command::new("npm").args(arguments).current_dir(&frontend));
        if let Err(error) = result {
            failures.push(format!("{name}: {error}"));
        }
    }
    finish_operation("frontend checks", failures)
}

pub(crate) fn run_image_smoke(root: &Path) -> TaskResult<()> {
    // The smoke target compiles current sources in a non-release profile and
    // validates the runtime image layout without requiring deployment secrets.
    run_command(
        Command::new("docker")
            .args([
                "build",
                "--pull",
                "--target",
                "smoke",
                "--file",
                "rust-be-template/Dockerfile",
                "--tag",
                "cyhdev-backend:smoke",
                ".",
            ])
            .current_dir(root),
    )
}

pub(crate) fn run_secret_scan(root: &Path) -> TaskResult<()> {
    crate::secret_scan::run(root)
}

pub(crate) fn run_final_review(root: &Path) -> TaskResult<()> {
    // A failed producer must not leave an older passing report available to
    // the final evidence check.
    crate::evidence_manifest::clear_runtime_receipts(root)?;
    let steps: [ReviewStep; 11] = [
        ("format", run_format_check),
        ("Clippy", run_clippy),
        ("unit tests", run_unit_tests),
        ("OpenAPI drift", run_openapi_drift_check),
        ("frontend checks", run_frontend_checks),
        (
            "database integration",
            crate::database_review::run_database_integration,
        ),
        (
            "migration rollback",
            crate::database_review::run_migration_rollback,
        ),
        ("image smoke", run_image_smoke),
        ("throughput thresholds", run_throughput_thresholds),
        ("secret scan", run_secret_scan),
        ("evidence manifest", crate::evidence_manifest::run),
    ];
    let mut failures = Vec::new();
    for (name, step) in steps {
        println!("==> {name}");
        if let Err(error) = step(root) {
            failures.push(format!("{name}: {error}"));
        }
    }
    finish_operation("final review", failures)
}

fn run_clippy(root: &Path) -> TaskResult<()> {
    run_native_clippy(root)?;
    run_wasm_clippy(root)
}

fn run_throughput_thresholds(root: &Path) -> TaskResult<()> {
    // Keep the portable fixture as a harness regression, then require the
    // hardware-specific HTTP baseline for an actual backend capacity claim.
    let mut failures = Vec::new();
    if let Err(error) = run_throughput_harness(root, &[]) {
        failures.push(format!("fixture: {error}"));
    }
    if let Err(error) = run_http_throughput_thresholds(root) {
        failures.push(format!("HTTP: {error}"));
    }
    finish_operation("throughput thresholds", failures)
}

fn run_http_throughput_thresholds(root: &Path) -> TaskResult<()> {
    let target = required_environment_value("THROUGHPUT_HTTP_TARGET")?;
    let environment = required_environment_value("THROUGHPUT_HTTP_ENVIRONMENT")?;
    let thresholds = required_environment_value("THROUGHPUT_HTTP_THRESHOLDS")?;
    let output = match env::var("THROUGHPUT_HTTP_OUTPUT") {
        Ok(value) if !value.trim().is_empty() => value,
        Ok(_) | Err(env::VarError::NotPresent) => "target/throughput/backend-http.json".to_owned(),
        Err(env::VarError::NotUnicode(_)) => {
            return Err(TaskError(
                "THROUGHPUT_HTTP_OUTPUT must contain valid UTF-8".to_owned(),
            ));
        }
    };
    run_throughput_harness(
        root,
        &[
            "run".to_owned(),
            "--target".to_owned(),
            target,
            "--environment".to_owned(),
            environment,
            "--thresholds".to_owned(),
            thresholds,
            "--output".to_owned(),
            output,
        ],
    )
}

fn required_environment_value(key: &'static str) -> TaskResult<String> {
    match env::var(key) {
        Ok(value) if !value.trim().is_empty() => Ok(value),
        Ok(_) | Err(env::VarError::NotPresent) => Err(TaskError(format!(
            "{key} is required for the hardware-specific backend throughput gate"
        ))),
        Err(env::VarError::NotUnicode(_)) => {
            Err(TaskError(format!("{key} must contain valid UTF-8")))
        }
    }
}

fn finish_operation(operation: &str, failures: Vec<String>) -> TaskResult<()> {
    if failures.is_empty() {
        Ok(())
    } else {
        Err(TaskError(format!(
            "{operation} failed:\n  {}",
            failures.join("\n  ")
        )))
    }
}
