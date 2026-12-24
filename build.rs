// Cargo runs this small program before it compiles the service. SQLx puts the
// migrations inside the program, so a new migration must start a new build.
fn main() {
    println!("cargo:rerun-if-changed=migrations");
}
