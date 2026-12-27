//! Example binary.

#[cfg(target_os = "linux")]
mod security;

fn main() {
    #[cfg(target_os = "linux")]
    security::apply(
        std::env::var_os("TEMPLATE_SECURITY_DIAGNOSTICS").as_deref()
            == Some(std::ffi::OsStr::new("1")),
    );
    println!("{}", template::greet("world"));
}
