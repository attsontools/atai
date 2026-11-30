use std::path::PathBuf;
use std::time::Duration;

use atai::{
    resolve_standalone_data_directory, DataDirectoryEnvironment, ServiceSupervisor,
    ServiceSupervisorError, StandaloneService,
};
use serde_json::Value;
use tauri::async_runtime::{JoinHandle, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};

const STARTUP_TIMEOUT: Duration = Duration::from_secs(10);

struct DesktopService {
    service: StandaloneService,
    event_forwarder: Mutex<Option<JoinHandle<()>>>,
}

impl DesktopService {
    fn new(service: StandaloneService) -> Self {
        Self {
            service,
            event_forwarder: Mutex::new(None),
        }
    }

    async fn connect(&self, app: AppHandle) -> Result<(), ServiceSupervisorError> {
        self.service.connect().await?;
        let mut forwarder = self.event_forwarder.lock().await;
        if forwarder.is_none() {
            let mut events = self.service.subscribe().await?;
            *forwarder = Some(tauri::async_runtime::spawn(async move {
                while let Ok(event) = events.recv().await {
                    let _ = app.emit("ai://message-event", event);
                }
            }));
        }
        Ok(())
    }

    async fn disconnect(&self) {
        if let Some(forwarder) = self.event_forwarder.lock().await.take() {
            forwarder.abort();
        }
        self.service.disconnect().await;
    }
}

#[tauri::command]
async fn ai_service_connect(
    service: State<'_, DesktopService>,
    app: AppHandle,
) -> Result<(), ServiceSupervisorError> {
    service.connect(app).await
}

#[tauri::command]
async fn ai_service_request(
    service: State<'_, DesktopService>,
    method: String,
    params: Value,
) -> Result<Value, ServiceSupervisorError> {
    service.service.request(method, params).await
}

#[tauri::command]
async fn ai_service_disconnect(
    service: State<'_, DesktopService>,
) -> Result<(), ServiceSupervisorError> {
    service.disconnect().await;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let data_directory = standalone_data_directory()?;
            let endpoint_path = data_directory.join("service.endpoint.json");
            let executable = service_executable(app)?;
            let supervisor = ServiceSupervisor::new(
                endpoint_path,
                data_directory,
                executable,
                "atai-standalone",
                env!("CARGO_PKG_VERSION"),
                STARTUP_TIMEOUT,
            );
            app.manage(DesktopService::new(StandaloneService::new(supervisor)));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            ai_service_connect,
            ai_service_request,
            ai_service_disconnect
        ])
        .run(tauri::generate_context!())
        .expect("failed to run AT AI");
}

fn standalone_data_directory() -> Result<PathBuf, Box<dyn std::error::Error>> {
    #[cfg(debug_assertions)]
    if let Some(path) = std::env::var_os("ATAI_DATA_DIR") {
        return Ok(PathBuf::from(path));
    }
    let environment = DataDirectoryEnvironment {
        home: std::env::var_os("HOME").map(PathBuf::from),
        app_data: std::env::var_os("APPDATA").map(PathBuf::from),
        xdg_data: std::env::var_os("XDG_DATA_HOME").map(PathBuf::from),
    };
    resolve_standalone_data_directory(std::env::consts::OS, &environment)
        .map_err(|error| error.into())
}

fn service_executable(app: &tauri::App) -> Result<PathBuf, Box<dyn std::error::Error>> {
    #[cfg(debug_assertions)]
    if let Some(path) = std::env::var_os("ATAI_SERVICE_EXECUTABLE") {
        return Ok(PathBuf::from(path));
    }
    let executable_name = if cfg!(windows) {
        "atai-service.exe"
    } else {
        "atai-service"
    };
    Ok(app.path().resource_dir()?.join(executable_name))
}
