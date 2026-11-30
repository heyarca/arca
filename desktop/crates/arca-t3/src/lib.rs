//! Rust client for the pinned T3 Code Orchestrator V2 (commit
//! `8bbdd3366783449884645243a5b77666cb00844b`) over its Effect RPC WebSocket.
//!
//! The wire contract is documented in `docs/rust-rewrite/t3.md` and derived
//! from the pinned TypeScript sources; synthetic fixtures for every frame live
//! under `desktop/fixtures/harness/t3/`. The client dispatches typed
//! commands (`orchestration.dispatchCommand`), launches threads
//! (`orchestration.launchThread`) and follows thread event streams
//! (`orchestration.subscribeThread`), resuming from exclusive sequence
//! cursors. A receipt sequence is not a completion signal, and `synchronized`
//! arrives only when the subscription requested a completion marker.

pub mod client;
pub mod command;
pub mod error;
pub mod event;
pub mod frame;
pub mod ids;
pub mod stream;

pub use client::T3Auth;
pub use client::T3Client;
pub use command::Actor;
pub use command::ApprovalDecision;
pub use command::ChatAttachment;
pub use command::CommandReceipt;
pub use command::CreationSource;
pub use command::DispatchCommand;
pub use command::DispatchMode;
pub use command::LaunchInitialMessage;
pub use command::LaunchThreadInput;
pub use command::LaunchThreadResult;
pub use command::MessageDispatch;
pub use command::ModelSelection;
pub use command::ProviderInteractionMode;
pub use command::QueuedRunCancel;
pub use command::RunInterrupt;
pub use command::RuntimeMode;
pub use command::RuntimeRequestRespond;
pub use command::ThreadCreate;
pub use command::WorkspaceStrategy;
pub use error::T3Error;
pub use event::DomainEvent;
pub use event::ThreadItem;
pub use ids::CommandId;
pub use ids::EventId;
pub use ids::MessageId;
pub use ids::ProjectId;
pub use ids::ProviderInstanceId;
pub use ids::RunId;
pub use ids::RuntimeRequestId;
pub use ids::ThreadId;
pub use stream::RpcStream;
pub use stream::ThreadStream;
