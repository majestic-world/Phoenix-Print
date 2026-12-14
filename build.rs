fn main() {
    println!("cargo:rerun-if-changed=assets/phoenix-print.rc");
    println!("cargo:rerun-if-changed=assets/phoenix-print.ico");
    embed_resource::compile("assets/phoenix-print.rc", embed_resource::NONE)
        .manifest_required()
        .expect("compile Phoenix Print icon");
}
