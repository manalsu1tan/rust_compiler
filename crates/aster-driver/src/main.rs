use aster_ast::Program;
use aster_hir::{
    lower as lower_hir, pretty_print_program_with_analysis as print_hir,
    verify_program as verify_hir,
};
use aster_lexer::lex;
use aster_mir::{
    lower as lower_mir, optimize_program as optimize_mir,
    pretty_print_program_with_analysis as print_mir, verify_program as verify_mir,
};
use aster_parser::parse;
use aster_sema::analyze;
use std::{env, fs, process::ExitCode};

fn main() -> ExitCode {
    match run(env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: Vec<String>) -> Result<(), String> {
    match args.as_slice() {
        [command, path] if command == "emit-tokens" => {
            let source = read_source(path)?;
            let result = lex(&source);

            for token in result.tokens {
                println!("{:?} @ {}", token.kind, token.span);
            }
            if !result.diagnostics.is_empty() {
                eprintln!("lex diagnostics:");
                for diagnostic in result.diagnostics {
                    eprintln!("{diagnostic}");
                }
                return Err("lexing failed".into());
            }
            Ok(())
        }
        [command, path] if command == "parse" => {
            let source = read_source(path)?;
            let result = parse(&source);
            print_program(&result.program);
            if !result.diagnostics.is_empty() {
                eprintln!("parse diagnostics:");
                for diagnostic in result.diagnostics {
                    eprintln!("{diagnostic}");
                }
                return Err("parsing failed".into());
            }
            Ok(())
        }
        [command, path] if command == "check" => {
            let source = read_source(path)?;
            let parsed = parse(&source);
            if !parsed.diagnostics.is_empty() {
                eprintln!("parse diagnostics:");
                for diagnostic in parsed.diagnostics {
                    eprintln!("{diagnostic}");
                }
                return Err("parsing failed".into());
            }

            let analysis = analyze(&parsed.program);
            if analysis.has_errors() {
                eprintln!("semantic diagnostics:");
                for diagnostic in analysis.diagnostics {
                    eprintln!("{diagnostic}");
                }
                return Err("semantic analysis failed".into());
            }

            println!("semantic check succeeded");
            println!("symbols:");
            println!("{}", analysis.format_symbol_table());
            Ok(())
        }
        [command, path] if command == "emit-hir" => {
            let source = read_source(path)?;
            let parsed = parse(&source);
            if !parsed.diagnostics.is_empty() {
                eprintln!("parse diagnostics:");
                for diagnostic in parsed.diagnostics {
                    eprintln!("{diagnostic}");
                }
                return Err("parsing failed".into());
            }

            let analysis = analyze(&parsed.program);
            if analysis.has_errors() {
                eprintln!("semantic diagnostics:");
                for diagnostic in analysis.diagnostics {
                    eprintln!("{diagnostic}");
                }
                return Err("semantic analysis failed".into());
            }

            let hir = lower_hir(&parsed.program, &analysis);
            if let Err(errors) = verify_hir(&hir, &analysis) {
                eprintln!("hir verification errors:");
                for error in errors {
                    eprintln!("{}", error.message);
                }
                return Err("hir verification failed".into());
            }
            println!("{}", print_hir(&hir, &analysis));
            Ok(())
        }
        [command, path] if command == "emit-mir" => {
            let source = read_source(path)?;
            let parsed = parse(&source);
            if !parsed.diagnostics.is_empty() {
                eprintln!("parse diagnostics:");
                for diagnostic in parsed.diagnostics {
                    eprintln!("{diagnostic}");
                }
                return Err("parsing failed".into());
            }

            let analysis = analyze(&parsed.program);
            if analysis.has_errors() {
                eprintln!("semantic diagnostics:");
                for diagnostic in analysis.diagnostics {
                    eprintln!("{diagnostic}");
                }
                return Err("semantic analysis failed".into());
            }

            let hir = lower_hir(&parsed.program, &analysis);
            let mir = lower_mir(&hir);
            if let Err(errors) = verify_mir(&mir) {
                eprintln!("mir verification errors:");
                for error in errors {
                    eprintln!("{}", error.message);
                }
                return Err("mir verification failed".into());
            }
            println!("{}", print_mir(&mir, &analysis));
            Ok(())
        }
        [command, path] if command == "optimize-mir" => {
            let source = read_source(path)?;
            let parsed = parse(&source);
            if !parsed.diagnostics.is_empty() {
                eprintln!("parse diagnostics:");
                for diagnostic in parsed.diagnostics {
                    eprintln!("{diagnostic}");
                }
                return Err("parsing failed".into());
            }

            let analysis = analyze(&parsed.program);
            if analysis.has_errors() {
                eprintln!("semantic diagnostics:");
                for diagnostic in analysis.diagnostics {
                    eprintln!("{diagnostic}");
                }
                return Err("semantic analysis failed".into());
            }

            let hir = lower_hir(&parsed.program, &analysis);
            let mut mir = lower_mir(&hir);
            let reports = optimize_mir(&mut mir).map_err(|error| {
                let mut rendered = format!("{}\n", error.stage);
                for verify_error in error.verifier_errors {
                    rendered.push_str(&verify_error.message);
                    rendered.push('\n');
                }
                rendered
            })?;
            println!("pass reports:");
            for report in reports {
                println!("{}: {} changed function(s)", report.pass_name, report.changed_functions);
            }
            println!();
            println!("{}", print_mir(&mir, &analysis));
            Ok(())
        }
        _ => Err(usage()),
    }
}

fn read_source(path: &str) -> Result<String, String> {
    fs::read_to_string(path).map_err(|err| format!("failed to read `{path}`: {err}"))
}

fn usage() -> String {
    "usage: aster <emit-tokens|parse|check|emit-hir|emit-mir|optimize-mir> <path>".into()
}

fn print_program(program: &Program) {
    println!("{program:#?}");
}
