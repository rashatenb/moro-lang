use std::env;
use std::fs;
use std::process;

// Public version is two-component (`v1.2`); Cargo itself requires `1.2.0` in Cargo.toml.
const VERSION: &str = "2.0";

fn main() {
    // Run on a thread with a large stack: the recursive-descent parser and the
    // tree-walking interpreter recurse with expression nesting depth, and the
    // default main-thread stack overflows (host abort) on deeply nested code.
    let spawned = std::thread::Builder::new()
        .name("moro-main".to_string())
        .stack_size(512 * 1024 * 1024)
        .spawn(run_main);
    match spawned {
        Ok(handle) => {
            if handle.join().is_err() {
                process::exit(1);
            }
        }
        Err(_) => run_main(),
    }
}

fn run_main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        print_usage();
        process::exit(1);
    }

    match args[1].as_str() {
        "-h" | "--help" | "help" => {
            print_usage();
            return;
        }
        "-v" | "-V" | "--version" | "version" => {
            println!("moro v{}", VERSION);
            println!("WARNING: This is a beta version of Moro. Many features are missing and there are limitations.");
            return;
        }
        "repl" => {
            if let Err(e) = moro::repl() {
                eprintln!("{}", e);
                process::exit(1);
            }
            return;
        }
        "fmt" => {
            let rest: Vec<&String> = args[2..].iter().filter(|a| a.as_str() != "--check").collect();
            let check = args[2..].iter().any(|a| a == "--check");
            let Some(file) = rest.first() else {
                eprintln!("Error: missing <file>");
                print_usage();
                process::exit(1);
            };
            match moro::format_file(file, check) {
                Ok(true) if check => {
                    println!("{} needs formatting", file);
                    process::exit(1);
                }
                Ok(true) => println!("Formatted {}", file),
                Ok(false) => {}
                Err(e) => {
                    eprintln!("{}", e);
                    process::exit(1);
                }
            }
            return;
        }
        _ => {}
    }

    if !matches!(args[1].as_str(), "run" | "check" | "build" | "bcrun" | "bcbuild") {
        eprintln!("Unknown command: {}", args[1]);
        print_usage();
        process::exit(1);
    }

    if args.len() < 3 {
        eprintln!("Error: missing <file>");
        print_usage();
        process::exit(1);
    }

    let cmd = args[1].as_str();
    let path = &args[2];
    let prog_args = parse_prog_args(&args);

    match cmd {
        "run" => {
            let source = read_source(path);
            if let Err(e) = moro::run_with_args(&source, path, &prog_args) {
                eprintln!("{}", e);
                process::exit(1);
            }
        }
        "check" => {
            let source = read_source(path);
            if let Err(e) = moro::check(&source, path) {
                eprintln!("{}", e);
                process::exit(1);
            }
            println!("OK");
        }
        "build" => {
            let source = read_source(path);
            let out = parse_out(&args).unwrap_or_else(|| default_out(path, "exe"));
            if let Err(e) = moro::build(&source, path, &out) {
                eprintln!("{}", e);
                process::exit(1);
            }
            println!("Built {}", out);
        }
        "bcrun" => {
            if path.ends_with(".morobc") {
                if let Err(e) = moro::run_bytecode_file_with_args(path, &prog_args) {
                    eprintln!("{}", e);
                    process::exit(1);
                }
            } else {
                let source = read_source(path);
                if let Err(e) = moro::run_bytecode_with_args(&source, path, &prog_args) {
                    eprintln!("{}", e);
                    process::exit(1);
                }
            }
        }
        "bcbuild" => {
            let source = read_source(path);
            let out = parse_out(&args).unwrap_or_else(|| default_out(path, "morobc"));
            if let Err(e) = moro::build_bytecode(&source, path, &out) {
                eprintln!("{}", e);
                process::exit(1);
            }
            println!("Built {}", out);
        }
        _ => {
            eprintln!("Unknown command: {}", cmd);
            print_usage();
            process::exit(1);
        }
    }
}

fn print_usage() {
    eprintln!("Moro v{} (beta) - a small memory-safe language", VERSION);
    eprintln!("WARNING: This is a beta version. Many features are missing and there are limitations.");
    eprintln!();
    eprintln!("Usage:");
    eprintln!("  moro run <file.moro> [-- args...]       Run with interpreter");
    eprintln!("  moro check <file.moro>                  Parse + typecheck");
    eprintln!("  moro build <file.moro> [-o out]         Build native .exe via C+gcc");
    eprintln!("  moro bcrun <file.moro|.morobc> [-- ...] Run bytecode VM (no gcc)");
    eprintln!("  moro bcbuild <file.moro> [-o out]       Compile to .morobc bytecode");
    eprintln!("  moro fmt [--check] <file.moro>          Format source in place (--check: verify only)");
    eprintln!("  moro repl                               Interactive session");
    eprintln!("  moro --help                             Show this help");
    eprintln!("  moro --version                          Show version");
}

fn read_source(path: &str) -> String {
    match fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Error reading {}: {}", path, e);
            process::exit(1);
        }
    }
}

fn parse_out(args: &[String]) -> Option<String> {
    let mut i = 3;
    while i < args.len() {
        if args[i] == "--" { break; }
        if args[i] == "-o" && i + 1 < args.len() {
            return Some(args[i + 1].clone());
        }
        i += 1;
    }
    None
}

fn parse_prog_args(args: &[String]) -> Vec<String> {
    if let Some(pos) = args.iter().position(|a| a == "--") {
        args[pos + 1..].to_vec()
    } else {
        Vec::new()
    }
}

fn default_out(path: &str, ext: &str) -> String {
    let p = std::path::Path::new(path);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("out");
    format!("{}.{}", stem, ext)
}
