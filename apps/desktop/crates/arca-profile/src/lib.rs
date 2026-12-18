//! Read and write access to the Arca Cloud profile surfaces the Swift app uses:
//! the profile card (`api/arca/profile`), ARCA Connect cards (`api/brain/connect/proof`
//! plus the relay's `owners/mine`), and the people list (`api/brain/people`).
//! Every call authenticates with the install's device token from `arca-core`
//! sign-in; an unreachable or refusing cloud is an `Err`, never a retry loop.

#![forbid(unsafe_code)]

mod client;
mod types;

pub use client::ProfileClient;
pub use types::{
    ConnectCard, ConnectOwnerCard, PeoplePage, Person, Profile, ProfileEndpoint, ProfileError,
    ProfileSource,
};
