use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use fs2::FileExt;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{tcp::OwnedWriteHalf, TcpListener, TcpStream};
use tokio::sync::{Mutex, Notify};
use tokio::task::JoinSet;
use uuid::Uuid;

use crate::transport::{
    negotiate, ErrorEnvelope, ServiceError, ServiceHandshake, ServiceReply, ServiceRequest,
};
use crate::{write_endpoint, AiService, Endpoint};

const MAX_LINE_BYTES: usize = 1024 * 1024;

pub struct ServiceServer {
    listener: TcpListener,
    endpoint_path: PathBuf,
    data_directory: PathBuf,
    token: String,
    service: Arc<AiService>,
    stop: Arc<Notify>,
    _lease: ServiceLease,
}

impl ServiceServer {
    pub async fn bind(
        endpoint_path: PathBuf,
        data_directory: PathBuf,
        service_version: impl Into<String>,
    ) -> Result<Self, ServiceError> {
        let service = Arc::new(AiService::new(&data_directory)?);
        Self::bind_with_service(endpoint_path, data_directory, service_version, service).await
    }

    pub async fn bind_with_service(
        endpoint_path: PathBuf,
        data_directory: PathBuf,
        service_version: impl Into<String>,
        service: Arc<AiService>,
    ) -> Result<Self, ServiceError> {
        fs::create_dir_all(&data_directory).map_err(|_| lease_error())?;
        let token = Uuid::new_v4().to_string();
        let lease = ServiceLease::acquire(&data_directory, &token)?;
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|_| start_error())?;
        let port = listener.local_addr().map_err(|_| start_error())?.port();
        write_endpoint(
            &endpoint_path,
            &Endpoint {
                port,
                token: token.clone(),
                service_version: service_version.into(),
            },
        )?;
        Ok(Self {
            listener,
            endpoint_path,
            data_directory,
            token,
            service,
            stop: Arc::new(Notify::new()),
            _lease: lease,
        })
    }

    pub fn stop_handle(&self) -> Arc<Notify> {
        self.stop.clone()
    }

    pub async fn run(self) -> Result<(), ServiceError> {
        let mut connections = JoinSet::new();
        loop {
            tokio::select! {
                _ = self.stop.notified() => break,
                accepted = self.listener.accept() => {
                    let (stream, _) = accepted.map_err(|_| ServiceError::new(
                        "AI_SERVICE_ACCEPT_FAILED",
                        "Cannot accept service connection",
                    ))?;
                    connections.spawn(handle_connection(
                        stream,
                        self.service.clone(),
                        self.token.clone(),
                        self.data_directory.to_string_lossy().into_owned(),
                    ));
                }
                Some(_) = connections.join_next(), if !connections.is_empty() => {}
            }
        }
        connections.abort_all();
        while connections.join_next().await.is_some() {}
        self.service.shutdown().await;
        let _ = fs::remove_file(&self.endpoint_path);
        Ok(())
    }
}

async fn handle_connection(
    stream: TcpStream,
    service: Arc<AiService>,
    token: String,
    data_directory: String,
) -> Result<(), ServiceError> {
    let (reader, writer) = stream.into_split();
    let mut reader = BufReader::new(reader);
    let writer = Arc::new(Mutex::new(writer));
    let mut line = Vec::new();
    read_line(&mut reader, &mut line).await?;
    let handshake = serde_json::from_slice::<ServiceHandshake>(&line)
        .map_err(|_| invalid_request("Cannot decode service handshake"))?;
    let request = match handshake {
        ServiceHandshake::Request(request) => request,
        ServiceHandshake::Response(_) => {
            return Err(invalid_request("Expected handshake request"));
        }
    };
    let response = match negotiate(&request, &token, &data_directory) {
        Ok(response) => ServiceReply::Handshake(response),
        Err(error) => {
            write_reply(
                &writer,
                &ServiceReply::Error {
                    request_id: request.request_id,
                    error: error.into(),
                },
            )
            .await?;
            return Ok(());
        }
    };
    write_reply(&writer, &response).await?;

    let mut events = service.subscribe();
    let event_writer = writer.clone();
    let event_task = tokio::spawn(async move {
        loop {
            match events.recv().await {
                Ok(event) => {
                    if write_reply(&event_writer, &ServiceReply::Event { event })
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });
    let mut requests = JoinSet::new();
    let result = serve_requests(&mut reader, &writer, service, &mut requests).await;
    event_task.abort();
    let _ = event_task.await;
    requests.abort_all();
    while requests.join_next().await.is_some() {}
    result
}

async fn serve_requests<R>(
    reader: &mut R,
    writer: &Arc<Mutex<OwnedWriteHalf>>,
    service: Arc<AiService>,
    requests: &mut JoinSet<()>,
) -> Result<(), ServiceError>
where
    R: AsyncBufRead + Unpin,
{
    let mut line = Vec::new();
    loop {
        line.clear();
        match read_line(reader, &mut line).await {
            Ok(false) => return Ok(()),
            Ok(true) => {}
            Err(error) => return Err(error),
        }
        let request = match serde_json::from_slice::<ServiceRequest>(&line) {
            Ok(request) => request,
            Err(_) => {
                write_reply(
                    writer,
                    &ServiceReply::Error {
                        request_id: String::new(),
                        error: ErrorEnvelope {
                            code: "AI_SERVICE_REQUEST_INVALID".into(),
                            message: "Cannot decode service request".into(),
                            retryable: false,
                        },
                    },
                )
                .await?;
                return Err(invalid_request("Cannot decode service request"));
            }
        };
        let ServiceRequest::Request {
            request_id,
            method,
            params,
        } = request;
        let service = service.clone();
        let writer = writer.clone();
        requests.spawn(async move {
            let reply = match service.request(&method, params).await {
                Ok(result) => ServiceReply::Response { request_id, result },
                Err(error) => ServiceReply::Error {
                    request_id,
                    error: error.into(),
                },
            };
            let _ = write_reply(&writer, &reply).await;
        });
        while requests.try_join_next().is_some() {}
    }
}

async fn read_line<R>(reader: &mut R, line: &mut Vec<u8>) -> Result<bool, ServiceError>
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
        let remaining = MAX_LINE_BYTES.saturating_add(1).saturating_sub(line.len());
        let consumed = chunk_len.min(remaining);
        line.extend_from_slice(&available[..consumed]);
        reader.consume(consumed);
        if line.len() > MAX_LINE_BYTES {
            return Err(ServiceError::new(
                "AI_SERVICE_REQUEST_TOO_LARGE",
                "Service message exceeds 1 MiB",
            ));
        }
        if consumed == chunk_len && line.last() == Some(&b'\n') {
            return Ok(true);
        }
    }
}

async fn write_reply(
    writer: &Arc<Mutex<OwnedWriteHalf>>,
    reply: &ServiceReply,
) -> Result<(), ServiceError> {
    let mut bytes = serde_json::to_vec(reply).map_err(|_| {
        ServiceError::new(
            "AI_SERVICE_RESPONSE_INVALID",
            "Cannot encode service response",
        )
    })?;
    bytes.push(b'\n');
    writer
        .lock()
        .await
        .write_all(&bytes)
        .await
        .map_err(|_| disconnected())
}

struct ServiceLease {
    path: PathBuf,
    token: String,
    file: File,
}

impl ServiceLease {
    fn acquire(data_directory: &Path, token: &str) -> Result<Self, ServiceError> {
        let path = data_directory.join("service.lock");
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)
            .map_err(|_| lease_error())?;
        file.try_lock_exclusive().map_err(|_| {
            ServiceError::new(
                "AI_SERVICE_ALREADY_RUNNING",
                "AI service is already running",
            )
        })?;
        file.set_len(0).map_err(|_| lease_error())?;
        writeln!(file, "{token}\n{}", std::process::id()).map_err(|_| lease_error())?;
        file.sync_all().map_err(|_| lease_error())?;
        Ok(Self {
            path,
            token: token.into(),
            file,
        })
    }
}

impl Drop for ServiceLease {
    fn drop(&mut self) {
        if fs::read_to_string(&self.path)
            .ok()
            .and_then(|value| value.lines().next().map(ToOwned::to_owned))
            .as_deref()
            == Some(self.token.as_str())
        {
            let _ = fs::remove_file(&self.path);
        }
        let _ = self.file.unlock();
    }
}

fn start_error() -> ServiceError {
    ServiceError::new("AI_SERVICE_START_FAILED", "Cannot start AI service")
}

fn lease_error() -> ServiceError {
    ServiceError::new("AI_SERVICE_LEASE_FAILED", "Cannot acquire AI service lease")
}

fn invalid_request(message: &'static str) -> ServiceError {
    ServiceError::new("AI_SERVICE_REQUEST_INVALID", message)
}

fn disconnected() -> ServiceError {
    ServiceError::new(
        "AI_SERVICE_DISCONNECTED",
        "AI service connection was closed",
    )
}
