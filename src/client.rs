use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{tcp::OwnedWriteHalf, TcpStream};
use tokio::sync::{broadcast, oneshot, Mutex as AsyncMutex};
use tokio::task::AbortHandle;
use tokio::time::timeout;
use uuid::Uuid;

use crate::chat::AiMessageEvent;
use crate::{
    read_endpoint, HandshakeRequest, ServiceHandshake, ServiceReply, ServiceRequest, APP_ID,
    DATA_API, HOST_API, SERVICE_API,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceClientError {
    pub code: String,
    pub message: String,
    pub retryable: bool,
}

impl ServiceClientError {
    fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into().chars().take(512).collect(),
            retryable: false,
        }
    }
}

impl std::fmt::Display for ServiceClientError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ServiceClientError {}

type PendingResult = Result<Value, ServiceClientError>;

#[derive(Default)]
struct ClientState {
    pending: HashMap<String, oneshot::Sender<PendingResult>>,
    disconnected: Option<ServiceClientError>,
}

pub struct ServiceClient {
    writer: Arc<AsyncMutex<OwnedWriteHalf>>,
    state: Arc<Mutex<ClientState>>,
    events: broadcast::Sender<AiMessageEvent>,
    reader_task: AbortHandle,
}

impl ServiceClient {
    pub async fn connect(
        endpoint_path: &Path,
        data_directory: &Path,
        client_id: impl Into<String>,
    ) -> Result<Self, ServiceClientError> {
        let endpoint = read_endpoint(endpoint_path)
            .map_err(|error| ServiceClientError::new(error.code, error.message))?;
        let stream = TcpStream::connect(("127.0.0.1", endpoint.port))
            .await
            .map_err(|error| {
                let code = if error.kind() == std::io::ErrorKind::ConnectionRefused {
                    "AI_SERVICE_NOT_RUNNING"
                } else {
                    "AI_SERVICE_CONNECT_FAILED"
                };
                ServiceClientError::new(code, "Cannot connect to AI service")
            })?;
        let (reader, mut writer) = stream.into_split();
        let request_id = Uuid::new_v4().to_string();
        write_json_line(
            &mut writer,
            &ServiceHandshake::Request(HandshakeRequest {
                protocol_version: 1,
                app_id: APP_ID.into(),
                client_id: client_id.into(),
                request_id: request_id.clone(),
                host_api: "2.x".into(),
                data_api: "1.x".into(),
                service_api: "1.x".into(),
                data_directory: data_directory.to_string_lossy().into_owned(),
                token: endpoint.token,
            }),
        )
        .await?;
        let mut reader = BufReader::new(reader);
        let mut line = Vec::new();
        let received = timeout(
            Duration::from_secs(10),
            read_client_line(&mut reader, &mut line),
        )
        .await
        .map_err(|_| {
            ServiceClientError::new(
                "AI_SERVICE_HANDSHAKE_TIMEOUT",
                "AI service handshake timed out",
            )
        })??;
        if !received {
            return Err(ServiceClientError::new(
                "AI_SERVICE_HANDSHAKE_FAILED",
                "AI service closed during handshake",
            ));
        }
        match serde_json::from_slice::<ServiceReply>(&line).map_err(|_| {
            ServiceClientError::new(
                "AI_SERVICE_HANDSHAKE_FAILED",
                "Cannot decode AI service handshake",
            )
        })? {
            ServiceReply::Handshake(response)
                if response.request_id == request_id
                    && response.app_id == APP_ID
                    && response.host_api == HOST_API
                    && response.data_api == DATA_API
                    && response.service_api == SERVICE_API => {}
            ServiceReply::Error { error, .. } => {
                return Err(ServiceClientError {
                    code: error.code,
                    message: error.message,
                    retryable: error.retryable,
                });
            }
            _ => {
                return Err(ServiceClientError::new(
                    "AI_SERVICE_HANDSHAKE_FAILED",
                    "Unexpected AI service handshake response",
                ));
            }
        }
        let state = Arc::new(Mutex::new(ClientState::default()));
        let (events, _) = broadcast::channel(256);
        let reader_task =
            tokio::spawn(read_replies(reader, state.clone(), events.clone())).abort_handle();
        Ok(Self {
            writer: Arc::new(AsyncMutex::new(writer)),
            state,
            events,
            reader_task,
        })
    }

    pub fn subscribe(&self) -> broadcast::Receiver<AiMessageEvent> {
        self.events.subscribe()
    }

    pub async fn request(
        &self,
        method: impl Into<String>,
        params: Value,
    ) -> Result<Value, ServiceClientError> {
        let request_id = Uuid::new_v4().to_string();
        let request = ServiceRequest::Request {
            request_id: request_id.clone(),
            method: method.into(),
            params,
        };
        let (sender, receiver) = oneshot::channel();
        {
            let mut state = self.state.lock().expect("client state mutex poisoned");
            if let Some(error) = &state.disconnected {
                return Err(error.clone());
            }
            state.pending.insert(request_id.clone(), sender);
        }
        if let Err(error) = write_json_line(&mut *self.writer.lock().await, &request).await {
            self.state
                .lock()
                .expect("client state mutex poisoned")
                .pending
                .remove(&request_id);
            return Err(error);
        }
        match timeout(Duration::from_secs(500), receiver).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(disconnected()),
            Err(_) => {
                self.state
                    .lock()
                    .expect("client state mutex poisoned")
                    .pending
                    .remove(&request_id);
                Err(ServiceClientError::new(
                    "AI_SERVICE_REQUEST_TIMEOUT",
                    "AI service request timed out",
                ))
            }
        }
    }
}

impl Drop for ServiceClient {
    fn drop(&mut self) {
        self.reader_task.abort();
    }
}

async fn read_replies(
    mut reader: BufReader<tokio::net::tcp::OwnedReadHalf>,
    state: Arc<Mutex<ClientState>>,
    events: broadcast::Sender<AiMessageEvent>,
) {
    let mut line = Vec::new();
    let error = loop {
        line.clear();
        match read_client_line(&mut reader, &mut line).await {
            Ok(false) => break disconnected(),
            Err(error) => break error,
            Ok(true) => {}
        }
        let reply = match serde_json::from_slice::<ServiceReply>(&line) {
            Ok(reply) => reply,
            Err(_) => {
                break ServiceClientError::new(
                    "AI_SERVICE_RESPONSE_INVALID",
                    "Cannot decode AI service response",
                );
            }
        };
        match reply {
            ServiceReply::Response { request_id, result } => {
                if let Some(sender) = state
                    .lock()
                    .expect("client state mutex poisoned")
                    .pending
                    .remove(&request_id)
                {
                    let _ = sender.send(Ok(result));
                }
            }
            ServiceReply::Error { request_id, error } => {
                if let Some(sender) = state
                    .lock()
                    .expect("client state mutex poisoned")
                    .pending
                    .remove(&request_id)
                {
                    let _ = sender.send(Err(ServiceClientError {
                        code: error.code,
                        message: error.message,
                        retryable: error.retryable,
                    }));
                }
            }
            ServiceReply::Handshake(_) => {
                break ServiceClientError::new(
                    "AI_SERVICE_RESPONSE_INVALID",
                    "Unexpected handshake response",
                );
            }
            ServiceReply::Event { event } => {
                let _ = events.send(event);
            }
        }
    };
    let senders = {
        let mut state = state.lock().expect("client state mutex poisoned");
        state.disconnected = Some(error.clone());
        state
            .pending
            .drain()
            .map(|(_, sender)| sender)
            .collect::<Vec<_>>()
    };
    for sender in senders {
        let _ = sender.send(Err(error.clone()));
    }
}

async fn read_client_line<R>(reader: &mut R, line: &mut Vec<u8>) -> Result<bool, ServiceClientError>
where
    R: AsyncBufRead + Unpin,
{
    loop {
        let available = reader.fill_buf().await.map_err(|_| disconnected())?;
        if available.is_empty() {
            return Ok(!line.is_empty());
        }
        let chunk_len = available
            .iter()
            .position(|byte| *byte == b'\n')
            .map(|position| position + 1)
            .unwrap_or(available.len());
        let remaining = (1024 * 1024_usize)
            .saturating_add(1)
            .saturating_sub(line.len());
        let consumed = chunk_len.min(remaining);
        line.extend_from_slice(&available[..consumed]);
        reader.consume(consumed);
        if line.len() > 1024 * 1024 {
            return Err(ServiceClientError::new(
                "AI_SERVICE_RESPONSE_TOO_LARGE",
                "AI service response exceeds 1 MiB",
            ));
        }
        if consumed == chunk_len && line.last() == Some(&b'\n') {
            return Ok(true);
        }
    }
}

async fn write_json_line<T: serde::Serialize>(
    writer: &mut OwnedWriteHalf,
    value: &T,
) -> Result<(), ServiceClientError> {
    let mut bytes = serde_json::to_vec(value).map_err(|_| {
        ServiceClientError::new(
            "AI_SERVICE_REQUEST_INVALID",
            "Cannot encode AI service request",
        )
    })?;
    if bytes.len() > 1024 * 1024 {
        return Err(ServiceClientError::new(
            "AI_SERVICE_REQUEST_TOO_LARGE",
            "AI service request exceeds 1 MiB",
        ));
    }
    bytes.push(b'\n');
    writer.write_all(&bytes).await.map_err(|_| disconnected())
}

fn disconnected() -> ServiceClientError {
    ServiceClientError::new(
        "AI_SERVICE_DISCONNECTED",
        "AI service connection was closed",
    )
}
