pub(crate) mod t3;
mod transfer;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::{
    env,
    path::Path,
    process::Command,
    sync::OnceLock,
    time::{SystemTime, UNIX_EPOCH},
};
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos::{start_codex_gui_if_needed, stop_codex_gui_processes};

#[cfg(not(target_os = "macos"))]
use std::{collections::HashSet, sync::Mutex};
#[cfg(not(target_os = "macos"))]
use sysinfo::{Pid, Process, ProcessesToUpdate, System};

#[cfg(not(target_os = "windows"))]
use std::{fs, path::PathBuf};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

static CLI_INVOCATION: OnceLock<Result<CliInvocation, String>> = OnceLock::new();
#[cfg(not(target_os = "macos"))]
static LAST_CODEX_GUI_EXECUTABLE: Mutex<Option<std::path::PathBuf>> = Mutex::new(None);
#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Debug)]
struct CliInvocation {
    program: String,
    prefix_args: Vec<String>,
    display_path: String,
    path_env: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CliCommandResult {
    ok: bool,
    stdout: String,
    stderr: String,
    exit_code: Option<i32>,
    command_display: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CliStatusOverview {
    auto_switch_enabled: bool,
    auto_switch_label: String,
    service_status: String,
    threshold_5h_percent: Option<u8>,
    threshold_weekly_percent: Option<u8>,
    usage_mode: String,
    account_mode: String,
    raw_status: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CliAccountOverview {
    index: String,
    label: String,
    email: Option<String>,
    selector: String,
    plan: String,
    usage_5h: String,
    usage_weekly: String,
    last_activity: String,
    is_active: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CliOverview {
    version: String,
    cli_path: String,
    status: CliStatusOverview,
    accounts: Vec<CliAccountOverview>,
    supported_commands: Vec<String>,
    raw_help: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ImportRequest {
    mode: Option<String>,
    path: Option<String>,
    alias: Option<String>,
    payload: Option<String>,
}

fn cli_invocation(cli_path: Option<String>) -> Result<CliInvocation, String> {
    if let Some(cli_path) = normalized_cli_path(cli_path) {
        return discover_cli_invocation_for_path(&cli_path);
    }

    CLI_INVOCATION
        .get_or_init(|| {
            if let Some(cli_path) = env::var("CODEX_AUTH_CLI")
                .ok()
                .and_then(|value| normalized_cli_path(Some(value)))
            {
                discover_cli_invocation_for_path(&cli_path)
            } else {
                discover_cli_invocation()
            }
        })
        .as_ref()
        .cloned()
        .map_err(Clone::clone)
}

fn configure_hidden_process(_command: &mut Command) {
    #[cfg(target_os = "windows")]
    {
        _command.creation_flags(CREATE_NO_WINDOW);
    }
}

fn normalized_cli_path(cli_path: Option<String>) -> Option<String> {
    cli_path
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn validate_cli_invocation(mut invocation: CliInvocation) -> Result<CliInvocation, String> {
    let mut command = Command::new(&invocation.program);
    configure_hidden_process(&mut command);
    command.args(&invocation.prefix_args);
    if let Some(path_env) = invocation.path_env.as_deref() {
        command.env("PATH", path_env);
    }
    command.arg("--version");

    let output = command.output().map_err(|error| {
        format!(
            "Failed to run codex-auth at {}: {error}",
            invocation.display_path
        )
    })?;

    if !output.status.success() {
        return Err(format!(
            "Resolved codex-auth at {}, but it did not run successfully.\n\n{}",
            invocation.display_path,
            preferred_output_message(
                &String::from_utf8_lossy(&output.stdout),
                &String::from_utf8_lossy(&output.stderr),
            )
        ));
    }

    invocation.display_path = invocation.display_path.trim().to_string();
    Ok(invocation)
}

fn discover_cli_invocation() -> Result<CliInvocation, String> {
    #[cfg(target_os = "windows")]
    {
        if let Some(invocation) = resolve_windows_cli_through_powershell()? {
            return validate_cli_invocation(invocation);
        }

        Err("Could not resolve codex-auth. Install @loongphy/codex-auth, then restart Frog or enter its full path in Codex settings.".to_string())
    }

    #[cfg(not(target_os = "windows"))]
    {
        discover_unix_cli_invocation()
    }
}

#[cfg(target_os = "windows")]
fn resolve_windows_cli_through_powershell() -> Result<Option<CliInvocation>, String> {
    let resolver_script = r#"
$pathValues = @(
  [Environment]::GetEnvironmentVariable('Path', 'Process'),
  [Environment]::GetEnvironmentVariable('Path', 'User'),
  [Environment]::GetEnvironmentVariable('Path', 'Machine')
)

$directPaths = @(
  [Environment]::GetEnvironmentVariable('NVM_SYMLINK', 'Process'),
  [Environment]::GetEnvironmentVariable('NVM_SYMLINK', 'User'),
  [Environment]::GetEnvironmentVariable('NVM_SYMLINK', 'Machine'),
  [Environment]::GetEnvironmentVariable('APPDATA', 'Process') + '\npm',
  [Environment]::GetEnvironmentVariable('APPDATA', 'User') + '\npm',
  [Environment]::GetEnvironmentVariable('LOCALAPPDATA', 'Process') + '\Microsoft\WinGet\Links',
  [Environment]::GetEnvironmentVariable('LOCALAPPDATA', 'User') + '\Microsoft\WinGet\Links',
  'C:\nvm4w\nodejs',
  'C:\Program Files\nodejs',
  'C:\Program Files (x86)\nodejs'
)

$parts = New-Object System.Collections.Generic.List[string]
foreach ($value in $pathValues) {
  if ([string]::IsNullOrWhiteSpace($value)) { continue }
  foreach ($part in $value -split ';') {
    if ([string]::IsNullOrWhiteSpace($part)) { continue }
    $expanded = [Environment]::ExpandEnvironmentVariables($part.Trim())
    if (-not [string]::IsNullOrWhiteSpace($expanded)) { $parts.Add($expanded) }
  }
}

foreach ($path in $directPaths) {
  if ([string]::IsNullOrWhiteSpace($path)) { continue }
  $expanded = [Environment]::ExpandEnvironmentVariables($path.Trim())
  if (-not [string]::IsNullOrWhiteSpace($expanded)) { $parts.Add($expanded) }
}

$unique = New-Object System.Collections.Generic.List[string]
foreach ($part in $parts) {
  if ($unique -notcontains $part) { $unique.Add($part) }
}

$env:Path = $unique -join ';'
$resolved = (Get-Command codex-auth -ErrorAction Stop).Source
"__CODEX_AUTH_PATH__$resolved"
"__CODEX_AUTH_ENV__$env:Path"
"#;

    let mut command = Command::new("powershell");
    configure_hidden_process(&mut command);
    let output = command
        .args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            resolver_script,
        ])
        .output()
        .map_err(|error| format!("Failed to locate codex-auth through PowerShell: {error}"))?;

    if !output.status.success() {
        return Ok(None);
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let script_path = stdout
        .lines()
        .find_map(|line| line.strip_prefix("__CODEX_AUTH_PATH__"))
        .unwrap_or_default()
        .trim()
        .to_string();
    let path_env = stdout
        .lines()
        .find_map(|line| line.strip_prefix("__CODEX_AUTH_ENV__"))
        .unwrap_or_default()
        .trim()
        .to_string();

    if script_path.is_empty() {
        return Err(format!(
            "PowerShell resolved an empty codex-auth path. {}",
            preferred_output_message(
                &String::from_utf8_lossy(&output.stdout),
                &String::from_utf8_lossy(&output.stderr),
            )
        ));
    }

    let path_env = if path_env.is_empty() {
        None
    } else {
        Some(path_env)
    };

    Ok(Some(windows_cli_invocation_for_resolved_path(
        &script_path,
        path_env,
    )))
}

#[cfg(target_os = "windows")]
fn windows_cli_invocation_for_resolved_path(
    cli_path: &str,
    path_env: Option<String>,
) -> CliInvocation {
    let normalized_path = cli_path.to_string();
    let lower_path = normalized_path.to_ascii_lowercase();

    if lower_path.ends_with(".ps1") {
        return CliInvocation {
            program: "powershell".to_string(),
            prefix_args: vec![
                "-NoProfile".to_string(),
                "-ExecutionPolicy".to_string(),
                "Bypass".to_string(),
                "-File".to_string(),
                normalized_path.clone(),
            ],
            display_path: normalized_path,
            path_env,
        };
    }

    if lower_path.ends_with(".cmd") || lower_path.ends_with(".bat") {
        return CliInvocation {
            program: "cmd".to_string(),
            prefix_args: vec!["/C".to_string(), normalized_path.clone()],
            display_path: normalized_path,
            path_env,
        };
    }

    CliInvocation {
        program: normalized_path.clone(),
        prefix_args: Vec::new(),
        display_path: normalized_path,
        path_env,
    }
}

fn discover_cli_invocation_for_path(cli_path: &str) -> Result<CliInvocation, String> {
    #[cfg(target_os = "windows")]
    {
        validate_cli_invocation(windows_cli_invocation_for_resolved_path(cli_path, None))
    }

    #[cfg(not(target_os = "windows"))]
    {
        unix_cli_invocation_for_candidate(cli_path, None)
    }
}

#[cfg(not(target_os = "windows"))]
fn discover_unix_cli_invocation() -> Result<CliInvocation, String> {
    if let Ok(invocation) = unix_cli_invocation_for_candidate("codex-auth", None) {
        return Ok(invocation);
    }

    for shell_path in ["/bin/zsh", "/bin/bash", "/bin/sh"] {
        if let Some((cli_path, path_env)) = resolve_cli_through_shell(shell_path) {
            if let Ok(invocation) = unix_cli_invocation_for_candidate(&cli_path, Some(path_env)) {
                return Ok(invocation);
            }
        }
    }

    for candidate in fallback_unix_cli_paths() {
        if let Ok(invocation) =
            unix_cli_invocation_for_candidate(&candidate.to_string_lossy(), None)
        {
            return Ok(invocation);
        }
    }

    Err("Could not find codex-auth. Install @loongphy/codex-auth or enter its full path in Codex settings.".into())
}

#[cfg(not(target_os = "windows"))]
fn resolve_cli_through_shell(shell_path: &str) -> Option<(String, String)> {
    let output = Command::new(shell_path)
        .args([
            "-ilc",
            "resolved=$(command -v codex-auth) && printf '__CODEX_AUTH_PATH__%s\\n__CODEX_AUTH_ENV__%s\\n' \"$resolved\" \"$PATH\"",
        ])
        .output()
        .ok()?;

    if !output.status.success() {
        return None;
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let cli_path = stdout
        .lines()
        .find_map(|line| line.strip_prefix("__CODEX_AUTH_PATH__"))
        .unwrap_or_default()
        .trim()
        .to_string();
    let path_env = stdout
        .lines()
        .find_map(|line| line.strip_prefix("__CODEX_AUTH_ENV__"))
        .unwrap_or_default()
        .trim()
        .to_string();

    if cli_path.is_empty() {
        None
    } else {
        Some((cli_path, path_env))
    }
}

#[cfg(not(target_os = "windows"))]
fn fallback_unix_cli_paths() -> Vec<PathBuf> {
    let mut candidates = vec![
        PathBuf::from("/opt/homebrew/bin/codex-auth"),
        PathBuf::from("/usr/local/bin/codex-auth"),
        PathBuf::from("/usr/bin/codex-auth"),
    ];

    if let Some(home) = env::var_os("HOME") {
        let home = PathBuf::from(home);
        candidates.push(home.join(".npm-global/bin/codex-auth"));
        candidates.push(home.join(".local/bin/codex-auth"));
        candidates.push(home.join(".bun/bin/codex-auth"));

        let nvm_versions = home.join(".nvm/versions/node");
        if let Ok(entries) = fs::read_dir(nvm_versions) {
            let mut nvm_candidates = entries
                .filter_map(Result::ok)
                .map(|entry| entry.path().join("bin/codex-auth"))
                .collect::<Vec<_>>();
            nvm_candidates.sort();
            nvm_candidates.reverse();
            candidates.extend(nvm_candidates);
        }
    }

    candidates
}

#[cfg(not(target_os = "windows"))]
fn unix_cli_invocation_for_candidate(
    candidate: &str,
    discovered_path_env: Option<String>,
) -> Result<CliInvocation, String> {
    let path_env = unix_path_env_for_candidate(candidate, discovered_path_env);

    validate_cli_invocation(CliInvocation {
        program: candidate.to_string(),
        prefix_args: Vec::new(),
        display_path: candidate.to_string(),
        path_env,
    })
}

#[cfg(not(target_os = "windows"))]
fn unix_path_env_for_candidate(
    candidate: &str,
    discovered_path_env: Option<String>,
) -> Option<String> {
    let mut path_parts = Vec::new();

    if let Some(path_env) = discovered_path_env {
        push_path_parts(&mut path_parts, &path_env);
    }

    if let Some(parent) = Path::new(candidate)
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
    {
        path_parts.push(parent.to_string_lossy().to_string());
    }

    push_path_parts(
        &mut path_parts,
        &env::var("PATH").unwrap_or_else(|_| {
            "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin".to_string()
        }),
    );

    for fallback in [
        "/opt/homebrew/bin",
        "/opt/homebrew/sbin",
        "/usr/local/bin",
        "/usr/bin",
        "/bin",
        "/usr/sbin",
        "/sbin",
    ] {
        path_parts.push(fallback.to_string());
    }

    let mut unique_parts = Vec::new();
    for part in path_parts {
        if !part.is_empty() && !unique_parts.contains(&part) {
            unique_parts.push(part);
        }
    }

    if unique_parts.is_empty() {
        None
    } else {
        Some(unique_parts.join(":"))
    }
}

#[cfg(not(target_os = "windows"))]
fn push_path_parts(parts: &mut Vec<String>, path_env: &str) {
    parts.extend(
        env::split_paths(path_env)
            .map(|path| path.to_string_lossy().to_string())
            .filter(|path| !path.is_empty()),
    );
}

fn preferred_output_message(stdout: &str, stderr: &str) -> String {
    let trimmed_stderr = stderr.trim();
    if !trimmed_stderr.is_empty() {
        return trimmed_stderr.to_string();
    }

    let trimmed_stdout = stdout.trim();
    if !trimmed_stdout.is_empty() {
        return trimmed_stdout.to_string();
    }

    "No output was produced.".to_string()
}

fn cli_command(cli_path: Option<String>) -> Result<Command, String> {
    let invocation = cli_invocation(cli_path)?;
    let mut command = Command::new(&invocation.program);
    configure_hidden_process(&mut command);
    if let Some(path_env) = invocation.path_env.as_deref() {
        command.env("PATH", path_env);
    }
    command.args(&invocation.prefix_args);
    Ok(command)
}

fn execute_codex_auth(
    args: &[String],
    cli_path: Option<String>,
) -> Result<CliCommandResult, String> {
    let mut command = cli_command(cli_path)?;
    command.args(args);

    let output = command
        .output()
        .map_err(|error| format!("Failed to run codex-auth: {error}"))?;

    Ok(CliCommandResult {
        ok: output.status.success(),
        stdout: String::from_utf8_lossy(&output.stdout).to_string(),
        stderr: String::from_utf8_lossy(&output.stderr).to_string(),
        exit_code: output.status.code(),
        command_display: format!("codex-auth {}", args.join(" ")).trim().to_string(),
    })
}

fn ensure_success(context: &str, result: CliCommandResult) -> Result<CliCommandResult, String> {
    if result.ok {
        Ok(result)
    } else {
        Err(format!(
            "{context} failed.\n\n{}",
            preferred_output_message(&result.stdout, &result.stderr)
        ))
    }
}

#[cfg(not(target_os = "macos"))]
fn is_codex_gui_process(process: &Process) -> bool {
    let name = process.name().to_string_lossy().to_ascii_lowercase();
    let path = process
        .exe()
        .map(|path| path.to_string_lossy().to_ascii_lowercase());
    is_codex_gui_process_name_and_path(&name, path.as_deref())
}

#[cfg(not(target_os = "macos"))]
fn is_codex_gui_process_name_and_path(name: &str, path: Option<&str>) -> bool {
    let name = name.to_ascii_lowercase();
    #[cfg(not(target_os = "windows"))]
    let _ = path;
    #[cfg(target_os = "windows")]
    {
        path.is_some_and(|path| path.contains("\\openai.codex_") && path.contains("\\app\\"))
            || (name == "codex.exe" && path.is_some_and(|path| path.contains("\\codex\\codex.exe")))
    }
    #[cfg(target_os = "linux")]
    {
        name == "codex-desktop" || name == "codex-gui" || name.starts_with("codex helper")
    }
}

#[cfg(not(target_os = "macos"))]
fn codex_gui_processes(system: &System) -> Vec<Pid> {
    let mut selected: Vec<Pid> = system
        .processes()
        .iter()
        .filter_map(|(pid, process)| is_codex_gui_process(process).then_some(*pid))
        .collect();
    loop {
        let before = selected.len();
        for (pid, process) in system.processes() {
            if process
                .parent()
                .is_some_and(|parent| selected.contains(&parent))
                && !selected.contains(pid)
            {
                selected.push(*pid);
            }
        }
        if selected.len() == before {
            break;
        }
    }
    selected
}

#[cfg(not(target_os = "macos"))]
fn running_codex_gui_executable(system: &System) -> Option<std::path::PathBuf> {
    system
        .processes()
        .values()
        .find(|process| {
            let name = process.name().to_string_lossy().to_ascii_lowercase();
            #[cfg(target_os = "windows")]
            {
                name == "chatgpt.exe" && is_codex_gui_process(process)
                    || name == "codex.exe" && is_codex_gui_process(process)
            }
            #[cfg(target_os = "linux")]
            {
                name == "codex-desktop" || name == "codex-gui"
            }
        })
        .and_then(|process| process.exe().map(Path::to_path_buf))
}

#[cfg(not(target_os = "macos"))]
fn stop_codex_gui_processes() -> Result<Option<std::path::PathBuf>, String> {
    let mut system = System::new_all();
    system.refresh_processes(ProcessesToUpdate::All, true);
    let executable = running_codex_gui_executable(&system);
    if let Some(path) = &executable {
        if let Ok(mut last) = LAST_CODEX_GUI_EXECUTABLE.lock() {
            *last = Some(path.clone());
        }
    }
    let mut empty_checks = 0;
    let mut tracked = HashSet::new();
    for _ in 0..50 {
        system.refresh_processes(ProcessesToUpdate::All, true);
        tracked.extend(codex_gui_processes(&system));
        tracked.retain(|pid| system.process(*pid).is_some());
        if tracked.is_empty() {
            empty_checks += 1;
            if empty_checks >= 3 {
                return Ok(executable);
            }
        } else {
            empty_checks = 0;
            for pid in &tracked {
                if let Some(process) = system.process(*pid) {
                    process.kill();
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    Err("Codex GUI is still running after the stop request.".to_string())
}

fn confirm_active_account(selector: &str, cli_path: Option<String>) -> Result<(), String> {
    let help = load_cli_help(cli_path.clone())?;
    for _ in 0..15 {
        if load_accounts(Some("skip-api"), &help, cli_path.clone())?
            .0
            .iter()
            .any(|account| account.is_active && account.selector.eq_ignore_ascii_case(selector))
        {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    Err(format!(
        "The account switch could not be confirmed for {selector}. Codex remains stopped."
    ))
}

#[cfg(not(target_os = "macos"))]
fn launch_codex_gui(executable: Option<std::path::PathBuf>) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let store_install = executable.as_ref().is_some_and(|path| {
            path.to_string_lossy()
                .to_ascii_lowercase()
                .contains("\\windowsapps\\openai.codex_")
        });
        if store_install || executable.is_none() {
            // Store packages must be activated by AppUserModelID, not by running ChatGPT.exe directly.
            let launch = Command::new("explorer.exe")
                .arg(r"shell:AppsFolder\OpenAI.Codex_2p2nqsd0c76g0!App")
                .spawn();
            if launch.is_ok() && wait_for_codex_gui_running() {
                return Ok(());
            }
        }
    }

    let mut remembered_error = None;
    if let Some(path) = executable.filter(|path| path.is_file()) {
        match Command::new(&path).spawn() {
            Ok(_) if wait_for_codex_gui_running() => return Ok(()),
            Ok(_) => {
                remembered_error = Some(format!("Codex did not start from {}", path.display()))
            }
            Err(error) => {
                remembered_error = Some(format!(
                    "Could not launch Codex from {}: {error}",
                    path.display()
                ))
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        let candidates = [
            env::var_os("LOCALAPPDATA")
                .map(|root| Path::new(&root).join("Programs/Codex/Codex.exe")),
            env::var_os("PROGRAMFILES").map(|root| Path::new(&root).join("Codex/Codex.exe")),
        ];
        for path in candidates
            .into_iter()
            .flatten()
            .filter(|path| path.is_file())
        {
            if Command::new(&path).spawn().is_ok() && wait_for_codex_gui_running() {
                return Ok(());
            }
        }
        if Command::new("Codex.exe").spawn().is_ok() && wait_for_codex_gui_running() {
            return Ok(());
        }
    }
    #[cfg(target_os = "linux")]
    {
        for program in ["codex-desktop", "codex-gui"] {
            if Command::new(program).spawn().is_ok() && wait_for_codex_gui_running() {
                return Ok(());
            }
        }
    }
    Err(remembered_error.unwrap_or_else(|| "Could not locate Codex GUI. Start it once manually so this app can remember its executable path.".to_string()))
}

#[cfg(not(target_os = "macos"))]
fn wait_for_codex_gui_running() -> bool {
    let mut system = System::new_all();
    for _ in 0..50 {
        system.refresh_processes(ProcessesToUpdate::All, true);
        if system.processes().values().any(|process| {
            let name = process.name().to_string_lossy().to_ascii_lowercase();
            #[cfg(target_os = "windows")]
            {
                name == "chatgpt.exe" && is_codex_gui_process(process)
                    || name == "codex.exe" && is_codex_gui_process(process)
            }
            #[cfg(target_os = "linux")]
            {
                name == "codex-desktop" || name == "codex-gui"
            }
        }) {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    false
}

#[tauri::command]
pub(crate) async fn codex_stop_gui() -> Result<(), String> {
    run_blocking(|| stop_codex_gui_processes().map(|_| ())).await
}

#[cfg(not(target_os = "macos"))]
fn start_codex_gui_if_needed() -> Result<(), String> {
    let mut system = System::new_all();
    system.refresh_processes(ProcessesToUpdate::All, true);
    if !codex_gui_processes(&system).is_empty() {
        return Ok(());
    }
    let executable = LAST_CODEX_GUI_EXECUTABLE
        .lock()
        .ok()
        .and_then(|last| last.clone());
    launch_codex_gui(executable)
}

#[tauri::command]
pub(crate) async fn codex_start_gui() -> Result<(), String> {
    run_blocking(start_codex_gui_if_needed).await
}

#[tauri::command]
pub(crate) async fn codex_switch_account_and_relaunch(
    account_id: String,
    cli_path: Option<String>,
) -> Result<CliCommandResult, String> {
    let selector = account_id.trim().to_string();
    if selector.is_empty() {
        return Err("Pick an account before switching.".to_string());
    }
    run_blocking(move || {
        // Resolve the CLI before closing Codex so a missing CLI leaves the app running.
        cli_invocation(cli_path.clone())?;
        #[cfg(not(target_os = "macos"))]
        let executable = stop_codex_gui_processes()?;
        #[cfg(target_os = "macos")]
        stop_codex_gui_processes()?;
        let args = [String::from("switch"), selector];
        let result = execute_codex_auth(&args, cli_path.clone())
            .and_then(|result| ensure_success("Switching accounts", result))
            .map_err(|error| format!("{error}\n\nCodex remains stopped."))?;
        confirm_active_account(&args[args.len() - 1], cli_path)?;
        // Do not start a new instance while an old tray or helper process remains.
        stop_codex_gui_processes()?;
        #[cfg(not(target_os = "macos"))]
        let launch = launch_codex_gui(executable);
        #[cfg(target_os = "macos")]
        let launch = start_codex_gui_if_needed();
        launch.map_err(|error| format!("Account switched, but {error}"))?;
        Ok(result)
    })
    .await
}

fn push_refresh_mode(args: &mut Vec<String>, refresh_mode: Option<String>) {
    match refresh_mode.as_deref().map(str::trim) {
        Some("api") | Some("--api") => args.push("--api".to_string()),
        Some("skip-api") | Some("--skip-api") | Some("local") => {
            args.push("--skip-api".to_string())
        }
        _ => {}
    }
}

fn parse_status_output(output: &str) -> CliStatusOverview {
    let threshold_regex = Regex::new(r"5h<(\d+)%\s*,\s*weekly<(\d+)%").expect("valid regex");
    let mut auto_switch_label = "Unknown".to_string();
    let mut service_status = "unknown".to_string();
    let mut threshold_5h_percent = None;
    let mut threshold_weekly_percent = None;
    let mut usage_mode = "unknown".to_string();
    let mut account_mode = "unknown".to_string();

    for line in output
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
    {
        if let Some((key, value)) = line.split_once(':') {
            let normalized_key = key.trim().to_ascii_lowercase();
            let normalized_value = value.trim();

            match normalized_key.as_str() {
                "auto-switch" => auto_switch_label = normalized_value.to_string(),
                "service" => service_status = normalized_value.to_string(),
                "thresholds" => {
                    if let Some(captures) = threshold_regex.captures(normalized_value) {
                        threshold_5h_percent = captures
                            .get(1)
                            .and_then(|value| value.as_str().parse::<u8>().ok());
                        threshold_weekly_percent = captures
                            .get(2)
                            .and_then(|value| value.as_str().parse::<u8>().ok());
                    }
                }
                "usage" => usage_mode = normalized_value.to_string(),
                "account" => account_mode = normalized_value.to_string(),
                _ => {}
            }
        }
    }

    let auto_switch_enabled = auto_switch_label.eq_ignore_ascii_case("on");

    CliStatusOverview {
        auto_switch_enabled,
        auto_switch_label,
        service_status,
        threshold_5h_percent,
        threshold_weekly_percent,
        usage_mode,
        account_mode,
        raw_status: output.trim().to_string(),
    }
}

fn parse_email(text: &str) -> Option<String> {
    let email_regex =
        Regex::new(r"(?i)[a-z0-9._%+\-]+@[a-z0-9.\-]+\.[a-z]{2,}").expect("valid regex");
    email_regex
        .find(text)
        .map(|value| value.as_str().to_string())
}

fn parse_list_output(output: &str) -> Vec<CliAccountOverview> {
    let row_regex =
        Regex::new(r"^(?P<active>\*)?\s*(?P<index>\d{2})\s+(?P<rest>.+)$").expect("valid regex");
    let split_regex = Regex::new(r"\s{2,}").expect("valid regex");
    let mut accounts = Vec::new();

    for line in output.lines().map(str::trim_end) {
        if line.trim().is_empty() || line.trim_start().starts_with('-') {
            continue;
        }

        if line.contains("ACCOUNT") && line.contains("PLAN") && line.contains("LAST ACTIVITY") {
            continue;
        }

        let Some(captures) = row_regex.captures(line) else {
            continue;
        };

        let Some(index_match) = captures.name("index") else {
            continue;
        };

        let Some(rest_match) = captures.name("rest") else {
            continue;
        };

        let mut columns = split_regex
            .split(rest_match.as_str().trim())
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .collect::<Vec<_>>();

        if columns.len() < 5 {
            continue;
        }

        let last_activity = columns.pop().unwrap_or_default().to_string();
        let usage_weekly = columns.pop().unwrap_or_default().to_string();
        let usage_5h = columns.pop().unwrap_or_default().to_string();
        let plan = columns.pop().unwrap_or_default().to_string();
        let label = columns.join(" ");
        let email = parse_email(&label);
        let selector = email.clone().unwrap_or_else(|| label.clone());

        accounts.push(CliAccountOverview {
            index: index_match.as_str().to_string(),
            label,
            email,
            selector,
            plan,
            usage_5h,
            usage_weekly,
            last_activity,
            is_active: captures.name("active").is_some(),
        });
    }

    accounts
}

#[derive(Deserialize)]
struct JsonAccountList {
    schema_version: u32,
    accounts: Vec<JsonAccount>,
}

#[derive(Deserialize)]
struct JsonAccount {
    number: u64,
    email: Option<String>,
    alias: Option<String>,
    account_name: Option<String>,
    plan: Option<String>,
    active: bool,
    last_used_at: Option<u64>,
    usage: Option<JsonAccountUsage>,
}

#[derive(Deserialize)]
struct JsonAccountUsage {
    primary: Option<JsonUsageWindow>,
    secondary: Option<JsonUsageWindow>,
}

#[derive(Deserialize)]
struct JsonUsageWindow {
    used_percent: f64,
    resets_at: Option<u64>,
}

fn compact_duration(seconds: u64) -> String {
    match seconds {
        0..=59 => "<1m".to_string(),
        60..=3599 => format!("{}m", seconds / 60),
        3600..=86399 => format!("{}h {}m", seconds / 3600, seconds / 60 % 60),
        _ => format!("{}d {}h", seconds / 86400, seconds / 3600 % 24),
    }
}

fn format_usage_window(window: Option<&JsonUsageWindow>, now: u64) -> String {
    let Some(window) = window else {
        return "-".to_string();
    };
    let remaining = 100.0 - window.used_percent.clamp(0.0, 100.0);
    match window.resets_at.filter(|&timestamp| timestamp > 0) {
        Some(timestamp) if timestamp > now => format!(
            "{remaining:.0}% (resets in {})",
            compact_duration(timestamp - now)
        ),
        Some(_) => "100%".to_string(),
        None => format!("{remaining:.0}%"),
    }
}

fn parse_json_list(output: &str, now: u64) -> Result<Vec<CliAccountOverview>, String> {
    let list: JsonAccountList = serde_json::from_str(output)
        .map_err(|error| format!("Could not read the codex-auth account list: {error}"))?;
    if list.schema_version != 1 {
        return Err(format!(
            "Unsupported codex-auth account list schema version {}.",
            list.schema_version
        ));
    }

    Ok(list
        .accounts
        .into_iter()
        .map(|account| {
            let index = account.number.to_string();
            let email = account.email.filter(|value| !value.trim().is_empty());
            let alias = account.alias.filter(|value| !value.trim().is_empty());
            let selector = alias
                .as_ref()
                .or(email.as_ref())
                .cloned()
                .unwrap_or_else(|| index.clone());
            let label = alias
                .or_else(|| email.clone())
                .or(account.account_name)
                .unwrap_or_else(|| format!("Account {index}"));
            let plan = account
                .plan
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| "unknown".to_string());
            let last_activity = match account.last_used_at.filter(|&timestamp| timestamp > 0) {
                Some(timestamp) if now.saturating_sub(timestamp) < 60 => "Now".to_string(),
                Some(timestamp) => format!("{} ago", compact_duration(now - timestamp)),
                None => "-".to_string(),
            };
            let usage = account.usage.as_ref();
            CliAccountOverview {
                index,
                label,
                email,
                selector,
                plan,
                usage_5h: format_usage_window(usage.and_then(|usage| usage.primary.as_ref()), now),
                usage_weekly: format_usage_window(
                    usage.and_then(|usage| usage.secondary.as_ref()),
                    now,
                ),
                last_activity,
                is_active: account.active,
            }
        })
        .collect())
}

fn supports_json_list(help: &str) -> bool {
    help.lines().any(|line| {
        let mut words = line.split_whitespace();
        words.next() == Some("list") && words.any(|word| word == "[--json]")
    })
}

fn load_cli_help(cli_path: Option<String>) -> Result<String, String> {
    ensure_success(
        "Loading codex-auth help",
        execute_codex_auth(&[String::from("--help")], cli_path)?,
    )
    .map(|result| result.stdout)
}

fn load_accounts(
    refresh_mode: Option<&str>,
    help: &str,
    cli_path: Option<String>,
) -> Result<(Vec<CliAccountOverview>, String), String> {
    let json = supports_json_list(help);
    let mut args = vec![String::from("list")];
    push_refresh_mode(&mut args, refresh_mode.map(str::to_owned));
    if json {
        args.push(String::from("--json"));
    }
    let output = ensure_success(
        "Loading codex-auth accounts",
        execute_codex_auth(&args, cli_path)?,
    )?
    .stdout;
    let accounts = if json {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        parse_json_list(&output, now)?
    } else {
        parse_list_output(&output)
    };
    Ok((accounts, output))
}

fn parse_supported_commands(help_output: &str) -> Vec<String> {
    let mut commands = Vec::new();
    let mut in_commands = false;

    for line in help_output.lines() {
        let trimmed = line.trim();

        if trimmed == "Commands:" {
            in_commands = true;
            continue;
        }

        if !in_commands {
            continue;
        }

        if trimmed.is_empty() || trimmed == "Notes:" {
            break;
        }

        if !line.starts_with("  ") || line.starts_with("    ") {
            continue;
        }

        let token = trimmed
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .trim_end_matches(',');
        if !token.is_empty() {
            commands.push(token.to_string());
        }
    }

    commands
}

fn refresh_mode_label(refresh_mode: Option<&str>) -> String {
    match refresh_mode.map(str::trim) {
        Some("skip-api") | Some("--skip-api") | Some("local") => "local".to_string(),
        Some("api") | Some("--api") => "api".to_string(),
        _ => "api".to_string(),
    }
}

fn status_overview_from_list(
    accounts: &[CliAccountOverview],
    list_output: &str,
    refresh_mode: Option<&str>,
) -> CliStatusOverview {
    let account_mode = accounts
        .iter()
        .find(|account| account.is_active)
        .map(|account| account.label.clone())
        .unwrap_or_else(|| "none".to_string());

    CliStatusOverview {
        auto_switch_enabled: false,
        auto_switch_label: "Unavailable".to_string(),
        service_status: "ready".to_string(),
        threshold_5h_percent: None,
        threshold_weekly_percent: None,
        usage_mode: refresh_mode_label(refresh_mode),
        account_mode,
        raw_status: list_output.trim().to_string(),
    }
}

fn is_codex_auth_executable(token: &str) -> bool {
    let normalized = token.trim_matches('"').trim_matches('\'');
    let Some(file_name) = Path::new(normalized).file_name() else {
        return false;
    };

    let file_name = file_name.to_string_lossy().to_ascii_lowercase();
    matches!(
        file_name.as_str(),
        "codex-auth" | "codex-auth.exe" | "codex-auth.cmd" | "codex-auth.bat" | "codex-auth.ps1"
    )
}

fn parse_raw_command(command: &str) -> Result<Vec<String>, String> {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return Err("Enter a codex-auth command or arguments first.".to_string());
    }

    let mut args = shlex::split(trimmed).ok_or_else(|| {
        "Unable to parse the command. Quote file paths or aliases that contain spaces.".to_string()
    })?;

    if args
        .first()
        .is_some_and(|token| is_codex_auth_executable(token))
    {
        args.remove(0);
    }

    Ok(args)
}

async fn run_blocking<T, F>(work: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|error| format!("Background task failed: {error}"))?
}

#[tauri::command]
pub(crate) async fn codex_get_cli_overview(
    refresh_mode: Option<String>,
    cli_path: Option<String>,
) -> Result<CliOverview, String> {
    run_blocking(move || {
        let invocation = cli_invocation(cli_path.clone())?;
        let version_result = ensure_success(
            "Loading codex-auth version",
            execute_codex_auth(&[String::from("--version")], cli_path.clone())?,
        )?;
        let help = load_cli_help(cli_path.clone())?;
        let supported_commands = parse_supported_commands(&help);
        let (accounts, list_output) =
            load_accounts(refresh_mode.as_deref(), &help, cli_path.clone())?;
        let status = if supported_commands.iter().any(|command| command == "status") {
            let status_result = ensure_success(
                "Loading codex-auth status",
                execute_codex_auth(&[String::from("status")], cli_path.clone())?,
            )?;
            parse_status_output(&status_result.stdout)
        } else {
            status_overview_from_list(&accounts, &list_output, refresh_mode.as_deref())
        };

        Ok(CliOverview {
            version: version_result.stdout.trim().to_string(),
            cli_path: invocation.display_path,
            status,
            accounts,
            supported_commands,
            raw_help: help,
        })
    })
    .await
}

#[tauri::command]
pub(crate) async fn codex_switch_account(
    account_id: Option<String>,
    query: Option<String>,
    cli_path: Option<String>,
) -> Result<CliCommandResult, String> {
    let selector = account_id
        .or(query)
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "Pick an account before switching.".to_string())?;

    run_blocking(move || {
        let args = [String::from("switch"), selector];
        ensure_success("Switching accounts", execute_codex_auth(&args, cli_path)?)
    })
    .await
}

#[tauri::command]
pub(crate) async fn codex_remove_accounts(
    account_ids: Vec<String>,
    cli_path: Option<String>,
) -> Result<CliCommandResult, String> {
    if account_ids.is_empty()
        || account_ids
            .iter()
            .any(|id| id.trim().is_empty() || id.starts_with('-'))
    {
        return Err("Select one or more valid account names.".into());
    }
    run_blocking(move || {
        // Resolve all display numbers against the same inventory before deleting.
        let mut args = vec![String::from("remove")];
        args.extend(account_ids);
        ensure_success("Removing accounts", execute_codex_auth(&args, cli_path)?)
    })
    .await
}

// Device login prints the verification code before waiting for approval.
// Forward both streams to the initiating window without saving codes in history.
fn login_output(stream: impl std::io::Read, progress: &tauri::ipc::Channel<String>) {
    use std::io::{BufRead, BufReader};
    for line in BufReader::new(stream).lines().map_while(Result::ok) {
        let _ = progress.send(line);
    }
}

#[tauri::command]
pub(crate) async fn codex_start_login(
    device_auth: bool,
    cli_path: Option<String>,
    progress: tauri::ipc::Channel<String>,
) -> Result<(), String> {
    use std::process::Stdio;
    run_blocking(move || {
        let mut command = cli_command(cli_path)?;
        command.arg("login");
        if device_auth {
            command.arg("--device-auth");
        }
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("Could not start login: {error}"))?;
        std::thread::scope(|scope| {
            let stdout = child.stdout.take().unwrap();
            let stderr = child.stderr.take().unwrap();
            scope.spawn(|| login_output(stdout, &progress));
            login_output(stderr, &progress);
        });
        let status = child.wait().map_err(|error| error.to_string())?;
        if !status.success() {
            return Err(format!("Login failed ({status})."));
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub(crate) async fn codex_export_accounts(
    cli_path: Option<String>,
) -> Result<CliCommandResult, String> {
    run_blocking(move || {
        let result = ensure_success(
            "Exporting accounts",
            execute_codex_auth(&["export".into()], cli_path)?,
        )?;
        let folder = transfer::export_directory(&result.stdout)
            .or_else(|| transfer::export_directory(&result.stderr))
            .ok_or_else(|| {
                "Export completed but the CLI did not report a backup directory.".to_string()
            })?;
        if !Path::new(folder).is_dir() {
            return Err(format!(
                "Export completed but the folder was not found: {folder}"
            ));
        }
        tauri_plugin_opener::open_path(folder, None::<&str>)
            .map_err(|err| format!("Export completed. Could not open {folder}: {err}"))?;
        Ok(result)
    })
    .await
}

#[tauri::command]
pub(crate) async fn codex_run_import(
    request: ImportRequest,
    cli_path: Option<String>,
) -> Result<CliCommandResult, String> {
    run_blocking(move || {
        let mode = request
            .mode
            .unwrap_or_else(|| "file".to_string())
            .trim()
            .to_string();
        let path = request
            .path
            .or(request.payload)
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        let alias = request
            .alias
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());

        let archive = path
            .as_deref()
            .map(Path::new)
            .filter(|p| {
                !p.is_dir()
                    && p.extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
            })
            .map(|p| {
                if mode == "purge" {
                    return Err("Rebuild needs a directory, not a ZIP archive.".to_string());
                }
                transfer::unpack(p).map_err(|err| format!("Cannot import ZIP: {err}"))
            })
            .transpose()?;
        let path = if let Some((_, target)) = &archive {
            if alias.is_some() && target.is_dir() {
                return Err("Clear the alias to import multiple files.".to_string());
            }
            Some(target.to_string_lossy().into_owned())
        } else {
            path
        };

        let mut args = vec![String::from("import")];

        match mode.as_str() {
            "cpa" => {
                args.push(String::from("--cpa"));
                if let Some(path) = path {
                    args.push(path);
                }
            }
            "purge" => {
                args.push(String::from("--purge"));
                if let Some(path) = path {
                    args.push(path);
                }
            }
            _ => {
                let Some(path) = path else {
                    return Err("Choose a file or directory to import.".to_string());
                };
                args.push(path);
            }
        }

        if let Some(alias) = alias {
            args.push(String::from("--alias"));
            args.push(alias);
        }

        ensure_success("Running import", execute_codex_auth(&args, cli_path)?)
    })
    .await
}

#[tauri::command]
pub(crate) async fn codex_set_auto_switch(
    enabled: bool,
    cli_path: Option<String>,
) -> Result<CliCommandResult, String> {
    run_blocking(move || {
        let args = vec![
            String::from("config"),
            String::from("auto"),
            if enabled { "enable" } else { "disable" }.to_string(),
        ];

        ensure_success("Updating auto-switch", execute_codex_auth(&args, cli_path)?)
    })
    .await
}

#[tauri::command]
pub(crate) async fn codex_set_auto_switch_thresholds(
    threshold_5h_percent: Option<u8>,
    threshold_weekly_percent: Option<u8>,
    cli_path: Option<String>,
) -> Result<CliCommandResult, String> {
    run_blocking(move || {
        if threshold_5h_percent.is_none() && threshold_weekly_percent.is_none() {
            return Err("Provide at least one threshold value.".to_string());
        }

        let mut args = vec![String::from("config"), String::from("auto")];

        if let Some(value) = threshold_5h_percent {
            args.push(String::from("--5h"));
            args.push(value.to_string());
        }

        if let Some(value) = threshold_weekly_percent {
            args.push(String::from("--weekly"));
            args.push(value.to_string());
        }

        ensure_success("Updating thresholds", execute_codex_auth(&args, cli_path)?)
    })
    .await
}

#[tauri::command]
pub(crate) async fn codex_set_api_mode(
    enabled: Option<bool>,
    mode: Option<String>,
    cli_path: Option<String>,
) -> Result<CliCommandResult, String> {
    let resolved_enabled = enabled.or_else(|| match mode.as_deref().map(str::trim) {
        Some("api") => Some(true),
        Some("local") | Some("skip-api") | Some("chatgpt") => Some(false),
        _ => None,
    });

    let Some(resolved_enabled) = resolved_enabled else {
        return Err("Pick either API mode or local mode.".to_string());
    };

    run_blocking(move || {
        let args = vec![
            String::from("config"),
            String::from("api"),
            if resolved_enabled {
                "enable"
            } else {
                "disable"
            }
            .to_string(),
        ];

        ensure_success("Updating API mode", execute_codex_auth(&args, cli_path)?)
    })
    .await
}

#[tauri::command]
pub(crate) async fn codex_clean_accounts(
    cli_path: Option<String>,
) -> Result<CliCommandResult, String> {
    run_blocking(move || {
        ensure_success(
            "Cleaning account files",
            execute_codex_auth(&[String::from("clean")], cli_path)?,
        )
    })
    .await
}

#[tauri::command]
pub(crate) async fn codex_get_command_help(
    command: Option<String>,
    cli_path: Option<String>,
) -> Result<CliCommandResult, String> {
    run_blocking(move || {
        let args = if let Some(command) = command
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
        {
            vec![command, String::from("--help")]
        } else {
            vec![String::from("--help")]
        };

        ensure_success("Loading command help", execute_codex_auth(&args, cli_path)?)
    })
    .await
}

#[tauri::command]
pub(crate) async fn codex_run_raw_command(
    command: String,
    cli_path: Option<String>,
) -> Result<CliCommandResult, String> {
    run_blocking(move || {
        let args = parse_raw_command(&command)?;
        execute_codex_auth(&args, cli_path)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::{
        compact_duration, parse_json_list, parse_list_output, parse_raw_command,
        parse_status_output, parse_supported_commands, status_overview_from_list,
        supports_json_list,
    };

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn only_targets_codex_gui_processes() {
        use super::is_codex_gui_process_name_and_path;
        assert!(!is_codex_gui_process_name_and_path(
            "codex-auth-gui.exe",
            None
        ));
        assert!(!is_codex_gui_process_name_and_path("codex-auth.exe", None));
        #[cfg(target_os = "windows")]
        {
            let app = r"c:\program files\windowsapps\openai.codex_1.0_x64__id\app\chatgpt.exe";
            assert!(is_codex_gui_process_name_and_path("ChatGPT.exe", Some(app)));
            assert!(!is_codex_gui_process_name_and_path(
                "ChatGPT.exe",
                Some(r"c:\program files\chatgpt\chatgpt.exe")
            ));
            assert!(!is_codex_gui_process_name_and_path(
                "codex.exe",
                Some(r"c:\tools\codex.exe")
            ));
        }
        #[cfg(target_os = "linux")]
        assert!(is_codex_gui_process_name_and_path("codex-desktop", None));
    }

    #[test]
    fn parses_status_output() {
        let parsed = parse_status_output(
            "auto-switch: OFF\nservice: stopped\nthresholds: 5h<10%, weekly<5%\nusage: api\naccount: api\n",
        );

        assert!(!parsed.auto_switch_enabled);
        assert_eq!(parsed.service_status, "stopped");
        assert_eq!(parsed.threshold_5h_percent, Some(10));
        assert_eq!(parsed.threshold_weekly_percent, Some(5));
        assert_eq!(parsed.usage_mode, "api");
        assert_eq!(parsed.account_mode, "api");
    }

    #[test]
    fn parses_list_output() {
        let parsed = parse_list_output(
            "     ACCOUNT                    PLAN  5H USAGE               WEEKLY USAGE            LAST ACTIVITY\n\
--------------------------------------------------------------------------------------------------\n\
* 01 active@example.com         Plus  91% (01:34 on 13 Jun)  12% (21:26 on 15 Jun)   Now\n\
  02 work alias@example.com     Pro   99% (01:27 on 13 Jun)  100% (20:37 on 19 Jun)  4m ago\n",
        );

        assert_eq!(parsed.len(), 2);
        assert!(parsed[0].is_active);
        assert_eq!(parsed[0].selector, "active@example.com");
        assert_eq!(parsed[1].email.as_deref(), Some("alias@example.com"));
        assert_eq!(parsed[1].plan, "Pro");
    }

    #[test]
    fn formats_reset_durations() {
        assert_eq!(compact_duration(59), "<1m");
        assert_eq!(compact_duration(3599), "59m");
        assert_eq!(compact_duration(3600), "1h 0m");
        assert_eq!(compact_duration(4 * 3600 + 17 * 60 + 59), "4h 17m");
        assert_eq!(compact_duration(86399), "23h 59m");
        assert_eq!(compact_duration(86400), "1d 0h");
        assert_eq!(compact_duration(6 * 86400 + 8 * 3600 + 60), "6d 8h");
    }

    #[test]
    fn parses_v4_json_inventory() {
        assert!(supports_json_list(
            "Commands:\n  list [--live] [--active] [--api|--skip-api] [--json]\n"
        ));
        assert!(!supports_json_list(
            "Commands:\n  list [--live] [--api|--skip-api]\n"
        ));
        let accounts = parse_json_list(
            r#"{
                "schema_version": 1,
                "accounts": [
                    {
                        "number": 1, "email": "one@example.com", "alias": "Work",
                        "plan": "plus", "active": true, "last_used_at": 1000,
                        "usage": {
                            "primary": { "used_percent": 8, "resets_at": 1600 },
                            "secondary": { "used_percent": 75, "resets_at": 900 }
                        }
                    },
                    { "number": 2, "active": false, "usage": null }
                ]
            }"#,
            1000,
        )
        .expect("valid account list");
        assert_eq!(accounts.len(), 2);
        assert_eq!(accounts[0].index, "1");
        assert_eq!(accounts[0].label, "Work");
        assert_eq!(accounts[0].selector, "Work");
        assert_eq!(accounts[0].email.as_deref(), Some("one@example.com"));
        assert!(accounts[0].is_active);
        assert_eq!(accounts[0].usage_5h, "92% (resets in 10m)");
        assert_eq!(accounts[0].usage_weekly, "100%");
        assert_eq!(accounts[0].last_activity, "Now");
        assert_eq!(accounts[1].selector, "2");
        assert_eq!(accounts[1].usage_weekly, "-");
        assert_eq!(accounts[1].last_activity, "-");
    }

    #[test]
    fn parses_v3_supported_commands() {
        let parsed = parse_supported_commands(
            "codex-auth 0.3.0-alpha.10\n\nCommands:\n  --help, -h\n      Show this help\n  list [--live] [--active] [--api|--skip-api]\n      List available accounts\n  config\n      Manage configuration\n\nNotes:\n  Run help.\n",
        );

        assert_eq!(
            parsed,
            vec![
                "--help".to_string(),
                "list".to_string(),
                "config".to_string()
            ]
        );
    }

    #[test]
    fn derives_v3_status_from_list_output() {
        let output =
            "     ACCOUNT                    PLAN  5H           WEEKLY       LAST ACTIVITY\n\
-----------------------------------------------------------------------------\n\
  01 first@example.com          Plus  100%         100%         9d ago\n\
* 02 active@example.com         Plus  36% (20:32)  35% (18:19)  Now\n";
        let parsed =
            status_overview_from_list(&parse_list_output(output), output, Some("skip-api"));

        assert_eq!(parsed.service_status, "ready");
        assert_eq!(parsed.usage_mode, "local");
        assert_eq!(parsed.account_mode, "active@example.com");
        assert_eq!(parsed.raw_status.lines().count(), 4);
    }

    #[test]
    fn parses_raw_arguments() {
        let parsed = parse_raw_command(r#"codex-auth import "C:\My Files\auth.json" --alias work"#)
            .expect("command should parse");

        assert_eq!(
            parsed,
            vec![
                "import".to_string(),
                r#"C:\My Files\auth.json"#.to_string(),
                "--alias".to_string(),
                "work".to_string()
            ]
        );
    }

    #[test]
    fn parses_raw_arguments_without_stripping_similar_command_names() {
        let parsed =
            parse_raw_command("codex-authentication status").expect("command should parse");

        assert_eq!(
            parsed,
            vec!["codex-authentication".to_string(), "status".to_string()]
        );
    }

    #[test]
    fn parses_raw_arguments_with_windows_shim_name() {
        let parsed =
            parse_raw_command(r#"codex-auth.ps1 list --skip-api"#).expect("command should parse");

        assert_eq!(parsed, vec!["list".to_string(), "--skip-api".to_string(),]);
    }
}
