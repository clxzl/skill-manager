// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if let Some(code) = skill_manager_lib::maybe_run_git_credential_helper() {
        std::process::exit(code);
    }
    skill_manager_lib::run()
}
