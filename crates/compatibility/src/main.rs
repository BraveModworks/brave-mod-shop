use bms_compatibility::{inspect_file, recognize_reference, ReferenceStatus, REFERENCE_VERSION};
use std::path::Path;
use std::process::ExitCode;

fn usage() {
    eprintln!("Usage: bms-probe <chrome.dll>");
    eprintln!("Read-only diagnostic. Never launches or modifies Brave.");
    eprintln!(
        "Exit 0 = inspected, 1 = invalid/unreadable, 2 = usage error. No exit grants activation."
    );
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
    match inspect_file(Path::new(&args[0])) {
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
