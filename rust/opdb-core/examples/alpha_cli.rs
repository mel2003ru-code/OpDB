//! Experimental Linux LSM CLI: every command opens, operates, and closes.
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(message) = opdb_core::alpha_cli::run(&args, &mut std::io::stdout()) {
        eprintln!("opdb alpha CLI: {message}");
        std::process::exit(2);
    }
}
