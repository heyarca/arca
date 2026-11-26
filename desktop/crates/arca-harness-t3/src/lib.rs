//! The T3 adapter: drives T3 Code Orchestrator V2 through `arca_t3::T3Client`
//! behind the `arca_harness::orchestrator::OrchestratorPort`, and feeds T3
//! thread events back into the harness with `HarnessCore::apply_update` at
//! their `SourcePosition`. The event mapping rules and the runtime request
//! approval policy are in `events` and `policy`; the crate README documents
//! every mapping.

pub mod adapter;
pub mod error;
pub mod events;
pub mod ledger;
pub mod policy;
pub mod projects;

pub use adapter::T3Orchestrator;
pub use error::T3AdapterError;
pub use policy::ApprovalPolicy;
pub use policy::RequestKind;
pub use policy::RuntimeRequestInfo;
pub use projects::ProjectEntry;
pub use projects::ProjectMap;
