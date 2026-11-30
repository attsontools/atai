pub mod attachments;
pub mod chat;
mod client;
mod endpoint;
pub mod models;
pub mod protocol;
pub mod providers;
mod server;
pub mod service;
mod service_cli;
pub mod standalone_data;
mod standalone_service;
pub mod storage;
mod supervisor;
pub mod transport;

pub use client::{ServiceClient, ServiceClientError};
pub use endpoint::{read_endpoint, write_endpoint, Endpoint};
pub use server::ServiceServer;
pub use service::AiService;
pub use service_cli::{parse_service_args, ServiceRunOptions};
pub use standalone_data::{resolve_standalone_data_directory, DataDirectoryEnvironment};
pub use standalone_service::StandaloneService;
pub use supervisor::{
    CommandServiceLauncher, ServiceLaunchSpec, ServiceLauncher, ServiceProcess, ServiceSupervisor,
    ServiceSupervisorError,
};
pub use transport::{
    negotiate, ErrorEnvelope, HandshakeRequest, ServiceCapabilities, ServiceHandshake,
    ServiceHandshakeResponse, ServiceReply, ServiceRequest, APP_ID, DATA_API, HOST_API,
    SERVICE_API,
};
