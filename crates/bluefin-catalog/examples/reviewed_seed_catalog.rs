//! Emit the exact reviewed offline metadata used by packaged non-WASM clients.
fn main() {
    match bluefin_catalog::seed_catalog::manifest() {
        Ok(value) => println!("{value}"),
        Err(message) => {
            eprintln!("{message}");
            std::process::exit(1);
        }
    }
}
