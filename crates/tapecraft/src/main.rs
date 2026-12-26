use std::{env, io, path::Path, process::ExitCode};
use tapecraft_core::{self as core, Access};

fn run(args: &[String]) -> Result<(), String> {
    match args {
        [] => return tapecraft_ui::run(),
        [flag] if flag == "--version" => println!("TapeCraft {}", core::VERSION),
        [flag] if flag == "--help" => {
            println!(
                "TapeCraft {}\n  tapecraft\n  tapecraft commands\n  tapecraft run NAME [JSON]\n  tapecraft mcp --automation-read-root PATH --automation-write-root PATH",
                core::VERSION
            );
            for s in core::COMMANDS {
                println!("  {:<22} {}", s.name, s.help)
            }
        }
        [command] if command == "commands" => {
            println!("{}", serde_json::Value::Array(core::tools()))
        }
        [command, name, rest @ ..] if command == "run" && rest.len() <= 1 => {
            let args = serde_json::from_str(rest.first().map_or("{}", String::as_str))
                .map_err(|e| e.to_string())?;
            let out = core::execute(name, args, &Access::local())?;
            println!(
                "{}",
                serde_json::to_string(&out).map_err(|e| e.to_string())?
            );
        }
        [command, read_key, read, write_key, write]
            if command == "mcp"
                && read_key == "--automation-read-root"
                && write_key == "--automation-write-root" =>
        {
            let access = Access::restricted(Path::new(read), Path::new(write))?;
            tapecraft_mcp::serve(io::stdin().lock(), io::stdout().lock(), access)
                .map_err(|e| e.to_string())?;
        }
        _ => {
            return Err(
                "Use tapecraft --help. MCP requires explicit absolute read and write roots.".into(),
            );
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match run(&env::args().skip(1).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("TapeCraft: {message}");
            ExitCode::FAILURE
        }
    }
}
