use std::path::Path;
use std::process::Command;

fn main() {
    println!("cargo::rerun-if-changed=Cargo.toml");

    let git_dir = Path::new(".git");
    let head_path = git_dir.join("HEAD");
    if head_path.exists() {
        println!("cargo::rerun-if-changed=.git/HEAD");
        if let Ok(head) = std::fs::read_to_string(&head_path)
            && let Some(ref_path) = head.trim().strip_prefix("ref: ")
        {
            let full_ref = git_dir.join(ref_path);
            if full_ref.exists() {
                println!("cargo::rerun-if-changed=.git/{ref_path}");
            }
        }
    }

    let git_sha = Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".to_string());

    println!("cargo::rustc-env=SHIPDECK_GIT_SHA={git_sha}");
}
