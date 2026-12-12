fn main() {
    // the exe's icon in Explorer and the taskbar
    embed_resource::compile("res/pcpilot.rc", embed_resource::NONE).manifest_optional().unwrap();
}
