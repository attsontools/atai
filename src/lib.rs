pub mod chat;
mod client;
pub mod diagnostics;
mod endpoint;
pub mod models;
pub mod network_protocol;
pub mod protocol;
pub mod providers;
mod server;
pub mod service;
mod service_cli;
pub mod standalone_data;
mod standalone_service;
pub mod storage;
mod supervisor;

pub use client::{ServiceClient, ServiceClientError};
pub use endpoint::{read_endpoint, write_endpoint, Endpoint};
pub use network_protocol::{
    negotiate, ErrorEnvelope, HandshakeRequest, ServiceCapabilities, ServiceHandshake,
    ServiceHandshakeResponse, ServiceReply, ServiceRequest, APP_ID, DATA_API, HOST_API,
    SERVICE_API,
};
pub use server::ServiceServer;
pub use service::NetworkService;
pub use service_cli::{parse_service_args, ServiceRunOptions};
pub use standalone_data::{resolve_standalone_data_directory, DataDirectoryEnvironment};
pub use standalone_service::StandaloneService;
pub use supervisor::{
    CommandServiceLauncher, ServiceLaunchSpec, ServiceLauncher, ServiceProcess, ServiceSupervisor,
    ServiceSupervisorError,
};
