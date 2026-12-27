//! What `get` writes to standard output.

use std::process::Command;

const SOURCE: &str = "GETIT_STDOUT_SOURCE";

/// Runs `get` on `source` in a child process and returns everything it wrote.
fn stdout_of_get(source: &str) -> String {
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "child", "--nocapture"])
        .env(SOURCE, source)
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("child ran"), "{stdout}");
    stdout
}

/// Does nothing unless `stdout_of_get` started it.
#[test]
fn child() {
    if let Ok(source) = std::env::var(SOURCE) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        assert!(runtime.block_on(getit::get(&source)).is_err());
        println!("child ran");
    }
}

#[test]
fn a_url_is_not_printed() {
    let stdout = stdout_of_get("gopher://user:hunter2-fake@localhost/f");
    assert!(!stdout.contains("hunter2-fake"), "{stdout}");
}

#[test]
fn a_path_is_not_printed() {
    let stdout = stdout_of_get("no-such-directory/hunter2-fake");
    assert!(!stdout.contains("hunter2-fake"), "{stdout}");
}
