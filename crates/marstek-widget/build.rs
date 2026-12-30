//! Adds the icon, the manifest, the version and the dialog to the program.

fn main() {
    println!("cargo::rerun-if-changed=assets");
    let version = env!("CARGO_PKG_VERSION");
    let macros = [
        format!("VERSION={version}"),
        format!("VERSION_NUMBERS={},0", version.replace('.', ",")),
    ];
    embed_resource::compile("assets/app.rc", &macros)
        .manifest_required()
        .expect("the resources have to compile");
}
