use std::env;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("TARGET")
        .map(|target| target.contains("windows"))
        .unwrap_or(false)
    {
        println!("cargo:rerun-if-changed=windows/rubusvm.rc");
        println!("cargo:rerun-if-changed=assets/rubusvm.ico");
        println!("cargo:rustc-link-lib=gdi32");

        let manifest_dir =
            PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("manifest dir is set"));
        let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR is set"));
        let rc_file = manifest_dir.join("windows").join("rubusvm.rc");
        let rc_object = out_dir.join("rubusvm.rc.res");
        let windres = env::var("WINDRES").unwrap_or_else(|_| {
            if cfg!(windows) {
                "windres".to_string()
            } else {
                "x86_64-w64-mingw32-windres".to_string()
            }
        });

        match Command::new(&windres)
            .current_dir(&manifest_dir)
            .arg("--input-format=rc")
            .arg("--output-format=coff")
            .arg(&rc_file)
            .arg(&rc_object)
            .status()
        {
            Ok(status) if status.success() => {
                println!("cargo:rustc-link-arg-bin=lkgr_vm={}", rc_object.display());
            }
            Ok(status) => {
                panic!("failed to compile Windows icon resource with {windres}: {status}");
            }
            Err(error) => {
                panic!("failed to run {windres} for Windows icon resource: {error}");
            }
        }
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("manifest dir is set"));
    let target_dir = env::var("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| manifest_dir.join("target"));
    let profile = env::var("PROFILE").unwrap_or_else(|_| "debug".to_string());
    let target_triple = env::var("TARGET").unwrap_or_else(|_| host_triple());
    let host_triple = host_triple();
    let binary_root = if target_triple == host_triple {
        target_dir.join(&profile)
    } else {
        target_dir.join(&target_triple).join(&profile)
    };
    let release_root = if target_triple == host_triple {
        target_dir.join("releases")
    } else {
        target_dir.join(&target_triple).join("releases")
    };
    let package_name = env::var("CARGO_PKG_NAME").unwrap_or_else(|_| "lkgr_vm".to_string());
    let source = binary_root.join(format!("{package_name}{}", executable_suffix()));
    let destination = release_root.join(format!("{}.exe", format_timestamp(now_timestamp())));
    let windows_destination = windows_safe_destination(&destination);

    spawn_copy_worker(source.clone(), destination.clone());
    spawn_copy_worker(source, windows_destination);
}

fn windows_safe_destination(destination: &PathBuf) -> PathBuf {
    let file_name = destination
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("rubusvm.exe")
        .replace(':', "-");
    destination.with_file_name(file_name)
}

fn spawn_copy_worker(source: PathBuf, destination: PathBuf) {
    let destination_dir = destination
        .parent()
        .expect("release destination has a parent")
        .to_path_buf();
    let source = shell_quote(&source.to_string_lossy());
    let destination = shell_quote(&destination.to_string_lossy());
    let destination_dir = shell_quote(&destination_dir.to_string_lossy());

    #[cfg(windows)]
    let command = format!(
        "while (-not (Test-Path -LiteralPath {source})) {{ Start-Sleep -Milliseconds 250 }}; New-Item -ItemType Directory -Force -Path {destination_dir} | Out-Null; Copy-Item -LiteralPath {source} -Destination {destination} -Force;"
    );
    #[cfg(windows)]
    let _ = Command::new("powershell")
        .arg("-NoProfile")
        .arg("-Command")
        .arg(command)
        .spawn();

    #[cfg(unix)]
    let worker = format!(
        "mkdir -p {destination_dir}; size=0; for i in $(seq 1 480); do if [ -f {source} ]; then new_size=$(stat -c%s {source} 2>/dev/null || echo 0); if [ \"$new_size\" -gt 0 ] && [ \"$new_size\" = \"$size\" ]; then break; fi; size=$new_size; fi; sleep 0.25; done; cp -f {source} {destination};"
    );
    #[cfg(unix)]
    let command = format!("nohup sh -c {} >/dev/null 2>&1 &", shell_quote(&worker));
    #[cfg(unix)]
    let _ = Command::new("sh").arg("-c").arg(command).spawn();
}

fn executable_suffix() -> &'static str {
    #[cfg(windows)]
    {
        ".exe"
    }
    #[cfg(not(windows))]
    {
        ""
    }
}

fn host_triple() -> String {
    env::var("HOST").unwrap_or_else(|_| {
        #[cfg(target_os = "windows")]
        {
            "x86_64-pc-windows-gnu".to_string()
        }
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        {
            "x86_64-unknown-linux-gnu".to_string()
        }
        #[cfg(not(any(
            all(target_os = "linux", target_arch = "x86_64"),
            target_os = "windows"
        )))]
        {
            "unknown".to_string()
        }
    })
}

fn now_timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn format_timestamp(timestamp: u64) -> String {
    let days = timestamp / 86_400;
    let seconds = timestamp % 86_400;
    let hours = seconds / 3_600;
    let minutes = (seconds % 3_600) / 60;

    let mut days_since = days;
    let mut year = 1970_u32;
    loop {
        let year_days = if is_leap(year) { 366 } else { 365 };
        if days_since < year_days {
            break;
        }
        days_since -= year_days;
        year += 1;
    }

    let month_days: [u64; 12] = [
        31,
        if is_leap(year) { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let mut month = 1_u32;
    for days_in_month in month_days {
        if days_since < days_in_month {
            break;
        }
        days_since -= days_in_month;
        month += 1;
    }

    format!(
        "{:02}.{:02}.{:02}_{:02}:{:02}",
        days_since + 1,
        month,
        year % 100,
        hours,
        minutes
    )
}

fn is_leap(year: u32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}
