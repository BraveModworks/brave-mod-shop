use bms_compatibility::{
    inspect_file, inspect_linux_file, recognize_reference, ReferenceStatus, REFERENCE_VERSION,
};
use std::process::ExitCode;
use std::{fs::File, io::Read, path::Path};

fn usage() {
    eprintln!("Usage: bms-probe <chrome.dll | Linux brave executable>");
    eprintln!("Read-only diagnostic. Never launches or modifies Brave.");
    eprintln!(
        "Exit 0 = inspected, 1 = invalid/unreadable, 2 = usage error. No exit grants activation."
    );
}

fn is_elf(path: &Path) -> bool {
    let mut magic = [0; 4];
    File::open(path).is_ok_and(|mut file| file.read_exact(&mut magic).is_ok())
        && magic == *b"\x7fELF"
}

fn probe_linux(path: &Path) -> ExitCode {
    match inspect_linux_file(path) {
        Ok(image) => {
            println!("platform=linux-{}", image.arch);
            println!("build_id={}", image.build_id);
            println!("brave={}", image.brave);
            println!("chromium={}", image.chromium);
            println!("activation=disabled");
            println!("activation_reason=no-approved-adapter-registry");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            eprintln!("activation=disabled");
            ExitCode::from(1)
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() == 1 && args[0] == "--help" {
        usage();
        return ExitCode::SUCCESS;
    }
    if args.len() != 1 {
        usage();
        return ExitCode::from(2);
    }
    let path = Path::new(&args[0]);
    if is_elf(path) {
        return probe_linux(path);
    }
    match inspect_file(path) {
        Ok(image) => {
            let status = recognize_reference(&image);
            println!("machine={:#06x}", image.codeview.machine);
            println!("pdb={}", image.codeview.pdb);
            println!("guid={}", image.codeview.guid);
            println!("age={}", image.codeview.age);
            println!("size={}", image.size);
            println!("sha256={}", image.sha256);
            println!("reference={}", status.as_str());
            if status == ReferenceStatus::ExactReference {
                println!("reference_version={REFERENCE_VERSION}");
            }
            println!("activation=disabled");
            println!("activation_reason=no-approved-adapter-registry");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            eprintln!("activation=disabled");
            ExitCode::from(1)
        }
    }
}
