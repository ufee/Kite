//! Settings, dialogs and the status bar of the AI agent gateway.

use std::sync::Arc;

use tauri::State;

use crate::agent::{Agent, Answer, AskView, Policy, Running};

type Res<T> = Result<T, String>;

#[tauri::command]
pub fn agent_policy_get(agent: State<'_, Arc<Agent>>) -> Policy {
    agent.policy()
}

#[tauri::command]
pub async fn agent_policy_set(agent: State<'_, Arc<Agent>>, policy: Policy) -> Res<()> {
    let agent = agent.inner().clone();
    tauri::async_runtime::spawn_blocking(move || agent.set_policy(policy)).await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())
}

/// Requests still waiting for the person: after a reload, or when the window comes from the tray.
#[tauri::command]
pub fn agent_pending(agent: State<'_, Arc<Agent>>) -> Vec<AskView> {
    agent.pending()
}

#[tauri::command]
pub fn agent_answer(agent: State<'_, Arc<Agent>>, id: u64, answer: Answer) {
    agent.answer(id, answer);
}

#[tauri::command]
pub fn agent_running(agent: State<'_, Arc<Agent>>) -> Vec<Running> {
    agent.running()
}

/// kite-cli next to Kite, for the setup commands in the settings; `None` in a dev build without it.
#[tauri::command]
pub fn agent_cli_path() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let cli = exe.parent()?.join(format!("kite-cli{}", std::env::consts::EXE_SUFFIX));
    cli.is_file().then(|| cli.display().to_string())
}

#[tauri::command]
pub fn agent_stop_all(agent: State<'_, Arc<Agent>>) {
    agent.stop_all();
}
