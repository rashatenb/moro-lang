use std::env;
use std::fs;
use std::process;

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 3 {
        eprintln!("Usage: moro run <file.moro>");
        process::exit(1);
    }

    match args[1].as_str() {
        "run" => {
            let path = &args[2];
            let source = match fs::read_to_string(path) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("Error reading {}: {}", path, e);
                    process::exit(1);
                }
            };
            if let Err(e) = moro::run(&source, path) {
                eprintln!("{}", e);
                process::exit(1);
            }
        }
        "check" => {
            let path = &args[2];
            let source = match fs::read_to_string(path) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("Error reading {}: {}", path, e);
                    process::exit(1);
                }
            };
            if let Err(e) = moro::check(&source, path) {
                eprintln!("{}", e);
                process::exit(1);
            }
            println!("OK");
        }
        cmd => {
            eprintln!("Unknown command: {}", cmd);
            process::exit(1);
        }
    }
}
