const COMMANDS: &[&str] = &[
    "bootstrap",
    "get_workstation_id",
    "send_heartbeat",
    "get_state",
    "activate_license",
    "deactivate_license",
    "set_local_block",
    "clear_cache",
];

fn main() {
    tauri_plugin::Builder::new(COMMANDS).build();
}
