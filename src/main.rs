use std::env;
use std::fs;
use std::process;

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 3 {
        eprintln!("Usage: moro <run|check|build|bcrun> <file.moro> [-o out.exe]");
        process::exit(1);
    }

    let cmd = args[1].as_str();
    let path = &args[2];
    let source = match fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Error reading {}: {}", path, e);
            process::exit(1);
        }
    };

    match cmd {
        "run" => {
            if let Err(e) = moro::run(&source, path) {
                eprintln!("{}", e);
                process::exit(1);
            }
        }
        "check" => {
            if let Err(e) = moro::check(&source, path) {
                eprintln!("{}", e);
                process::exit(1);
            }
            println!("OK");
        }
        "build" => {
            let out = parse_out(&args).unwrap_or_else(|| default_out(path));
            if let Err(e) = moro::build(&source, path, &out) {
                eprintln!("{}", e);
                process::exit(1);
            }
            println!("Built {}", out);
        }
        "bcrun" => {
            if let Err(e) = moro::run_bytecode(&source, path) {
                eprintln!("{}", e);
                process::exit(1);
            }
        }
        _ => {
            eprintln!("Unknown command: {}", cmd);
            process::exit(1);
        }
    }
}

fn parse_out(args: &[String]) -> Option<String> {
    let mut i = 3;
    while i < args.len() {
        if args[i] == "-o" && i + 1 < args.len() {
            return Some(args[i + 1].clone());
        }
        i += 1;
    }
    None
}

fn default_out(path: &str) -> String {
    let p = std::path::Path::new(path);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("out");
    format!("{}.exe", stem)
}
