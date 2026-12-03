use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn run(cmd: &mut Command, context: &str) {
    let status = cmd
        .status()
        .unwrap_or_else(|e| panic!("failed to spawn {context}: {e}"));
    if !status.success() {
        panic!("{context} exited with status {status}");
    }
}

fn prepare_mnn_source(manifest_dir: &Path, out_dir: &Path) -> PathBuf {
    let mnn_src = out_dir.join("mnn-src");
    let marker = mnn_src.join(".compat-patched");
    if marker.exists() {
        return mnn_src;
    }

    if mnn_src.exists() {
        fs::remove_dir_all(&mnn_src).expect("failed to clean stale mnn-src");
    }

    if let Some(custom_dir) = env::var_os("MNN_SOURCE_DIR") {
        let custom_path = PathBuf::from(&custom_dir);
        if !custom_path.join("CMakeLists.txt").exists() {
            panic!(
                "MNN_SOURCE_DIR ({}) does not contain CMakeLists.txt",
                custom_path.display()
            );
        }
        // Clone locally if it is a git repo so working tree isn't mutated, or fallback to copy.
        if custom_path.join(".git").exists() {
            let repo_url = format!("file://{}", custom_path.display());
            let mut cmd = Command::new("git");
            cmd.args(["clone", "--depth", "1", &repo_url])
                .arg(&mnn_src);
            run(&mut cmd, "git clone MNN_SOURCE_DIR");
        } else {
            copy_dir_all(&custom_path, &mnn_src);
        }
    } else if Path::new("/tmp/MNN/.git").exists() {
        let mut cmd = Command::new("git");
        cmd.args([
            "clone",
            "--depth",
            "1",
            "--branch",
            "3.6.2",
            "file:///tmp/MNN",
        ])
        .arg(&mnn_src);
        run(&mut cmd, "git clone local /tmp/MNN");
    } else {
        let mut cmd = Command::new("git");
        cmd.args([
            "clone",
            "--depth",
            "1",
            "--branch",
            "3.6.2",
            "https://github.com/alibaba/MNN.git",
        ])
        .arg(&mnn_src);
        run(&mut cmd, "git clone alibaba/MNN 3.6.2");
    }

    let patch_path = manifest_dir.join("patches/mnn-3.6.2-compat.patch");
    // Apply compatibility patch (idempotent check in case MNN_SOURCE_DIR already included it).
    let already_applied = Command::new("git")
        .arg("-C")
        .arg(&mnn_src)
        .args(["apply", "--reverse", "--check"])
        .arg(&patch_path)
        .status()
        .is_ok_and(|s| s.success());
    if !already_applied {
        let mut apply_cmd = Command::new("git");
        apply_cmd
            .arg("-C")
            .arg(&mnn_src)
            .arg("apply")
            .arg(&patch_path);
        if !mnn_src.join(".git").exists() {
            apply_cmd.arg("--directory").arg(&mnn_src);
        }
        run(&mut apply_cmd, "git apply mnn-3.6.2-compat.patch");
    }

    fs::write(&marker, b"3.6.2-compat\n").expect("failed to write .compat-patched marker");
    mnn_src
}

fn copy_dir_all(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).expect("create_dir_all failed");
    for entry in fs::read_dir(src).expect("read_dir failed") {
        let entry = entry.expect("dir entry failed");
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str == ".git" || name_str.starts_with("build") {
            continue;
        }
        let target = dst.join(&name);
        if entry.file_type().expect("file_type failed").is_dir() {
            copy_dir_all(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).expect("fs::copy failed");
        }
    }
}

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();

    println!("cargo:rerun-if-env-changed=MNN_SOURCE_DIR");
    println!("cargo:rerun-if-changed=CMakeLists.txt");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=patches/mnn-3.6.2-compat.patch");
    println!("cargo:rerun-if-changed=vendor/stream-asr/stream_asr.cpp");
    println!("cargo:rerun-if-changed=vendor/stream-asr/config.h");

    let mnn_src = prepare_mnn_source(&manifest_dir, &out_dir);
    let cmake_build_dir = out_dir.join("cmake-build");

    let mut cfg = Command::new("cmake");
    cfg.arg("-S")
        .arg(&manifest_dir)
        .arg("-B")
        .arg(&cmake_build_dir)
        .arg("-DCMAKE_BUILD_TYPE=Release")
        .arg(format!("-DMNN_SOURCE_DIR={}", mnn_src.display()));

    if target_os == "macos" {
        let osx_arch = match target_arch.as_str() {
            "aarch64" => Some("arm64"),
            "x86_64" => Some("x86_64"),
            _ => None,
        };
        if let Some(arch) = osx_arch {
            cfg.arg(format!("-DCMAKE_OSX_ARCHITECTURES={arch}"));
        }
        if let Ok(deploy_target) = env::var("MACOSX_DEPLOYMENT_TARGET") {
            cfg.arg(format!("-DCMAKE_OSX_DEPLOYMENT_TARGET={deploy_target}"));
        }
    }

    run(&mut cfg, "cmake configure stream-asr-native");

    let jobs = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    let mut build = Command::new("cmake");
    build
        .arg("--build")
        .arg(&cmake_build_dir)
        .arg("--config")
        .arg("Release")
        .arg("--target")
        .arg("stream_asr_native")
        .arg("-j")
        .arg(jobs.to_string());
    run(&mut build, "cmake build stream-asr-native");

    let lib_dir = cmake_build_dir.join("lib");
    println!("cargo:rustc-link-search=native={}", lib_dir.display());
    println!("cargo:rustc-link-lib=static=stream_asr_native");
    println!("cargo:rustc-link-lib=static=MNN");

    if target_os == "macos" || target_os == "freebsd" {
        println!("cargo:rustc-link-lib=c++");
    } else if target_os == "linux" {
        println!("cargo:rustc-link-lib=stdc++");
    }
}
