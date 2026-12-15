#[path = "src/build_mac.rs"]
mod build_mac;
fn main() {
    build_mac::compile();
}
