use std::sync::Arc;

use serde_json::Value;
use tokio::sync::{broadcast, Mutex, RwLock};

use crate::chat::AiMessageEvent;
use crate::{ServiceClient, ServiceSupervisor, ServiceSupervisorError};

pub struct StandaloneService {
    supervisor: Mutex<ServiceSupervisor>,
    client: RwLock<Option<Arc<ServiceClient>>>,
}

impl StandaloneService {
    pub fn new(supervisor: ServiceSupervisor) -> Self {
        Self {
            supervisor: Mutex::new(supervisor),
            client: RwLock::new(None),
        }
    }

    pub async fn connect(&self) -> Result<(), ServiceSupervisorError> {
        if self.client.read().await.is_some() {
            return Ok(());
        }
        let client = Arc::new(self.supervisor.lock().await.connect().await?);
        *self.client.write().await = Some(client);
        Ok(())
    }

    pub async fn request(
        &self,
        method: impl Into<String>,
        params: Value,
    ) -> Result<Value, ServiceSupervisorError> {
        let client = self.client.read().await.clone().ok_or_else(|| {
            ServiceSupervisorError::new(
                "AI_SERVICE_NOT_CONNECTED",
                "AI service has not been connected",
            )
        })?;
        client.request(method, params).await.map_err(Into::into)
    }

    pub async fn subscribe(
        &self,
    ) -> Result<broadcast::Receiver<AiMessageEvent>, ServiceSupervisorError> {
        self.client
            .read()
            .await
            .as_ref()
            .map(|client| client.subscribe())
            .ok_or_else(|| {
                ServiceSupervisorError::new(
                    "AI_SERVICE_NOT_CONNECTED",
                    "AI service has not been connected",
                )
            })
    }

    pub async fn disconnect(&self) {
        *self.client.write().await = None;
        self.supervisor.lock().await.disconnect();
    }
}
