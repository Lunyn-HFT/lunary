#![forbid(unsafe_code)]

#[cfg(feature = "allocator")]
#[path = "../allocator.rs"]
mod allocator;
#[path = "../bench/mod.rs"]
mod bench;

fn main() {
    if let Err(err) = bench::config::parse_cli_args().and_then(|action| match action {
        bench::config::Action::Help => {
            print!("{}", bench::config::USAGE);
            Ok(())
        }
        bench::config::Action::Version => {
            println!("itch-bench {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        bench::config::Action::Run(args) => bench::run(args),
    }) {
        eprintln!("Error: {err}");
        std::process::exit(1);
    }
}
